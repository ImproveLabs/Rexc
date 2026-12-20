# Rexc services: a plan

**Status: approved by Leon on 2026-12-16 (decisions in section 10). Phases 0 to 3 are done, in Rexc and in VRCode.
Phase 4 is built in Rexc and mostly done in VRCode (section 9). Sections 11 to 13 list where the build differs from
this plan; REXC.md section 17 is the reference.** It covers a way for one Rust crate to use something
another crate provides when Cargo will not let it depend on that crate, and what VRCode would do with it. VRCode paths
are relative to `packages/dev/improve/vrcode/` in that repository, read at `371e2a4fbd`. Rexc paths are relative to
this one, read at `e4f36b34`.

## 1. Summary

- A **service** is a Rust trait that one crate declares and another implements. `rexc` finds both when it generates the
  link crate, and `rexc_autolink::start()` installs every provider before it registers a module or runs a start hook.
- A missing or duplicate provider is an error from `rexc generate --all`, `rexc autolinking link` and
  `rexc autolinking verify`. A provider that does not implement the trait, or has no `Default`, is a compile error in
  its own crate.
- Rexc needs no new dependency. `linkme` and `inventory` find providers at link time, but neither reports a missing or
  duplicate one before the app runs, and `linkme` does not support wasm.
- Services are Rust to Rust. Kotlin and Swift do not get a service registry: Rexc modules can already look each other up.
- The closures Kotlin holds (`lateinit`, `bindX`) are a separate, smaller change: let the generated Spec store them,
  as it already owns events. Letting Kotlin call a Rust service directly (option C) would change "calls go down";
  Leon chose the Spec storing the closures instead (option B, section 10), and it is built.
- **About half of VRCode's slots need no service.** Of 46 write-once slots, 22 break a real crate cycle, 17 could be a
  direct dependency today, and 7 are filled from inside their own crate. VRCode can start on those before Rexc changes.

## 2. What a service is

| | Rexc module | Rexc service |
| --- | --- | --- |
| Declared as | `#[rexc::module]` on a trait or an `impl`, in `src/rexc.rs` (REXC.md 5.1, 16) | `#[rexc::service]` on a trait, anywhere in the crate |
| Implemented in | Kotlin, Swift, TypeScript on web, or Rust | Rust, in any linked crate |
| Called by | Rust and JavaScript | Rust only |
| Signatures | types with a wire form; a trait's calls return `rexc::Result` | any object-safe Rust signature; no codec, no fingerprint |
| Generated | Specs, TypeScript, manifest | two manifest entries and one line in the link crate |
| Constructed by | the platform host: `RexcHost.create` (`packages/dev/improve/rexc/android/api/kotlin/dev/improve/rexc/RexcHost.kt`), `RexcRegistry.instance(of:)` (`rexc-apple/Sources/RexcCore/RexcRuntime.swift`) | the generated link crate |
| Lives for | the host on Android, the process on Apple (DESIGN.md, "One instance, three callers") | the process, on every target |

A service is per process because what it connects is per process: Rust statics outlive a host. It has no JavaScript
surface. A crate that wants one declares a module that calls the service.

It is not an event, and it is not something that comes and goes with an activity (section 7).

### What Expo does

