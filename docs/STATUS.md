# Status

What Rexc does today and how each part was checked. Each row is exactly one of:

- **VERIFIED BY RUNNING**: the command was run and passed, at the place given.
- **COMPILES ONLY**: the code builds, but nothing has executed it.
- **READ ONLY**: written and reviewed, not built in this form.
- **NOT DONE**: designed at most; see [PLAN.md](../PLAN.md).

Places: **macOS host** (Apple silicon), **Android emulator, API 36 (shared, through a lease)** (arm64 image on an
arm64 macOS host), **desktop JVM** (HotSpot, JDK 17, on the macOS host), **iOS simulator**.

## Test suites

| Suite | Status | Command and place | Result |
| --- | --- | --- | --- |
| Android, JVM: Rexc runtime, compiler plugin, Expo API, Expo test app | VERIFIED BY RUNNING | `./gradlew :rexc-test:test :compiler-plugin:test :api:test :test-app:test -PskipHermesEnvBuild --offline --continue` at the repository root; desktop JVM | rexc-test 61 (12 of them `LeakTest`), compiler-plugin 86 (Rexc's box and diagnostic tests in their own suites), api 213, test-app 364: all pass (2026-12-22, built from `repos.gen/expo-modules-v2-android` and `packages/dev/improve/rexc/android`; before that 2026-12-12, every test module a Spec implementation from `crates/rexc-android-mocks/generated`, the test app started from the generated `RexcAndroidMocksModules` list, Rust calling through `#[rexc::module]`) |
| Android, ART device suite (`packages/dev/improve/rexc/android/rexc-device`) | VERIFIED BY RUNNING | `am instrument` of the debug APKs (`connectedAndroidTest` equivalent); Android emulator, API 36 (shared, through a lease) | 42 tests pass (2026-12-12, Spec-first modules, the test kit on `#[rexc::module]`; built with `-PrexcAppId=rexc.device.spec`) |
| — coexistence with JNA and jni-rs (`CoexistenceTest`) | VERIFIED BY RUNNING | as above | 8/8: JNA and jni-rs attach/detach cycles on Rexc's threads; a union and a `ByteArray` through closures; two-level re-entrancy, and one stored closure re-entering itself four frames deep; a `@Rexc` call from a thread Rust did not spawn; two blocking calls on one instance from two threads; Kotlin errors reaching Rust with their codes (coded, plain, through a closure) |
| — platform objects (`SharedRefTest`, `SharedRefSurfaceTest`) | VERIFIED BY RUNNING | as above | 3/3: a `SharedRef<T>` both ways through members, closures, a property and an event; the wrong class refused; Rust's reference keeping the object alive; a `Surface` to `ANativeWindow` on a Rust thread and back |
| — activity lifecycle (`ActivityScopedTest`) | VERIFIED BY RUNNING | as above | passes, including Rust's own `rexc::on_activity` |
| — re-entrancy started by Kotlin (`ReentrancyTest`, `MainThreadReentrancyTest`) | VERIFIED BY RUNNING | as above, and the desktop JVM | Kotlin calls a Rust handler (on the device's main thread, a Kotlin thread, and the JVM test thread), the handler calls `pressKey`/`pressPrimitive`, which call the same handler again; every level returns (`key=true`, `primitive=2`), all on one thread; for a `(KeyEvent) -> Boolean` lambda and a primitive `fun interface`. Under mocks: `rexc-android-mocks/tests/reentrancy.rs` |
| — an activity known before `super.onCreate` (`EarlyActivityTest`) | VERIFIED BY RUNNING | as above | before `super.onCreate` the activity has its id, its `perActivity` state and is `currentActivity` when none was in front; one id, one state creation, one `created` for Rust's `on_activity` and for the module's event; `adopt()` on it does nothing |
| — a second process (`SecondProcessTest`) | VERIFIED BY RUNNING | as above | passes: a `Service` in `:second` with no activity and no JavaScript starts its own host while the main process runs one; Rust calls its modules (`add=5`, `counterAfter=41`) and Kotlin calls Rust's closures there; the main process's counter stays 7 (nothing shared); `requireCurrentActivity()` gives `ERR_NO_ACTIVITY` and `reactContext` `ERR_NO_REACT_CONTEXT`; no React Native library loaded |
| Expo 59 Android app (`packages/dev/improve/rexc/android/rexc-expo-app`) | VERIFIED BY RUNNING | `packages/dev/improve/rexc/android/rexc-expo-app/run-tests.sh`; Android emulator, API 36 (shared, through a lease) | debug: 9 tests pass (2026-12-12, the module a Spec implementation, its Rust on `#[rexc::module]` with no manifest or build script); release with R8: 9 tests pass before that change, not rerun since |
| Rust, Apple backend and codegen | VERIFIED BY RUNNING | `cargo test` in `crates/`; macOS host | rexc 11; rexc-decl 7; rexc-codegen 8 + samples 2 (every sample crate's `generated/` folder byte for byte); rexc-macros 2; rexc-apple-fixture suites pass: counter, closures, shared_refs (platform objects both ways, lifetimes, the wrong class, the events trait), main_actor (9 checks, including the test that an async `@MainActor` member needs no cooperative-pool thread), buffers, events, threads, expo_host, expo_registration, expo_subclass, drift, unions, rust_types, language_mode |
| Rust, Android backend on a JVM | VERIFIED BY RUNNING | `cargo test -p rexc --features jvm`; macOS host, desktop JVM | 10 tests pass |
| Rust against mocks, with no Swift built (`crates/rexc-apple-mocks`) | VERIFIED BY RUNNING | `cargo test` in `crates/rexc-apple-mocks` (its own workspace); macOS host | 21 tests pass (`mocks`, `held_closures`, `buffers`, and 16 at once in `parallel`); the test binary links no Swift (libSystem, libobjc, CoreFoundation) |
| Rust against mocks of Kotlin modules, with no JVM (`crates/rexc-android-mocks`) | VERIFIED BY RUNNING | `cargo test`, `cargo test --features mock` and `cargo test --features jvm,mock` in `crates/rexc-android-mocks` (its own workspace); macOS host | 33 tests pass in each (`mocks`, `held_closures`, `reentrancy`, `activities`, and 25 at once in `parallel`), and `buffers` with `mock` and `jvm,mock`; no JVM is started |
| Rust formatting | VERIFIED BY RUNNING | `cargo fmt --all --check` in every crate; macOS host | clean |
| Bun and Node host (`hosts/node`) | VERIFIED BY RUNNING | `bun run test` in `hosts/node`; macOS host | Bun 26 pass, Node 25 pass, including two main-actor cases |
| Swift macros and runtime | VERIFIED BY RUNNING | `swift build --build-tests && swift test` in `rexc-apple`; macOS host | 18 + 14 pass: `@RexcSpec` (the vtable and its thunks, Expo's JavaScript half byte for byte against Expo's own macro, Rust-only members left out, event emit functions and hooks) and `@RexcModule` (registration, the errors for a class with no Spec and for a hand-written `@Rexc`), the Node half from a Spec, and the runtime |
| macOS app without Expo | VERIFIED BY RUNNING | `node rexc-apple/scripts/check-mac-app.mjs --keep`; macOS host | 10 checks passed, including headless runs of the default, dead-stripped and fully stripped release binaries |
| Expo half against a stand-in expo-modules-core | VERIFIED BY RUNNING | `node rexc-apple/scripts/check-expo.mjs`; macOS host | RexcCore and the fixture build against the stand-in core from Expo's own `scripts/check-compile` (with the codecs expo-modules-jsi 59 has and it lacks, every fixed-width integer among them), in both isolation modes (none, and `-default-isolation MainActor`), and the Rust end-to-end tests pass against that build, `main_actor` included |
| A consumer in Swift 5 language mode | VERIFIED BY RUNNING | `node rexc-apple/scripts/check-swift5.mjs`; macOS host | the fixture builds in Swift 5 mode with no warning in its sources; every Rust end-to-end test of `rexc-apple-fixture` passes against that build (`language_mode` confirms the mode, `main_actor` 9 checks); the Mac example passes with every target in Swift 5 mode |
| Swift Specs generated from Rust declarations, every Apple module implemented from one | VERIFIED BY RUNNING | `rexc-codegen generate`/`check` for each Apple declaration crate (`crates/rexc-apple-fixture`, `crates/rexc-apple-fixture/expo`, `crates/rexc-counter`, the examples' and the Node host's crates); macOS host | the fixture, check-expo, the Node host and the examples build from the generated Specs |
| `rexc-buffer` under Miri | VERIFIED BY RUNNING | `cargo +nightly miri test -p rexc-buffer` in `crates/`, against a Rust-only region with the platform contract; macOS host | 0 + 10 + 1 pass |
| Expo 59 iOS app (`rexc-apple/examples/expo-app`) | VERIFIED BY RUNNING | `node rexc-apple/examples/expo-app/expo-app.mjs --app <dir> --skip-install`; iOS 27.2 simulator, headless through `xcrun simctl` | Release build and 56 checks passed in two runs across a reload. The app calls the generated Rust module APIs before React Native starts. Hermes and Rust share the same instances, and the linker removes the unused vtable |

## Capabilities

| Capability | Status | Where checked |
| --- | --- | --- |
| Rust → Kotlin sync calls, properties, records, enums, unions, lists, maps, byte and primitive arrays | VERIFIED BY RUNNING | desktop JVM; Android emulator |
| Rust → Kotlin `suspend` and `Promise` members, with cancellation on drop | VERIFIED BY RUNNING | desktop JVM; Android emulator |
| Rust → Swift sync, `async throws`, properties, records, enums | VERIFIED BY RUNNING | macOS host |
| Records, enums and unions declared in Rust: Swift and the Rust codec generated from one Rust file or several (each at its own module path, a type using another file's, two of one name an error naming both files), the bindings using the Rust types, nested types, a mismatch failing generation | VERIFIED BY RUNNING | macOS host (`cargo test -p rexc-apple-fixture --test rust_types`, `cargo test -p rexc-codegen --test samples`) |
| Kotlin generated from Rust declarations: `@Record` classes, `Enumerable` enums, `@Union` sealed interfaces, each module's Spec and the registration list | VERIFIED BY RUNNING | macOS host (`cargo test -p rexc-codegen --test samples`); desktop JVM (`rexc-test` and `test-app` compile `crates/rexc-android-mocks/generated` and implement its Specs; `RegistrationTest` starts the test app from the generated list). Unions also follow Expo's JavaScript rules (see PLAN.md) |
| Rust → Swift unions (`@RexcUnion`: tags, one value, labeled values as a record) as arguments, results, arrays, optionals, closure values, event payloads and async results; one Rust enum for a Swift and a Kotlin union that agree | VERIFIED BY RUNNING | macOS host (`cargo test -p rexc-apple-fixture --test unions --test drift`, `cargo test -p rexc-decl --test modules`, `a_union_case_with_one_named_value_crosses_as_that_value`) |
| A `@RexcUnion` whose every case carries one value, in JavaScript (Expo's `@Union`) | COMPILES ONLY | against the stand-in expo-modules-core (`check-expo.mjs`); no JavaScript engine has run it. Any other `@RexcUnion` throws `ERR_REXC_NOT_IN_JAVASCRIPT` there |
| Events from Kotlin and Swift to Rust, with start and stop hooks shared with JavaScript | VERIFIED BY RUNNING | macOS host; desktop JVM; Android emulator (Expo app) |
| Closures in both directions, sync and async | VERIFIED BY RUNNING | macOS host; desktop JVM; Android emulator |
| One instance shared by Rust and Hermes in an Expo 59 app | VERIFIED BY RUNNING | Android emulator (debug and R8 release); iOS simulator |
| Drift detected at bind, naming the member | VERIFIED BY RUNNING | macOS host; desktop JVM |
| Android host lookup by Rust, rebinding after a host restart | VERIFIED BY RUNNING | desktop JVM; Android emulator |
| Coexistence with JNA and jni-rs (no cached `JNIEnv`) | VERIFIED BY RUNNING | desktop JVM; Android emulator |
| Kotlin exceptions reach Rust as `rexc::Error` with the thrown code (sync, async, through a closure) | VERIFIED BY RUNNING | desktop JVM; Android emulator (`CoexistenceTest`, `NoJavaScriptTest`) |
| A stored closure re-entering itself through a `@Rexc` member, four frames deep | VERIFIED BY RUNNING | desktop JVM; Android emulator (`CoexistenceTest`) |
| Activity lifecycle in Kotlin (`perActivity`) and in Rust (`on_activity`) | VERIFIED BY RUNNING | Android emulator |
| `rexc::on_activity` with one shape on every backend (a `rexc::Subscription`), and under mocks the lifecycle a test reports (`rexc::mock::activity`): alive activities first, then each change; a subscription dropped hears nothing; `Created` twice or `Destroyed` of an unknown activity refused with `ERR_REXC_MOCK_ACTIVITY`, as is a report from a thread without the guard; a guard dropping, `exclusive()` or a module's `mock()`, forgets the activities and listeners of its test | VERIFIED BY RUNNING | macOS host (`rexc-android-mocks/tests/activities.rs`, 5 tests on the Apple backend, with `mock` and with `jvm,mock`); Android emulator for the real lifecycle (`ActivityScopedTest`, `EarlyActivityTest`) |
| `RexcBuffer` between Kotlin and Rust, views and snapshots | VERIFIED BY RUNNING | desktop JVM; Android emulator |
| `RexcBuffer` between Swift and Rust, views and snapshots | VERIFIED BY RUNNING | macOS host |
| A `RexcBuffer` or a `SharedRef` as an async member's result (Kotlin `suspend`, Swift `async`, and Swift's sync `@MainActor` members, which Rust calls as async), decoded as the call completes: Rust holds it like a synchronous result, and a call that completes and is dropped unawaited leaks nothing | VERIFIED BY RUNNING | desktop JVM (`BufferTest`, `SharedRefTest`: held, freed after Rust drops it, unawaited, a closed buffer refused with `ERR_REXC_BUFFER_CLOSED`); macOS host (`cargo test -p rexc-apple-fixture --test buffers --test shared_refs`: live block counts and liveness; a closed buffer arrives closed, as from a sync Swift member); compiler and macro diagnostics (`rexcShapeErrors`, `swift test`). Kotlin `Promise<RexcBuffer>` results are still refused |
| `RexcBuffer` as an `ArrayBuffer` to Hermes on Apple | COMPILES ONLY | against the stand-in expo-modules-core (`check-expo.mjs`); no JavaScript engine has run it |
| `RexcBuffer` bytes readable from JavaScript on Android | NOT DONE | Expo Modules 2.0 v0.3.2 has no `ArrayBuffer` |
| Async `main_actor` members started on the main actor (`Task.immediate` on 26 and later) | VERIFIED BY RUNNING | macOS host (`cargo test`, `bun run test`) |
| Rust services and start hooks (`#[rexc::service]`, `#[rexc::provide]`, `#[rexc::start]`, REXC.md section 17) | VERIFIED BY RUNNING | `bun test __tests__/services.test.ts __tests__/autolinking.test.ts` and `bun __tests__/services-fixture/devices.ts` in `hosts/node`; `cargo test -p rexc-decl -p rexc --test services`; macOS host, Bun and Node, wasm, Android emulator (arm64, API 36) | 2026-12-16: in `services-fixture`, a crate calls a service that a crate depending on it provides. The call goes through in the Bun and Node add-on, in the web build, in a program that owns its link crate on macOS (the Apple backend) and on the Android emulator; the start hooks run after the services, a crate's after those of the crates it depends on, and the `host` hook is skipped where there is no host. The Android and iOS simulator libraries build. Not run in an app: an iOS simulator or an Android app with a `RexcHost`. 2026-12-23: on macOS, `rexc_autolink::install_services()` installs the services without a hook and `start()` may follow, and a `try_service` that finds nothing is reported once on stderr (`cargo test -p rexc --test missing_service`); the report on the web's console and on Android was not run |
| Web (wasm): `#[rexc::listener]` parameters of Rust module and object methods, delivered after the current JavaScript task; `ActivityId` and `SharedRef` members of platform modules (REXC.md section 16) | VERIFIED BY RUNNING | `bun test __tests__/web-fixture/web-roundtrip.test.ts` in `hosts/node` after `rexc rust build --platform web` in `__tests__/web-fixture`; `cargo test -p rexc-codegen` | 2026-12-23: `WebCounter.mount` calls its listener after the Rust call returns and the closure table is back to its size; `WebRust.watch` keeps a listener past the call, whose five methods take borrowed records, lists and strings, options, bytes, a map and a `u64`, arrive in order (also when Rust drops the listener in the same task, or one of them throws), and a refused call frees its listener; `activityLabel` and `sharedKind` reach the web platform half. Not run in a browser or an app |
| Sync `main_actor` members: in place on the main thread, `ERR_REXC_NOT_MAIN_THREAD` elsewhere, Rust `name()` and `name_now()` | VERIFIED BY RUNNING | macOS host (`cargo test`, `bun run test`) |
| A sync `main_actor` member's JavaScript half under Expo (a promise that hops to the main actor) | COMPILES ONLY | against the stand-in expo-modules-core (`check-expo.mjs`, both isolation modes); no JavaScript engine has called it |
| Bun and Node: sync, async with `AbortSignal`, records, events, reserved names | VERIFIED BY RUNNING | macOS host |
| Bun and Node: closures, `RexcBuffer` and `@RexcUnion` parameters | NOT DONE | such members throw `ERR_REXC_NOT_ON_NODE` |
| TypeScript types and named functions for the Node half (`rexc-node-types`) | VERIFIED BY RUNNING | macOS host (`bun run test` in `hosts/node`); both runtimes use the Rust declarations’ `generated/rexc.json` and check the Apple vtable fingerprints |
| `rexc-codegen check`: every generated file byte for byte against the declarations, naming the stale files and the declarations that changed them; `generated/rexc.json`, the declared model for tools (REXC.md 6.7) | VERIFIED BY RUNNING | macOS host (`check_names_the_stale_files_and_the_declarations_that_changed_them`, `rexc_json_holds_each_member_s_text_and_the_fingerprint_the_specs_pin` in rexc-codegen; `check` clean for `rexc-android-mocks`, `rexc-apple-mocks`, `rexc-shared-types`, `rexc-counter`) |
| A declaration another macro produced refused (REXC0106) | VERIFIED BY RUNNING | macOS host (rexc-macros unit tests; a `quote!`-produced trait refused and a written-out one accepted in a scratch crate) |
| Runs on a physical iOS device | NOT DONE | only the simulator has run |
| Runs on a physical Android device | VERIFIED BY RUNNING | Meta Quest 3, release build (benchmarks below, run by the project owner) |
| Android ABIs other than arm64-v8a | NOT DONE | the example apps build arm64-v8a only |
| Primitive closures without boxing, Android: a `fun interface` of `Int`, `Long`, `Float`, `Double` and `Boolean` (or `Unit`) as a closure parameter; Rust's closure behind it is called with 64-bit slots through one static native method (`rexc_api.closure_new_slots`, appended), 0 bytes a call; Rust sees the lambda type's canonical text; JavaScript functions behind one box through the same slots; any other `fun interface` parameter is a compile error | VERIFIED BY RUNNING | desktop JVM (`PrimitiveClosureAllocationTest`: 0.00 against 32 bytes a call, and 0.00 for a `fun interface` with nothing in and `Unit` or `Boolean` out; `ClosureTest`, every kind, a negative zero and a NaN; `JavaScriptAndRustTest`; compiler-plugin `rexcPrimitiveFunInterface` box and `rexcPrimitiveFunInterfaces` diagnostics); Android emulator (`ArtBenchmarkTest` asserts under 1 byte a call for `IntToInt`, `Action` `() -> Unit` and `Ready` `() -> Boolean`: 0.0 bytes each, against 32.0 through `(Int) -> Int`; `ClosureTest`) |
| Record readers and writers kept by each thread, Android (`RecordBuffers`): a record crossing makes neither | VERIFIED BY RUNNING | desktop JVM (`PrimitiveClosureAllocationTest`: under 1 byte a call for `(KeyEvent) -> Boolean`); allocation on ART and the time saved NOT MEASURED |
| Small closure results in the caller's stack buffer, Apple: up to 1 KiB, a larger one from `malloc` | VERIFIED BY RUNNING | macOS host (`cargo test --test primitive_closures`: 1 allocation for 100,000 calls of `(Int) throws -> Double?`; results of 0 bytes to 300,000, on both sides of the room, and errors as long); the time saved NOT MEASURED |
| Closure arguments that borrow (`&[u8]`, `&str`, `Closure::borrowing`) | VERIFIED BY RUNNING | macOS host (`primitive_closures`: 2 allocations fewer a call than a closure that copies its bytes and name); desktop JVM (`ClosureTest`: bytes under and over the thread's buffer, while the closure calls back into Kotlin); mocks; wasm; the time saved NOT MEASURED |
| Primitive closures without allocation, Apple: a sync closure parameter of `Bool`, `Int32`, `Int`, `Int64`, `Float` and `Double` only is called through `RexcRustFunction.callSlots` (a fourth function in a closure's encoding) | VERIFIED BY RUNNING | macOS host (`cargo test --test primitive_closures`: libmalloc's `malloc_logger` counts 6 allocations for 100,000 calls, all in the member call around them, against 300,006 through the encoded path; errors and panics keep their codes) |
| A Rust view of a `RexcBuffer` made per call (Android): the buffer remembers the last Rust layout checked (`rexc_buffer_api.layout_known`, `layout_remember`, appended), and a buffer handed over again reuses its address | VERIFIED BY RUNNING | desktop JVM and Android emulator (`BufferTest`: drift, a remembered layout, another layout, a closed buffer); `ArtBenchmarkTest` below |
| Extern types in the generator | NOT DONE | |
| Platform objects (`SharedRef<T>`) between Kotlin and Rust, both ways: members, closures, properties, events | VERIFIED BY RUNNING | desktop JVM; Android emulator (`SharedRefTest`) |
| A `Surface` through `SharedRef` into `ANativeWindow` and back | VERIFIED BY RUNNING | Android emulator (`SharedRefSurfaceTest`) |
| Platform objects on Apple: Rust's `rexc::SharedRef` | VERIFIED BY RUNNING | macOS host (`cargo test`: retain counts, lending and adopting) |
| Platform objects (`SharedRef<T>`) between Swift and Rust, both ways: members (sync, async, `@MainActor`), closures, a property, events; kept by Rust across calls and threads, released on drop; the wrong class refused before the member runs (`ERR_ARGUMENT_CAST`), with nothing leaked | VERIFIED BY RUNNING | macOS host (`cargo test -p rexc-apple-fixture --test shared_refs`; macro positions in `swift test`). Plain Swift classes and a CFString; no `IOSurface` or `CAMetalLayer`, and JavaScript through Expo is not run |
| Platform objects on Bun and Node | NOT DONE | such a member throws `ERR_REXC_NOT_ON_NODE`; such an event isn't delivered |
| Views under `@RexcModule` callable from Rust | NOT DONE | |
| Rust tests against mocks of Swift modules, with no Swift built or linked (`rexc`'s `mock` feature, `<Module>Mock`): sync, async, `@MainActor`, closure and event members, `ERR_REXC_NOT_MOCKED` | VERIFIED BY RUNNING | macOS host (`cargo test` in `crates/rexc-apple-mocks`, platform objects included; the test binary links no Swift: libSystem, libobjc, and CoreFoundation for the objects the test makes) |
| Rust tests against mocks of Kotlin modules, with no JVM (`<Module>Mock` on every host but the Android backend; there with `rexc`'s `mock` feature): sync, async, property get and set, closure and event members, `ActivityId`, `ERR_REXC_NOT_MOCKED`; the generated Kotlin-module API compiles on a Mac with no `cfg` | VERIFIED BY RUNNING | macOS host (`cargo test` in `crates/rexc-android-mocks`, Apple backend, `mock`, and `jvm,mock`) |
| A mock keeps a closure past the installing call (`Closure::hold`, `rexc::HeldClosure`, `rexc::HeldAsyncClosure`) and calls it later from another thread; the owner dropping it revokes it for the holder, `detach()` leaves it to the holder until the last one is dropped | VERIFIED BY RUNNING | macOS host (`held_closures` in `crates/rexc-apple-mocks`, and in `crates/rexc-android-mocks` on the Apple backend, `mock`, and `jvm,mock`) |
| Mock tests on cargo's parallel threads: `<Module>::mock` returns a `rexc::mock::Mocked` guard that holds one process-wide, re-entrant mock lock, and on drop puts back the mock before and removes the listeners subscribed since; `rexc::mock::exclusive()` for a test of the unmocked state | VERIFIED BY RUNNING | macOS host: `rexc-android-mocks/tests/parallel.rs` (25 tests at once, Kotlin-module mocks, events, a thread the code spawns, two modules in one test, a leaked subscription removed) and `rexc-apple-mocks/tests/parallel.rs` (16, Swift-module mocks); with the lock disabled the Kotlin file failed on 3 runs of 3 |
| A mock's event sender, `emit_<event>`, for Kotlin and Swift modules alike | VERIFIED BY RUNNING | macOS host (`cargo test -p rexc-android-mocks -p rexc-apple-mocks`, `mocks`) |
| A member named as the generated API (`get`, `try_get`, `bind`, `bind_as`, `raw`, `mock`, `subscribe_all`, `signatures`), or two generated methods of one name (a member and a property, a setter, an event's `on_<event>` or `emit_<event>`), fails at the declaration with one message on Android, Apple and under mocks instead of E0592 on one backend | VERIFIED BY RUNNING | macOS host (`cargo test -p rexc-decl --test modules`, `a_member_named_as_a_derived_method_fails`) |
| One `rexc::Bound<T>` on every backend and under mocks (a handle that dereferences to the module): `helper(&module)` with `module = Module::try_get()?` is the same code and clippy-clean against Swift modules, Kotlin modules, and their mocks | VERIFIED BY RUNNING | macOS host (`cargo clippy --all-targets -- -D warnings` in `crates/rexc-apple-mocks`, and in `crates/rexc-android-mocks` on the Apple backend, `mock`, and `jvm,mock`; `clippy::needless_borrow` in `crates/rexc-android-testkit`, the Android backend that calls Kotlin) |
| Closures of up to 8 arguments both ways (Rust `Args` tuples to 8; Kotlin lambdas of 5 to 8 arguments, sync, `suspend` and `Promise`); wider closures and Kotlin members of more than 8 arguments refused at compile time by the Swift macro, the compiler plugin and rexc-codegen, each naming a record as the fix | VERIFIED BY RUNNING (sync closures of 8 and the diagnostics) | macOS host (`a_closure_takes_eight_arguments` in `rexc-apple-fixture`; `swift test`, the `rexc-closure-arity` case; `cargo test -p rexc-decl --test modules`, `a_closure_takes_at_most_eight_arguments`); desktop JVM (`ClosureTest` `spread:`, compiler-plugin `rexcArityErrors`); Android emulator (`ClosureTest` in `rexc-device`). Kotlin `suspend` and `Promise` lambdas of 5 to 8 arguments: COMPILES ONLY |
| A union inside a union and inside a record (optional and in a list), both ways, every case of the inner union: Rust-declared (Kotlin `@RexcUnion` holding an `@Union`; Swift `@RexcUnion`), Kotlin-declared (`@RexcUnion` holding `@Union`, directly and in an `@Record` case), and Swift-declared (`Shape.nested(Length)`); the canonical form writes the inner union out in full; an Android `@Union` holding a union is a compile error naming `@RexcUnion` | VERIFIED BY RUNNING | desktop JVM (`JavaScriptAndRustTest`: `Changes` `Answered`, `Asked`, `aim`; compiler plugin `rexcUnion` box and `rexcUnionErrors`); macOS host (`rust_types` in rexc-apple-fixture, `a_union_that_holds_itself_is_named_inside_itself` in rexc-decl, `generated_folders_are_current` in rexc-codegen, against the committed output); the ART device suite does not run `JavaScriptAndRustTest` |
| Two union cases of one type (`Suspended(WindowId)` and `Forget(WindowId)`, `Paused { reason }` and `Resumed { reason }`): generated as a `@RexcUnion` with a comment that says what to do; both cases cross and stay distinct | VERIFIED BY RUNNING | desktop JVM (`JavaScriptAndRustTest`); macOS host (`generated_folders_are_current` in rexc-codegen, against the committed output) |
| Types one crate declares in Rust and another crate's modules use (a path dependency on the owning crate, REXC.md 6.1): the owner writes one Kotlin class per type into a Gradle project the users depend on; two modules in two Gradle projects take them (members, an event, a Rust closure, JavaScript calls) and the using crate's own union and record hold them; the bindings import them from the owner's path and declare none; a Kotlin compilation using a union another one declared lists its cases in the declaring order (nested classes), and refuses one with cases declared outside it | VERIFIED BY RUNNING (desktop JVM) | desktop JVM (`JavaScriptAndRustTest`: `crates/rexc-shared-types`, `Changes` and `Placements`); macOS host (`generated_folders_are_current` in rexc-codegen, against the committed output of `crates/rexc-shared-types` and `crates/rexc-android-mocks`). Swift: generation tested only, not compiled into a Swift module |
| Android `@RexcUnion`: a union JavaScript can't tell apart (cases with the same fields or type, a nullable single value) through a parameter and result, a closure's argument and result, a property and an event, both ways, every case; generated from the Rust declaration (`rexc-codegen` writes `@RexcUnion` for such a union); `@RS` members and events left out of JavaScript; a JavaScript-visible member reaching one is a compile error | VERIFIED BY RUNNING | desktop JVM (`JavaScriptAndRustTest`, the `Changes` module of `rexc-test` and `crates/rexc-android-testkit/src/changes.rs`; the compiler plugin's `rexcUnion` box and `rexcUnionErrors` diagnostics tests); macOS host (`generated_folders_are_current` in rexc-codegen, against the committed output) |
| Every event of a module from Rust in one call: `<Module>Events` (one defaulted method per event, `failed` for a payload that fails to decode) and `subscribe_all`, which returns one subscription | VERIFIED BY RUNNING | desktop JVM (`JavaScriptAndRustTest`, the `Changes` scenario); macOS host (`crates/rexc-android-mocks` against mocks; `subscribe_all` in `rexc-android-mocks`' `mocks` test); generated for Swift modules too, which compile in `rexc-apple-fixture` and `rexc-apple-mocks` but no test subscribes one |
| Per-activity state looked up by the activity itself (`PerActivity[activity]`, `getOrNull(activity)`) and `RexcActivities.activityId(activity)`; `rexc::ActivityId` and `rexc::ActivityChange` on every host | VERIFIED BY RUNNING | Android emulator, API 36 (`ActivityScopedTest`); macOS host (`crates/rexc-android-mocks` uses `rexc::ActivityId` on the Apple backend) |
| Unsigned integers on Android: a Rust-declared `u8`/`u16` field is a Kotlin `Int` and a `u32` a `Long` (alone, optional, in a list or map), with the range in the KDoc; Rust refuses a value past the range with `ERR_REXC_DECODE`; a `u64` field is an error at generation naming `i64`; Kotlin's `UByte`/`UShort`/`UInt`/`ULong` in a `@Rexc` member is a compile error naming the signed type (`REXC_UNSIGNED_INTEGER`) | VERIFIED BY RUNNING | desktop JVM (`JavaScriptAndRustTest`: `Sizes` with every maximum through a Kotlin member and back, `256` in a `u8` refused, JavaScript passing `4294967295`); macOS host (`cargo test -p rexc --features jvm` codec test, `generated_folders_are_current` in rexc-codegen, against the committed output, `Sizes`); compiler-plugin `rexcUnsigned` diagnostics. Swift keeps `UInt8`…`UInt64` as before |
| Rust doc comments carried into the Kotlin generated from Rust declarations (KDoc on types, fields and cases) | VERIFIED BY RUNNING | macOS host (`generated_folders_are_current` in rexc-codegen, against the committed output); desktop JVM (`rexc-test` compiles the generated, documented `Types.kt`) |
| JavaScript listening to a `@RS` event (Android): `addListener` throws "'change' is @RS: only Rust hears it..." (the module's descriptor carries the names, Rexc's trailer) | VERIFIED BY RUNNING | desktop JVM with Hermes (`JavaScriptAndRustTest`) |
| `@RS` functions, properties and events absent from the typegen report the TypeScript is generated from | VERIFIED BY RUNNING | desktop JVM (compiler-plugin typegen golden `rexcRs.exports.json`: the module keeps `add`, `counter` and `onTick` only) |
| Rust doc comments carried into the Swift generated from Rust declarations (`///` on types, fields and cases, a union case's values as `- name: doc`) | VERIFIED BY RUNNING | macOS host (`generated_folders_are_current` in rexc-codegen, against the committed output; the fixture's generated `Types.swift` compiles with them) |
| `RexcBuffer` and `RexcBuf` in an Apple mock build: blocks allocated, shared, viewed and freed by Rust (`rexc::apple::buffer`, the `mock_blocks` module, the same header and rules as RexcCoreC's), `RexcBuf` freed with libc `free` on every Apple build | VERIFIED BY RUNNING | macOS host (`cargo test --test buffers` in `crates/rexc-apple-mocks`: clone, encode and adopt, a view, drift, close, the last reference freeing the block, a `RexcBuf` dropped; it failed to link before) |
| `RexcBuffer` against Kotlin mocks on the Android backend: `RexcBuffer::allocate` with no host or JVM under `mock` (the Apple mock's blocks, moved to the `mock_blocks` module, behind a buffer table of librexc-core's shape), `holders()`, `RexcBuffer::live_blocks()`; a mock hands out a buffer it keeps, writes into one it is given, keeps one past the call; drift, close and the last reference freeing each block; a view's error converting to `rexc::Error` | VERIFIED BY RUNNING | macOS host (`rexc-android-mocks/tests/buffers.rs` with `mock` and with `jvm,mock`; `rexc-apple-mocks` buffers unchanged) |
| A module target in Swift 5 language mode (RexcCore and the macros stay in Swift 6 mode) | VERIFIED BY RUNNING | macOS host (`check-swift5.mjs`); not with expo-modules-core or the Node half |

## Benchmarks

All numbers are medians. Shared machines were under load during several runs, so compare rows within one table,
not across tables.

### Android: Rust and Hermes calling Kotlin

Android emulator, API 36, arm64 macOS host, Expo 59 app, release build, ns per call:

| Call | ns |
| --- | --- |
| Rust → Kotlin `add(Int, Int)` | 37.6 |
| Rust → Kotlin property get | 33.4 |
| Rust → Kotlin `greet(String)` | 399 |
| Rust → Kotlin `centroid(List<Point>)` | 256 |
| Kotlin → Rust closure `(Int) -> Int` | 83.5 (32 B allocated per call) |
| Floor: a static `external fun` into the same Rust library | 8.7 |
| Hermes → Kotlin `add` | 146.6 |
| Hermes → Kotlin property get | 145.5 |
| Hermes → Kotlin `greet` | 478.6 |
| Hermes → Kotlin `centroid` | 745.6 |

Meta Quest 3, release build (measured by the project owner):

| Call | ns |
| --- | --- |
| Kotlin → Rust closure `(Int) -> Int` | 318 |
| Kotlin → Rust closure `(KeyEvent) -> Boolean` | 497 |
| Bytes boxed per generic closure call | 32 |

An earlier build, same app, release with R8 (ns per call):

| Call | Emulator, Rust | Emulator, Hermes | Quest 3, Rust | Quest 3, Hermes |
| --- | --- | --- | --- | --- |
| `add` | 34.3 | 110.0 | 186.6 | 526.9 |
| property get | 29.7 | 112.8 | 189.6 | 523.7 |
| `greet` | 399 | 405 | 1560 | 1787 |
| `centroid` | 263 | 647 | 1016 | 2801 |
| closure `(Int) -> Int` | 86.9 (32 B) | | 272.9 (32 B) | |
| floor | 9.9 | 5.5 (a JS function) | 38.3 | 11.8 (a JS function) |

### Android: primitives and buffers, before and after

Android emulator, API 36, release build of `rexc-device` (`ArtBenchmarkTest`), the same session, median of 7 rounds of
100,000 calls, ns per call and bytes allocated per call. "Before" is the tree before the view and buffer changes, with
the closure row taken through a lambda `(Int) -> Int`, the only shape there was.

| Call | Before | After |
| --- | --- | --- |
| Kotlin → Rust closure through `(Int) -> Int` | 124.4 (32 B) | 127.3 (32 B) |
| Kotlin → Rust closure through a `fun interface` `(Int) -> Int` | (no such path) | 19.1 (0 B) |
| Floor: a static `external fun (I)I` | 11.2 | 11.2 |
| Rust → Kotlin `add(Int, Int)` | 53.5 | 51.2 |
| Rust → Kotlin `add` with `try_get()` each call | 62.1 | 62.0 |
| Floor: a raw JNI static call from Rust | 21.2 | 21.9 |
| Rust → Kotlin `frame()` returning a `RexcBuffer` | 203.3 | 170.1 |
| `frame()` and a `view::<Frame>()` each call | 6,588 (584 B) | 210.4 (0 B) |
| Floor: a raw JNI call returning a `ByteBuffer` | 55.5 | 55.2 |

Where the rest of a down-call goes: `add` pays the thread's `JNIEnv` lookup (asked of the VM each call, on purpose:
`CoexistenceTest`) and a virtual `CallIntMethodA` where the floor makes a static call with the env it was given. A
`RexcBuffer` result pays a global reference Rust owns and deletes on drop, which keeps the memory alive while Rust
holds it; the floor keeps nothing. A view per call cost 6.6 µs because each sent the layout's canonical text to Kotlin.

### Android: Spec-first against class-first

Android emulator, API 36, release builds of `rexc-device` (`ArtBenchmarkTest`), class-first (Rexc `trunk` before S2) and
Spec-first (`android-spec`) installed in turn in one session, two runs each, median of 7 rounds of 500,000 calls, ns
per call (bytes per call).

| Call | Class-first | Spec-first |
| --- | --- | --- |
| Rust → Kotlin `add(Int, Int)` | 42.3, 42.4 (0.2 B) | 41.5, 41.3 (0.2 B) |
| Rust → Kotlin property get | 37.7, 38.2 | 37.5, 37.7 |
| Rust → Kotlin `greet(String)` | 404, 397 (144 B) | 404, 406 (144 B) |
| Rust → Kotlin `centroid(List<Point>)` | 294, 302 (232 B) | 295, 305 (232 B) |
| Kotlin → Rust closure `(Int) -> Int` | 99.3, 97.2 (32 B) through a lambda | 12.2, 12.3 (0 B) through the generated `fun interface` |
| Kotlin → Rust primitive `fun interface` `(Int) -> Int` | 14.1, 13.0 (0 B) | 12.4, 12.2 (0 B) |
| Kotlin → Rust closure `(KeyEvent) -> Boolean` | 133.9, 131.9 (16 B) | 137.8, 138.8 (16 B) |
| Floor: a static `external fun (I)I` | 9.5, 9.1 | 9.3, 9.4 |

A member call costs the same: the trampoline calls the implementing class's override directly. Every closure with
primitive types now takes the slot path. A closure with a record pays about 5 ns for the generated interface's wrapper
around the boxed lambda until S7.

### Android: a closure that returns a record, on a Quest

NOT MEASURED. `ArtBenchmarkTest` has the series `kotlin->rust closure (KeyEvent)->KeyEvent`, which
crosses a record both ways. To measure it on a headset, build the two APKs at the top of this repository and give them
to the script, which shows nothing on the device, changes no setting, refuses to run when either package is installed
already, and uninstalls both when it ends:

```sh
./gradlew -PrexcBench :rexc-device:assembleRelease :rexc-device:assembleReleaseAndroidTest
cd packages/dev/improve/rexc/android/rexc-device
cp build/outputs/apk/release/rexc-device-release.apk rexc-device.apk
cp build/outputs/apk/androidTest/release/rexc-device-release-androidTest.apk rexc-device-test.apk
REXC_CLASSES=rexc.device.ArtBenchmarkTest ./run-on-device.sh <adb-serial>
```

Compare three of its `RexcBench` lines from the same run: `(KeyEvent)->KeyEvent`, `(KeyEvent)->Boolean` (a record one
way) and `floor: static external fun (I)I`. Each has the median and the bytes allocated per call. Keep the headset awake
and cool, and repeat the run if its rounds spread. For a before and after, build this commit and the one before the
record readers were kept (`git log -- packages/dev/improve/rexc/android/api/kotlin/io/github/expo/modules/v2/records`),
and alternate them.

### Apple: Rust and Hermes calling Swift

`cargo bench -p rexc-apple-fixture --bench calls`, release, Apple silicon Mac, median of 15 rounds of 200,000 calls
(async: the same, one `rexc::block_on` per call). Modules bound from their generated Specs (vtable v2), measured
2026-12-12 before and after the generated Rust method and `RexcBuf`'s drop were inlined (`a2fade8f`); two runs each.
The first column is the class-first binding of 2026-11, measured before the codec moved to Expo's binary layout.

| Call | Class-first (ns) | Spec, before inlining (ns) | Spec (ns) |
| --- | --- | --- | --- |
| `add` (direct) | 0.9 | 2.8 | 1.2–2.2 (min 0.9) |
| property `ready` (direct) | 0.9 | 2.8 | 0.9 |
| `noop()` (buffer) | 0.9 | 2.8 | 0.9 |
| `echo(String)` (buffer) | 111.5 | 155–160 | 138–142 |
| record round trip (buffer) | 307.5 | 505–527 | 468 |
| `clear()` (async) | | 8,070–9,048 | 6,311–6,548 |
| Swift → Rust closure `(Int) throws -> Int` | 64.6 | 13.5 | 13.4–13.7 |
| `map` through a closure, per item | 198.8 | 278–282 | 262–272 |
| Pure-Rust control | 2.4 | 2.2–2.3 | 2.2 |

- The Swift thunk of `add` is `adds; ret`: what remains is Rust's side of the call. Before the fix it paid two
  out-of-line calls besides the thunk, the generated method (not generic, so not inlined across crates) and the error
  buffer's drop.
- `add`'s spread is the benchmark's: `black_box` writes both arguments to one stack slot, so each call waits on
  store-to-load forwarding. A raw call of the thunk pointer measures the same.

Expo's binary layout for strings, compared with the earlier codec (`swiftc -O -wmo`): a 16-character non-ASCII string
76 → 615 ns, 1 KiB 1.6 → 7.1 µs; ASCII strings cost the same or less.

iOS simulator, Expo 59 with Hermes, Release, median of 5 (ns per call):

| Member | Hermes (plain class / `Module` subclass) | Rust |
| --- | --- | --- |
| `add` | 77.0 / 81.5 | 0.9 |
| no-op | 52.4 | 0.9 |
| `echo` | 105.4 | 107.1 |
| record | 770.2 | 318.8 |

Dead stripping in that build: the app binary went from 756,200 to 700,216 bytes, 469,048 stripped.

### Buffers

Meta Quest 3, release build, phase checks off:

| Path | Cost |
| --- | --- |
| Kotlin view, one field set + get | 22.0 ns |
| 196 field reads, views / snapshot | 2,220 / 380 ns |
| Rust view, one field | 1.06 ns |
| Frame driven by Kotlin | 327 ns (553 ns with checks) |
| Frame driven by Rust | 693 ns, against 2,582 ns copying a `ByteArray` |
| Hand-over Kotlin → Rust / Rust → Kotlin | 703 / 215 ns |
| Call-scoped 1 MB / 16 MB | 892 / 721 ns, against 0.99 / 23.8 ms as `ByteArray` |

Android emulator, API 36, release:

| Path | Cost |
| --- | --- |
| Kotlin view, one field set + get | 6.3 ns |
| 196 field reads, views / snapshot | 1,763 / 148 ns |
| Rust view, one field | 0.72 ns |
| Frame driven by Kotlin / by Rust | 157 / 303 ns |
| Hand-over Kotlin → Rust / Rust → Kotlin | 214 / 43 ns |
| Call-scoped 1 MB / 16 MB | 213 / 198 ns, against 0.49 / 10.7 ms as `ByteArray` |

macOS host, release (`cargo bench --bench buffers`):

| Path | Cost |
| --- | --- |
| Rust view, one field | 0.54 ns |
| Swift view, one field | 1.49 ns |
| Swift frame, views / snapshot | 17.2 / 47.8 ns |
| Hand-over Swift → Rust / Rust → Swift | 357 / 155 ns |
| Frame driven by Rust | 414 ns, against 1,310 ns copying |
| Call-scoped 1 MB / 16 MB | 97 / 80 ns, against 106 µs / 2.13 ms as `Data` |

Zero allocation per frame is asserted with `malloc_logger` on Apple, in optimized builds.

### Bun and Node: the generated Node half against NodeSwift

`bun bench/_rexc-bench.ts --build --runs 3` in `hosts/node`, macOS, Apple silicon, release builds, a machine under
load; median of all batches over 3 fresh processes. The NodeSwift column is an add-on with the same Swift bodies.
Results: `hosts/node/bench/results/`.

| Measurement | NodeSwift (Bun) | Rexc (Bun) | NodeSwift (Node) | Rexc (Node) |
| --- | --- | --- | --- | --- |
| `add(1, 2)` | 4456 ns | 123 ns | 4325 ns | 112 ns |
| echo 16 B | 3571 ns | 209 ns | 3117 ns | 255 ns |
| echo 1 KB | 4791 ns | 423 ns | 3525 ns | 466 ns |
| async, one at a time | 71.4 µs | 15.2 µs | 73.6 µs | 20.5 µs |
| async, 256 in flight | 93.3 k/s | 595 k/s | 59.4 k/s | 345 k/s |
| 100k events from another thread | 493 ms | 60.4 ms | 1221 ms | 139 ms |
| RSS at the end | 388 MB | 48.9 MB | 154 MB | 116 MB |
| load library | 5.61 ms | 6.11 ms | 6.13 ms | 2.40 ms |

Main-actor hop, one at a time, with the main run loop pumped (Bun):

| Build | NodeSwift | Rexc |
| --- | --- | --- |
| Before: Rexc awaited `MainActor.run { true }` from a global-executor task | 13.2 µs | 35.4 µs (19.2–103) |
| After: `@MainActor @Rexc func onMain() async -> Bool`, started on the main actor | 12.0 µs | 1.96 µs (1.90–2.07) |

Two other Node paths, a generic host over Rexc's C table written in Swift and one written in Rust, were measured in
run 1 and rejected; their numbers remain in `hosts/node/bench/results/run-1-all-paths.md` as evidence only.