Expo added services in [expo/expo#41809](https://github.com/expo/expo/pull/41809) (merged 2025-12-28, Android only).
The PR and the source are the only references: docs.expo.dev does not describe them.

- `@ServiceInterface` names the interface a class serves, and `ServicesRegistry` maps interface to instance
  ([source](https://github.com/expo/expo/blob/main/packages/expo-modules-core/android/src/main/java/expo/modules/kotlin/services/ServicesRegistry.kt)).
- Autolinking generates `getServices()` from each package's `android.services` list
  ([`expo-constants`](https://github.com/expo/expo/blob/main/packages/expo-constants/expo-module.config.json)).
  `AppContext` registers them before any module.
- `register` is a plain map write, so a second provider silently replaces the first. `service<T>()` returns null when
  there is none, and `ConstantsModule` then exposes no constants without saying why.

Rexc takes the shape (an interface, a generated list, registration before modules) and not the silence, which is
VRCode's problem today.

## 3. The Rust API

### 3.1 Declaring, providing, using

The consumer, or a crate below it, declares the trait:

```rust
// vrcode_modules_startup
/// What the opening asks of the scene.
#[rexc::service]
pub trait OpeningScene: Send + Sync {
    /// Whether the Spatial SDK's scene is up.
    fn ready(&self) -> bool;
    fn viewer(&self) -> Option<Pose>;
}
```

A crate that may depend on both sides provides it:

```rust
// vrcode_modules_frame_frame
#[derive(Default)]
pub struct FrameScene;

#[rexc::provide]
impl OpeningScene for FrameScene {
    fn ready(&self) -> bool { vrcode_modules_frame_lifecycle::room_ready() }
    fn viewer(&self) -> Option<Pose> { crate::scene_viewer() }
}
```

The consumer calls it:

```rust
let scene = rexc::service::<dyn OpeningScene>();          // &'static dyn OpeningScene
let room_ready = scene.ready();
```

- `#[rexc::service]` keeps the trait as written and adds `impl rexc::Service for dyn OpeningScene`, which holds the slot.
  The author writes `Send + Sync`, as for `#[rexc::listener]` (REXC.md 16).
- `rexc::service::<dyn T>()` panics with `ERR_REXC_NO_SERVICE`, naming the trait, when nothing is installed.
  `rexc::try_service` returns a `rexc::Result`. This is the split `Module::get()` and `try_get()` have. In a checked app
  it can only fail before `start()`, or in a test that installed no fake.
- A provider implements `Default`. Rexc constructs it once and keeps it for the process.
- `#[rexc::service(optional)]` allows no provider, and makes `try_service` the only accessor.
- `#[rexc::service(android)]` and `#[rexc::provide(android)]` limit either side to a platform, as `#[rexc(android)]`
  does for a member. Rexc writes the `cfg`; a hand-written one stays `REXC0105`.

I compiled a hand-expanded version of this as three crates (consumer, provider, link) with rustc 1.94. The call went
through and a second install was reported.

### 3.2 What Rexc generates

`rexc-codegen` already walks a crate's module tree and writes `generated/rexc.json` (REXC.md 6.7, 7). It gains two lists:

```text
"services":  [ { "name": "OpeningScene", "optional": false, "platforms": ["android", "apple"], "source": "…" } ],
"providers": [ { "type": "FrameScene", "service": "vrcode_modules_startup::OpeningScene", "platforms": […] } ]
```

`linkCrate` (`hosts/node/src/autolinking/link.ts`) reads them through `readCrate` (`crate.ts`), as it reads Rust
modules now. `run()` in the generated `src/lib.rs` gets one line per provider, before everything else:

```rust
fn run() -> bool {
    let mut ok = true;
    // vrcode_modules_startup::OpeningScene <- vrcode_modules_frame_frame::FrameScene
    ok &= ::rexc::services::install::<dyn vrcode_modules_startup::OpeningScene>(
        ::std::boxed::Box::leak(::std::boxed::Box::<vrcode_modules_frame_frame::FrameScene>::default()));
    // then rexc::js::register(...), rexc::web::register_buffer(...) and the start hooks, as today
```

This works because the link crate sits above every module crate and nothing but the app's own library depends on it, so
it can name both sides of any cycle. Three consequences:

- **Names.** The link crate writes `<crate>::<Type>`, so services and providers must be public at the crate root. Rust
  modules already follow that rule (`${c.lib}::${name}` in `link.ts`).
- **Reach.** The link crate lists modules and `link.crates`. It must also list each crate in their dependency closure
  that declares or provides a service. `linkCrate` already walks `pathDependencies` for `[patch.crates-io]`. That walk counts
  optional dependencies whose feature is off, which this use must exclude.
- **The owner crate cannot provide.** With `link.owner`, the app's library depends on the link crate, so the link crate
  cannot name it. VRCode's adapters in `modules/xr-app/core/src/workspace_routes.rs` must move out.

### 3.3 The checks

The rule needs no analysis of who calls what: **when a crate that declares a service is linked, exactly one linked
crate provides it on each platform the service covers.**

| Code | Problem | Help it prints |
| --- | --- | --- |
| `REXC0504` | no provider | an unlinked workspace crate that has one, to add to `link.crates`, or `optional` |
| `REXC0505` | two providers for one platform | both types and files |
| `REXC0506` | a provider names a service in no linked crate | the crate it expected |
| `REXC0115` | the trait is generic, not object-safe, or lacks `Send + Sync` | what to write |
| `REXC0116` | the provider is not a plain, non-generic impl for a named type (built: not in the plan) | what to write |
| `REXC0117` | a start hook is not a public, parameterless, unit function (built: not in the plan) | what to write |
| compiler | the type does not implement the trait, or has no `Default` | rustc's error at the impl, in the provider's crate |

- `rexc generate --all` already finds every workspace crate that depends on `rexc` (`codegen-crates.ts`), which is how
  `REXC0504` can suggest a crate.
- The link crate is committed, so a changed provider shows in review. `rexc autolinking verify` must compare it with
  what would be generated, or a stale one could hide a missing provider.
- A test library (`--module`) and the Node add-on build with other crates missing or mocked (REXC.md 16, "Bun and
  Node"). There a missing provider is a warning, and the call fails with `ERR_REXC_NO_SERVICE`, like `ERR_REXC_NOT_MOCKED`.

### 3.4 Compared with `linkme` and `inventory`

VRCode already uses `linkme` 0.3.38 once, in `modules/voice/src/rexc.rs:32`. I read both crates' sources and
documentation; I did not build either for these targets.

| | Generated link crate | `linkme` 0.3 | `inventory` 0.3 |
| --- | --- | --- | --- |
| How | direct calls | a linker section per slice | a constructor per item, before `main` or at `dlopen` |
| Missing provider | generation error | empty slice at run time | empty iterator at run time |
| Two providers | generation error | two elements at run time | two items at run time |
| Android | yes | yes | yes |
| macOS, iOS | yes | yes | yes |
| Web (wasm) | yes | **no**: compile error, "not implemented for this platform" | yes, with a caveat about `__wasm_call_ctors` running more than once |
| Node and Bun on macOS, Linux, Windows | yes | yes | yes |
| Order | fixed, readable in the link crate | unspecified | unspecified |
| A provider crate nothing else names | listed by Rexc | its object can be left out of the link | the same |
| crates.io downloads, last 90 days | | 14.8 million | 58.2 million |

The last-but-one row matters most for Apple, where Rexc ships a static archive. It is a known hazard of both techniques
that I have not reproduced here.

The repository rule is to use the most used maintained crate. If Rexc had no link crate that would be `inventory`. Rexc
already has a generator that lists every crate and registers its modules, and neither library provides the check this
plan is for. What Rexc adds at run time is a `std::sync::OnceLock` per service.

A link-time symbol (`extern "Rust"` with one `#[no_mangle]` definition) would also catch both errors. It is rejected:
every unit test of a consumer would fail to link without a stub, and a shared library on Android may leave a symbol
undefined until it loads.

## 4. Start order

`rexc_autolink::start()` runs once (`OnceLock` in `link.ts`): install services, register JavaScript modules, run start
hooks. No Rust module or hook can run before every service is installed, so the order of hooks stops mattering for them.

**Kotlin modules are constructed earlier.** `RexcLink.start` creates the host, then loads the Rust library
(`hosts/node/android/link/.../RexcLink.java`). VRCode does the same in `XrApplication.startRexc`, and must, because
`JNI_OnLoad` looks for that host. So "before any module boots" holds for Rust. A Kotlin module's constructor cannot
use anything from Rust, with or without services.

On Apple, `RexcLinkBoot`'s `+load` calls `rexc_link_start` (`hosts/node/apple/rexc_modules.rb`) before `main`. A
provider's `Default` must therefore only build its own value: no module calls, no other services, no I/O.

## 5. Kotlin and Swift using a service another module provides

This is Expo's case. **Recommendation: do not build it.**

- Kotlin already has a lookup: `ExpoContext.module<T>()` (`repos/expo-modules-v2-android/api/src/main/kotlin/io/github/expo/modules/v2/ExpoContext.kt`).
  VRCode uses it widely. Every instance exists once `RexcHost.start` returns; only a constructor can see too few.
- Swift has `RexcRegistry.shared.instance(of:)`, which creates on demand and stops with a message when a module reaches
  itself while it initializes.
- What Expo adds is lookup by interface, for Gradle projects that cannot depend on each other. I did not find a VRCode
  case that needs it. Shared logic belongs in Rust there anyway, where a Rust service covers it.

Revisit this if a published Rexc module needs to offer a platform interface to modules it does not know.

## 6. Closures Rust binds into Kotlin

VRCode has 71 `lateinit var x: RexcCallback_…` fields and 110 `override fun bindX(...)` in 33 files; `FrameModule.kt`
alone has 43 of the latter. Each is the same three steps by hand: Rust creates and detaches closures, Kotlin copies
them into fields, and callers hope the fields are set.

VRCode's rule (`docs/xr-typescript-logic.md`, "Calls go down"): Kotlin and Swift reach Rust only through what Rust
installed, and never look up a Rust API.

### Option A: leave it

No Rexc work. The boilerplate and the `UninitializedPropertyAccessException` stay.

### Option B: the Spec stores the closures (built in Rexc)

```rust
#[rexc(installed)]
fn profiles(create: rexc::Closure<(ProfileOptions,), bool>, release: rexc::Closure<(i64,), ()>);
```

- The Kotlin Spec gets concrete `profiles` / `profilesOrNull` properties and a concrete `@RS @RexcPin fun installProfiles(...)`;
  the Swift Spec gets `var profiles { get throws }`, `var profilesOrNull`, and `func installProfiles(...)` synthesized
  in the protocol extension by `@RexcSpec` (backed by `_rexcInstalled` from `@RexcModule`). The implementing class writes
  neither a field nor a `bindProfiles`.
- Single-closure members expose the closure directly (`RexcCallback_…` in Kotlin; `@Sendable (…) throws -> …` in Swift);
  groups of 2–8 closures generate a top-level holder `<Module><Name>` (`class FrameProfiles` / `struct FrameProfiles: Sendable`)
  in the Spec file.
- Reading it before Rust installed it throws `ERR_REXC_NOT_INSTALLED` with the module and member
  (`RexcNotInstalledException` / `RexcNotInstalledError`). `<name>OrNull` covers callers that tolerate absence, as
  several nullable fields in `FrameModule.kt` do.
- Rust installs (and reinstalls) with one call `module.install_profiles(create, release)?` taking closures by value and
  calling `.detach()` on `Ok(())`, replacing manual `detach()` calls. Reinstalling replaces the stored closures.
- Implicitly Rust-only (`rs`): omitted from JavaScript/TypeScript. The Node host still verifies its vtable entry from
  `rexc.json`; web does not support it (`ERR_REXC_UNSUPPORTED_PLATFORM`, omitted from `web/<Module>Spec.ts`).
- The Kotlin compiler plugin required no code changes: concrete `@RS @RexcPin` methods on `@RexcSpec` already bind to
  the vtable and primitive `fun interface` slot factories cleanly.
- The precedent is events: "The Spec owns the event" (REXC.md 5.3).

**Rule: unchanged.** Rust still decides what to install and when. It removes the storage, not the install step, so a
closure Rust never installs is still a run-time error.

### Option C: Kotlin calls a Rust service

```rust
#[rexc::service(kotlin = "dev.improve.vrcode.packs.PackValidator")]
pub trait PackValidator: Send + Sync { fn color(&self, value: &str) -> i32; }
```

Rexc generates a Kotlin interface, backs it with Rust and fills it in `start()`. `PackageValidator.kt`, whose job is to
be Rust's functions for Kotlin, would disappear. A missing provider becomes a generation error, as in section 3.3.

**Rule: this bends it, and Leon should decide.** By the letter, the link crate installs the service and it is Rust. By
the intent, Kotlin now holds a named Rust API and can call it whenever it likes. It also makes upward calls cheap to
add, against the rule that Kotlin never calls Rust once per decision. It needs wire types, `REXC02xx` checks and both
platform generators, so it is several times the work of B.

B does not block C. I recommend B, then looking at which bindings are left.

## 7. Lifecycle, threads and tests

**Host restarts.** Services are untouched when a `RexcHost` closes and another starts. A provider that calls a Kotlin
module must call `Module::try_get()` each time and not store the `Bound`: `HostCache`
(`crates/rexc/src/android/host.rs`) binds again for a new host, but a held `Arc` keeps calling the old one.

Subscriptions and installed closures do belong to a host. Today `rexc_api` only reports the current host when asked
(`current_host`), and start hooks run once per process, so after a restart nothing subscribes again. Services neither
cause nor fix this. VRCode starts one host per process. Fixing it would mean a "host started" notification; decision 5
(section 10) keeps one host per process as the supported shape instead.

**Per-activity state.** A service method takes a `rexc::ActivityId`, and its provider keys state by it and drops it on
`rexc::on_activity`'s `Destroyed`. There are no per-activity services. Slots that are set and cleared with an activity,
such as `LINKS` in `lib/account/phones/src/phones.rs`, stay as they are.

**Teardown.** None. Providers are never dropped, as Rust statics are not. Anything with an end belongs to an activity,
a host or a guard.

**Processes and libraries.** Each process installs its own services. So does each Rust library in a process: the
Quest's OpenXR layer is a separate library that `modules/frame/layer/src/layer.rs` finds with `dlsym`, and services do
not reach across that.

**Threads.** `start()` installs on its own thread. `OnceLock` makes the provider visible to every other. Methods take
`&self` on any thread; a method that must run on the scene thread says so, as these traits do now. A call costs an
atomic load and a virtual call, so it suits per-frame code.

**Tests.** Nothing is installed in a unit test, because the link crate is not there. A test installs a fake:

```rust
let _scene = rexc::mock::service::<dyn OpeningScene>(FakeScene { ready: true });
```

It returns the existing `rexc::mock::Mocked` guard (`crates/rexc/src/mock.rs`): one process-wide lock, the earlier value
restored on drop, and mixing with module mocks in one test. Section 11 says where fakes are available as built. This
also improves on `OnceLock` slots, which one test sets for every later test.

## 8. VRCode: the slots

### 8.1 How these were counted

I searched tracked `.rs` files for slots filled with `let _ = X.set(...)`, leaving out tests, a device test's `JavaVM`
and one slot that only holds a watch open. That gives 46, not the 36 in the brief. Cycles come from
`cargo metadata` over the workspace's 621 crates, counting normal dependencies for all targets, and
`cargo tree -p vrcode_modules_frame_lifecycle -i vrcode_modules_startup` confirms the room-ready one.

"Cycle" means the provider's crate already reaches the slot's crate. "Direct" means it does not, so the slot's crate
could depend on the provider. I added all the direct edges to the graph together and they create no cycle. That shows
Cargo would accept them, not that each is good layering, and I built nothing.

### 8.2 Slots that break a real cycle (22)

| Slot | File | Provider | Path from provider back to the slot | Done (phase 2) |
| --- | --- | --- | --- | --- |
| `ROOM_READY` | `modules/startup/src/opening.rs:97` | `modules/frame/lifecycle` | `xr-app` → `startup` | `OpeningScene` (startup) ← `FrameOpeningScene` (frame/frame) |
| `VIEWER` | `modules/startup/src/opening.rs:101` | `modules/frame/frame` | `xr-app` → `startup` | `OpeningScene` (startup) ← `FrameOpeningScene` (frame/frame) |
| `LAYER` | `modules/background/background-quest/runtime/room-runtime/src/room_runtime.rs:57` | `modules/frame/lifecycle` | `background-quest` → `runtime` | `RoomLayer` (room-runtime) ← `FrameRoomLayer` (frame/lifecycle) |
| `PANELS` | `modules/frame/core/windows/present/src/gaze_badge_panels.rs:12` | `modules/windows` | direct | `GazeBadgePanels` ← `WindowsGazeBadges` (windows) |
| `DRIVER` | `modules/frame/core/windows/present/src/theme_pane.rs:19` | `modules/windows` | direct | `ThemePaneDriver` ← `WindowsThemePane` (windows) |
| `FOLLOWER` | `modules/frame/core/windows/present/src/window_follower.rs:13` | `modules/xr-app` | `frame/core` → `windows` | `WindowFollower` ← `ExtensionViewsFollower` (xr-app) |
| `WINDOW_GESTURES_STEP`, `_SOUND` | `modules/frame/core/menus/packet-util/src/gesture_hooks.rs:6` | `modules/frame/core/gesture-wiring` | direct | `WindowGestures` ← `GestureWiring` (gesture-wiring) |
| `EFFECT_SINK` | `modules/terminal-grid/src/android_body.rs:263` | `modules/terminal-spatial/terminal-binding` | direct | `BodyEffects` (android) ← `BindingBodyEffects` (terminal-binding) |
| `EXTENSION_REGISTRY` | `modules/windows/src/registry.rs:77` | `lib/xr-runtime/extensions` | direct | `ExtensionRegistry` ← `Packs` (xr-runtime/extensions) |
| `LINKS` | `modules/menu/src/runtime.rs:42` | `modules/cast`, `modules/terminal/actions` and others | `notifications` → `menu` | `MenuLinks` (menu) ← `QuestMenuLinks` in a new crate, `modules/xr-app/menu-links`, which gathers the providers |
| `LIVE_FLAGS` | `modules/xr-app/wearer/src/wearer.rs:46` | `modules/frame/options` | `xr-app` → `wearer` | `LiveFlags` ← `FrameLiveFlags` (frame/options) |
| `ON_DETACH` | `modules/xr-app/admin/src/admin.rs:15` | `modules/xr-app` | direct | `AdminDetach` ← `XrAppAdminDetach` (xr-app) |
| `READER` | `modules/connection/platform/src/mac_link.rs:38` | `modules/connection` | direct | `LinkReader` ← `LinkRunnerReader` (connection) |
| `ICE_CHANGED` | `modules/connection/src/app/connection_runner.rs:98` | `modules/desktop/desktop-session` | direct | `IceChanged` (connection) ← `DesktopIceChanged` (desktop-session) |
| `OUTPUTS_CHANGED` | `modules/desktop-stream/audio-routes/src/audio_routes.rs:136` | `modules/desktop/desktop-session` | `desktop-stream` | `OutputsChanged` (audio-routes) ← `DesktopOutputsChanged` (desktop-session) |
| `ON_STOP` | `lib/cast/capture/src/capture_requests.rs:27` | `lib/cast/host/activity` | direct | `CaptureStopped` ← `CastCaptureStopped` (cast host activity) |
| `SETTINGS_FRAMES` | `lib/speech/service-link/src/service_link.rs:155` | `lib/speech/settings-control` | direct | `SettingsFrames` ← `ControlSettingsFrames` (settings-control) |
| `FILES_DIR` | `lib/voice/moonshine/src/speech_api.rs:24` | `modules/voice` | direct | `FilesDir` (moonshine) ← `VoiceFilesDir` (voice) |
| `API` | `lib/keyboard/desktop-keys/src/desktop_key_requests.rs:18` | `modules/keyboard` | direct | `DesktopKeys` ← `KeyboardDesktopKeys` (keyboard) |
| `NOTICE` | `lib/xr-runtime/running/src/commands.rs:28` | `lib/xr-runtime/extensions` | direct | `CommandNotice` (running) ← `ExtensionsNotice` (extensions) |
| `LIVE_CALL` | `lib/xr-runtime/running/src/commands.rs:32` | `lib/xr-runtime/extension-host-ports` | direct | `LiveCall` (running) ← `HostLiveCall` (extension-host-ports) |

In this table "direct" means the provider depends on the slot's crate with nothing between. All 22 can become
services. Two are also worth splitting instead: `room_ready` only reads a bit of the lifecycle state, and `startup`
already depends on `frame/core`, so a small crate holding that state below both would remove the slot.

Phase 2 (VRCode trunk, 2026-12-16) made all 22 services, and `SINK`, `HUB`, `CLOUD` and `GESTURES` from 8.3, as the
last column says. Each trait is declared in the slot's crate, which the provider already depends on, so no crate was
added for a trait. Two crates were added for providers: `modules/xr-app/menu-links` gathers `LINKS`'s five providers
behind one trait (Rexc allows one provider per service, and the link owner, `xr-app/core`, which assembled them, cannot
provide), and `modules/settings-store/headset-links` provides `HUB`, `CLOUD` and `GESTURES`, so that the settings
store's library, which VRCode Mobile also links, does not build those crates. Both are in `rexc.link.crates`.
`ROOM_READY` and `VIEWER` became one service, `OpeningScene`; the split was not done. The frame's standalone test
library has no link crate, so its `JNI_OnLoad` installs `WindowGestures` by hand. Tests that set a slot install a
`rexc::mock::service` fake.

### 8.3 Slots that could be a direct dependency (17)

| Slot | File | Provider | Done (phase 2) |
| --- | --- | --- | --- |
| `TERMINAL` (bodies) | `modules/frame/terminal-bodies/src/terminal_bodies.rs:37` | `modules/terminal-grid`, **already reached** |  |
| `TERMINAL` (drags) | `modules/frame/frame/src/pointer_drags/pointer_drags.rs:28` | `modules/terminal-spatial/terminal-binding`, **already reached** |  |
| `SHOWN_FOLLOWER` | `modules/keyboard/src/kotlin/keyboard_host.rs:31` | `modules/menu`, **already reached** |  |
| `DISPLAYS` | `modules/frame/frame/src/desktop_panes/desktop_panes.rs:45` | `modules/desktop/panes`, **already reached**, and `modules/desktop` |  |
| `SINK` | `modules/frame/core/desktop/pane-input/src/pane_sink.rs:15` | `modules/desktop-stream` | `PaneInput` (frame pane-input) ← `DesktopStreamPaneInput` (desktop-stream pane-input) |
| `LAYER` | `lib/cast/shell/scene/src/driver.rs:15` | `modules/frame/layer` |  |
| `SCREENS` | `lib/cast/live/src/sources.rs:30` | `modules/terminal-spatial/terminal-binding` |  |
| `HUB` | `lib/speech/settings-link/src/settings_connection.rs:102` | `modules/settings-store/ffi` | `MacHub` (settings-link) ← `SettingsMacHub`, in a new crate `modules/settings-store/headset-links` |
| `CLOUD` | `lib/account/link/src/link.rs:232` | `modules/settings-store/ffi` | `UseCloud` (account link) ← `SettingsCloud` (headset-links) |
| `GESTURES` | `modules/layouts/gestures/extensions/src/extensions.rs:40` | `modules/settings-store/ffi` | `GestureRows` (gestures extensions) ← `SettingsGestureRows` (headset-links) |
| `PREVIEW_FOLLOWER` | `modules/tutorial/src/hub/lesson_hub.rs:40` | `modules/menu` |  |
| `READY` | `lib/xr-runtime/extension-host-ports/src/extension_host.rs:40` | `modules/xr-app` |  |
| `EAS` | `modules/xr-app/reinstall/src/reinstall.rs:45` | `lib/cast/builds/host` |  |
| `HELD` | `modules/xr-app/reinstall/src/reinstall.rs:46` | `lib/cast/link-builds/host` |  |
| `BUILDS_LINKED` | `modules/xr-app/build-link/src/build_link.rs:16` | `lib/cast/link-builds/host` |  |
| `OPEN_BUILDS`, `CLOSE_BUILDS` | `modules/xr-app/build-link/src/build_link.rs:17` | `lib/speech/settings-link` |  |

"Already reached" means the slot's crate depends on the provider, directly or not, so the call needs at most a line in
`Cargo.toml`. The comments there ("the terminal binding is not the frame's dependency") are out of date. For the others,
a direct edge makes a low crate build a high one. `SINK`, `HUB`, `CLOUD` and `GESTURES` are the doubtful cases and may
be better as services.

### 8.4 Slots filled inside their own crate (7)

- `modules/voice`: `OPS` (with the `linkme` slice), `ACTIVITY_GONE`, `ACTIVITY_HOST`, `CURRENT_ACTIVITY`, `PUSH`.
- `lib/cast/live`: `EVENTS`.
- `modules/terminal-spatial/terminal-binding`: `BODIES`. `jni_boot.rs` hands the crate its own `RendererBodies`.

Rust modules in one crate may call each other, so a service adds nothing. Commit `18f0be02a8` added some of the voice
slots on purpose, to break import cycles between files. If that matters, the fix is a smaller crate.

### 8.5 Not services

- **Set again or cleared** (`Mutex<Option<Arc<dyn …>>>`): `LINKS` in `lib/account/phones`, `CAST` in
  `lib/cast/builds/host`, `LISTENER` in `modules/desktop-stream/windows`. They follow an activity or a connection.
- **Lists of followers** (`Mutex<Vec<…>>`): `PEERS` and `ON_DESKTOP` in `lib/speech/settings-link`, `FOLLOWERS` in
  `modules/settings-store/ffi`, `ON_FORGET` in `lib/xr-runtime/activity`. These are subscriptions.
- **`LOOK_SOURCE` and `PACKS_SOURCE`** in `terminal-binding/src/appearance.rs` are `RwLock` slots with the same purpose
  as 8.3. Both providers can be direct dependencies.
- **Module state** (`LazyLock<Mutex<State>>`, 54 by my count) **and constants** (`LazyLock<Regex>`, 30). Services change
  neither. A provider may hold its state in its own struct, but moving it there gains little.

I did not trace every `OnceLock` holding a plain struct, such as `PAINTER` in `modules/frame/thumbs`. Phase 0 should.

### 8.6 What replaces `jni_boot.rs`

By my count it makes 54 distinct calls into other crates and its own adapters, besides `rexc_autolink::start()` (the
brief says about 78).

| Now | Becomes |
| --- | --- |
| `rexc_autolink::start()` | the same call, which now also installs services and runs hooks |
| `register_*`, `set_*`, `on_*`, and the adapters in `workspace_routes.rs` and `menu_links.rs` | services or direct calls; the adapters move to the provider's crate |
| the `boot()` calls that subscribe to events or install closures | start hooks |
| the calls made only when `Boot::Started` | hooks that need a host |
| `native_libraries::boot(&vm)`, the timing log, QuickJS's `RegisterNatives` | stay, since they need the `JavaVM` |

Two gaps in `start` need filling first. It is one path per npm module, so a crate in `link.crates` cannot have one. And
hooks run in module order, which is alphabetical for local modules. Both are filled as proposed: `#[rexc::start]` on a public
function, recorded in `rexc.json`, run so that a crate starts after the crates it depends on, and
`#[rexc::start(host)]`, skipped when the process has no host. The `start` config key is gone (section 11).

`ROOM_READY` shows why both halves matter: the service makes the missing provider an error, and the hook stops a new
module from needing a line in `jni_boot.rs`.

## 9. Phases

Sizes are in files and lines because I have not prototyped the generator.

| Phase | Work | Done when | Size |
| --- | --- | --- | --- |
| 0. Slots that need no service (VRCode); **done** | Remove 8.4 and the "already reached" rows of 8.3, then the direct ones Leon agrees with. Trace the remaining `OnceLock` structs. | Those slots and their `jni_boot.rs` lines are gone, and each remaining slot is marked cycle or chosen. | 11 slots sure, up to 24; small edits |
| 1. Rust services (Rexc), **built** | `#[rexc::service]`, `#[rexc::provide]`, `rexc::service`, `rexc::mock::service`, the manifest lists, the link crate lines, the checks, docs. | Fixture apps show each error in 3.3. Two crates that need each other work through a service on Android, Apple, web and Node. An app with no service gets the same link crate as before. | about 10 files, 800 to 1,200 lines with tests |
| 2. Convert the cycles (VRCode); **done** | `startup` first, then `frame/core`, `xr-app`, `terminal`, `connection` and `desktop`, `lib/*`, and `menu` last, since its `LINKS` has several providers. | Section 8.2 is empty. Deleting any provider makes `rexc generate --all` fail and name it. | 22 slots, about 20 crates |
| 3. Start hooks (Rexc, then VRCode); **built in both** | `#[rexc::start]`, its order and the host condition. Convert `boot()`s. | `jni_boot.rs` has only the calls that need the `JavaVM`, and the Quest log shows the same modules started. | Rexc: about 5 files. VRCode: about 35 functions |
| 4. Installed closures (Rexc, then VRCode); **Rexc part built, VRCode mostly done** | `#[rexc(installed)]` in the generator, the Kotlin Spec/runtime and the Swift macro/runtime. Convert `FrameModule.kt` last. | No `lateinit` callback and no `override fun bindX` that only stores closures. Call cost is unchanged (verified on JVM, ART, and Apple). | Rexc: done (Kotlin compiler plugin needed no changes). VRCode: 33 Kotlin files |

Phases 0 and 1 are independent. Phase 2 needs 1. Phase 3 is easier after 2, when order no longer matters. Phase 4 needs
none of the others. In phase 2 a half-converted `jni_boot.rs` is fine, because `start()` already runs first there.

A provider or service crate must depend on `rexc`.

## 10. Decisions (Leon, 2026-12-16)

1. **Closures into Kotlin: option B.** The generated Spec stores the closures (`#[rexc(installed)]`); "calls go down"
   stays as written.
2. **`SINK`, `HUB`, `CLOUD` and `GESTURES` become services**, so low crates do not build the settings store or the
   desktop stream. The other rows of 8.3 become direct dependencies.
3. **Voice's internal slots: split the crate** so the files that need each other no longer form an import cycle, and
   call directly. The other two 8.4 slots (`EVENTS` in `lib/cast/live`, `BODIES` in the terminal binding) are called
   directly within their crates.
4. **Start hooks: yes.** `#[rexc::start]` in Rust replaces the `start` config key outright (no backwards
   compatibility).
5. **Host restarts: keep it as it is.** Start hooks run once per process; document one host per process as the
   supported shape. No "host started" notification for now.
6. **One provider per service** in v1.

## 11. As built (phases 1 and 3, 2026-12-16)

Rexc commits `e2c1a2e4` (macros, runtime, manifest), `f72c6c2f` (link crate, checks, the `start` key removed) and
`c94c3b01` (the fixture). Where the build differs from sections 3 to 8:

- **Fakes.** `rexc::mock::service` exists with `rexc`'s `mock` feature and on desktop hosts (macOS, Linux, Windows),
  where unit tests run, not only "where mocks are today": a consumer's own `cargo test` has no `mock` feature. A
  device build (Android, iOS, wasm) has no fakes and keeps the plain load.
- **Two more codes.** `REXC0116` (a provider's shape) and `REXC0117` (a start hook's shape) join `REXC0115`.
- **How a provider names its service.** The manifest records the trait as the provider's file imports it:
  `use scene::Greeting;` or `impl scene::Greeting for …` gives `scene::Greeting`, and the provider's own crate is
  `crate::Greeting`. A renamed or glob import is not followed; `REXC0506` says so.
- **Reach.** The link crate follows normal dependencies on every target. Build and dev dependencies are left out, and
  an optional dependency counts only when a default feature enables it. `rexc` itself is never listed. A crate reached
  only through `[target.'cfg(…)'.dependencies]` tables is a dependency of the link crate under the same cfg (joined
  along the path), its lines in `run()` carry it, and a platform the cfg rules out does not check its services.
- **Where the checks run.** The app's library is checked for Android and Apple, its wasm library for the web; a
  service or provider limited to a platform is gated in the link crate with `::rexc::on_<platform>!`. `rexc rust build`
  and the Gradle and CocoaPods builds stop on the errors as `rexc autolinking link` does. `rexc autolinking verify`
  compares a committed link crate only when one exists (`.rexc/link/Cargo.toml`), and reports an owner crate (`link.owner`)
  that declares, provides or starts anything.
- **Start order.** Installs, then JavaScript registration, then hooks: a crate's after those of the crates it depends
  on, otherwise by crate name, and a crate's own in declaration order. A test library (`--module`) runs the hooks of
  its crate and of the crates it depends on (the `start` key ran only its own).
- **The host condition** is `rexc::has_host()`: on Android a `RexcHost` is current (`RexcLink.start` creates it before
  the library loads, so an app has one, and a bare process has none); on Apple and the web, always; with `rexc`'s
  `mock` feature (the Bun and Node add-on, tests), never.
- **No service, no change.** An app with no service, provider or start hook gets a byte-identical link crate; the
  fixtures `node-fixture`, `web-fixture`, `autolinking/app-owned` and `app-owned-ws` were compared against `410479f4`
  for the app, web and Node builds.
- **Verified** on this Mac (Bun, Node, wasm, a program owning its link crate on the Apple backend) and on an Android
  emulator (the same program, cross-compiled); the Android and iOS simulator libraries build
  (`hosts/node/__tests__/services-fixture/devices.ts`). Not yet run inside an Android or iOS app.
- **Phase 3 in VRCode** is done (section 13).

## 12. As built (phase 4, 2026-12-16)

- **Declaration and diagnostics.** `#[rexc(installed)]` on a `#[rexc::module]` trait member takes 1 to 8 owned
  `rexc::Closure` or `rexc::AsyncClosure` parameters, no receiver, no return type, and is implicitly Rust-only (`rs`).
  Shape errors report `REXC0118` (joining `REXC0115`–`REXC0117`).
- **Single closure vs group.** A single-closure member exposes the generated `RexcCallback_…` (Kotlin) or
  `@Sendable (…) throws -> …` (Swift) property directly; a group of 2–8 closures generates a top-level holder
  `<Module><Name>` (`class FrameProfiles` in Kotlin, `nonisolated public struct FrameProfiles: Sendable` in Swift) in
  the Spec file so it cannot shadow records or collide across modules in one package.
- **Rust API and lifetime.** Rust installs and reinstalls via `module.install_<name>(c1, c2, …)?`, taking closures by
  value and calling `.detach()` internally on `Ok(())`. Reinstalling drops the replaced closures immediately on Apple
  (outside the slot mutex) and once collected on Android. Mocks receive `&rexc::Closure<…>` on `<Module>Mock::install_<name>`
  and hold them with `hold()`.
- **Kotlin compiler plugin.** Required no code changes: concrete `@RS @RexcPin` methods on `@RexcSpec` already bind to
  the vtable and primitive `fun interface` slot factories. `RexcNotInstalledException` (`ERR_REXC_NOT_INSTALLED`) was
  added to Rexc's `api` (`packages/dev/improve/rexc/android/api`).
- **Swift macro and zero-allocation slots.** `@RexcModule` injects `_rexcInstalled: RexcInstalledClosures` (backed by a
  `Mutex`-guarded array of class boxes so reads avoid existential/function reabstraction allocations), and `@RexcSpec`
  synthesizes `<name>`, `<name>OrNull`, and `install<Name>` on the protocol extension (wrapping single closures in a
  concrete struct inside `_rexcSpec_<Spec>`).
- **Backends.** Node omits installed closures from JavaScript while validating their vtable entries (`kind: "installed"`
  maps to vtable function kind `"0"` in `hosts/node/src/manifest.ts`). Web does not support `#[rexc(installed)]`
  (`ERR_REXC_UNSUPPORTED_PLATFORM`, omitted from `web/<Module>Spec.ts` and `.gen*.ts`).
- **Measured call cost (unchanged vs stored closures).**
  - Desktop JVM: `installed cached` 8.3 ns / 0.00 B/call, `installed getter` 9.0 ns / 0.00 B/call (vs stored `onPrimitive` 8.3 ns, `onInt` 8.6 ns, 0.00 B/call).
  - Android ART emulator (`vrcode-shared`, API 36): `installed cached` 15.3 ns / 0.0 B/call, `installed getter` 15.8 ns / 0.0 B/call (vs stored `onInt`/`onPrimitive` 15.3 ns / 0.0 B/call).
  - Apple release (`rexc-apple-fixture`): `installed cached` 13.9 ns median / 0 allocs per 100k calls (vs `iterate` 14.3 ns); `installed per-call lookup` 59.1 ns / 0 allocs per 100k calls. Swift 5 language mode passes with zero warnings (`check-swift5.mjs`).
- **Phase 4 in VRCode** is mostly done: 113 `#[rexc(installed)]` members in 30 files. Left: 8 `lateinit var …:
  RexcCallback_…` (`FrameGestures.kt`, `PhoneScreenModule.kt`) and 4 `override fun bind…` that only store closures
  (`FrameModule.kt`), so its done-when is not met yet.

## 13. As built (phase 3 in VRCode, 2026-12-16)

VRCode trunk converted the boots that `jni_boot.rs` called by hand into 45 start hooks, each in its own crate and all
`#[rexc::start(host)]`. `.rexc/link/src/lib.rs` lists them. What differs from section 8.6:

- **`JNI_OnLoad` keeps** `rexc_autolink::start()` (which now runs the hooks), `native_libraries::boot(&vm)` with its
  health log, the timing log and QuickJS's `RegisterNatives`. Nothing else needs the `JavaVM`. `xr_runtime::register`
  was in `register_all`; it is a hook now.
- **One condition for every hook: `host`.** The calls guarded by `Boot::Started` are `host` as expected
  (`has_host()` is `rexc::android::host().is_ok()`, which `native_libraries::boot` also finds). The unguarded ones
  (logging "no Rexc" and going on) are `host` too, because the Bun and Node add-on calls `start()` when it loads and a
  hook without `host` would run there, with mocks, in every Bun process. The core library loads only in the app's own
  process, where Rexc starts first, so nothing changes on the Quest.
- **No `cfg` on a hook or its re-export** (`REXC0105`). Where the old call sat behind a `cfg` (`capture`'s `shots`,
  `packs`' `rexc`, `terminal-grid`, `lib/cast/video`, the cast shell scene, `background-quest`), the hook is a function
  at the crate root with the `cfg` on its body; the module's own `boot` stays an ordinary function.
- **Hooks that join crates which cannot depend on each other** are in `modules/xr-app/menu-links` (the primary ring
  from Settings, the terminal appearance sources, the Mac-paired watch), the crate that already gathers Mission
  Control's providers. `menu_links.rs` in the owner crate is gone, and so is `lib/cast/cast-startup`, which only called
  four boots; they are hooks in `lib/cast/host/activity`, `lib/cast/phone-screen/host`, `modules/cast/kotlin` and
  `lib/cast/link-packs`. Two crates (`lib/cast/host/activity` and `windows/layout-link`) joined `link.crates`
  because they were reached only through what moved.
- **Order.** Every hook still runs before `JNI_OnLoad` returns, so "before the activity can install one" holds. They
  now run in crate-dependency order, then crate name, where the code was a list; and before `native_libraries::boot`,
  not after it (the host exists since `RexcLink.start`, and the health check only subscribes to its own module).
  Differences, none forced: `menu` and `connection` start before `frame`, `desktop-session` registers before
  `desktop/kotlin`, and `xr_runtime`'s `register` follows its `boot`. The standalone test libraries
  (`frame/standalone`, `pie`, `packs`, `settings-store`, `desktop-stream/jni-entry`, the terminal preview, `cast`'s
  device test) have no link crate, so they still call the boot functions themselves; Mobile's and the broadcast
  extension's `install()`s are iOS-only and were not touched.
