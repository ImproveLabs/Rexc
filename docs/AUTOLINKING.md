# Autolinking

Install `@improvelabs/rexc` and the module packages as app dependencies. Each module ships its generated
TypeScript, Kotlin and Swift alongside its Rust sources. The app needs Node 26, Cargo and the Rust targets
for its architectures. The [fixture](../hosts/node/__tests__/autolinking/app) uses two local packages.

## App setup

Add these entries to the existing blocks in `android/settings.gradle.kts`. Adjust the included build path
if the package manager hoists Rexc above the app.

```kotlin
pluginManagement { includeBuild("../node_modules/@improvelabs/rexc/android/autolinking") }
plugins { id("dev.improve.rexc.autolinking") }
```

In the Podfile for iOS 18 or macOS 15, load the hook before declaring targets. Run `pod install` after
changing dependencies. Apple builds use Swift 6.4 and the bundled macro executable on Apple Silicon.

```ruby
require File.join(File.dirname(`node --print "require.resolve('@improvelabs/rexc/package.json')"`.strip), 'apple/rexc_modules')
target 'App' do
  use_rexc_modules!
end
```

**Expo SDK 59** also needs Rexc's changes to the Expo host to share instances and expose the Rust registry.
Keep Expo autolinking enabled, call `use_expo_modules!` before `use_rexc_modules!`, apply the packaged
`expo-modules-core+59.0.3.patch` to `expo-modules-core@59.0.3` with your package manager and set
`expo.core.buildFromSource=true` in `gradle.properties`. Plain native apps skip this step.
[Manual integration](INTEGRATING.md) describes why the host changes are needed.

Remove custom Maven publication, macro staging, Cargo build phases, module lists and Rust library loads.
The generated link crate replaces the handwritten Rust registry. It is generated source: commit it
(`.rexc/link`, with its `Cargo.toml`, `src/` and `Cargo.lock`). The `.rexc/.gitignore` Rexc
writes keeps only build output out of git: `target/`, the compiled Node add-on, `.rexc/apple` and `.rexc/web`. An app can include its own Rust crates with this optional `package.json` section.

```json
{
  "rexc": {
    "autolinking": { "exclude": [], "localModules": "modules" },
    "link": { "library": "rexc_app", "crates": ["crates/app-core"], "dir": ".rexc/link", "autoStart": true }
  }
}
```

Rexc's command runs on Node. On a machine with only Bun, call `rexc-bun`, which is the same command, in place of
`rexc`, and set `"runtime": "bun"` in this section (`"rexc": { "runtime": "bun" }`): Gradle and CocoaPods then start
Rexc with Bun. The environment variable `REXC_NODE`, a path or a command, goes before both.

A `link.crates` entry is a crate directory, which every link crate links, or `{ "path": "crates/web-only", "platforms": ["web"] }`, which only the named link crates link: `android` and `apple` (the app's library), `web` (`rexc rust build --platform web`, written to `.rexc/web/link`) and `node` (the Node add-on). When a module returns an object whose type another path dependency defines, the link crate depends on that crate and names the object there.

### Own your native library

By default Rexc builds the generated link crate as the app's shipped `cdylib` (Android) or static archive
(Apple). Set `link.owner` to the path of your app's own native crate when you already have `JNI_OnLoad`, a
custom startup order, or other natives in that library:

```json
{
  "rexc": {
    "link": {
      "owner": "crates/native",
      "dir": ".rexc/link",
      "autoStart": true
    }
  }
}
```

Rexc still generates the link workspace at `link.dir`, but as an **rlib** named `rexc_autolink` that lists every
module and optional `link.crates` entry. Your crate depends on it by path, exports `rexc_link_start` (and on
Android `Java_dev_improve_rexc_link_RexcLink_nativeStart`) that call `rexc_autolink::start()`, and is the library
name RexcLink loads (`shippedLibrary` in `rexc autolinking resolve --json`). Gradle and CocoaPods build your
crate instead of the generated cdylib. `rexc autolinking verify` checks the owner path, crate types, link
dependency, and that `src/lib.rs` calls the entry API (it cannot prove you call it from the right thread).

Run `rexc autolinking link` (or `rexc generate --all` at the app root) after install to write the link crate
without compiling Rust, so `cargo check --workspace` can run before the first Android or Apple build.

When `link.owner` is itself a member of your app's Cargo workspace (inheriting `version.workspace`,
`edition.workspace`, or `workspace = true` dependencies), Rexc builds the owner in that workspace instead of a
short-lived workspace under `.rexc/native`. The workspace root must list `link.dir` as a `[workspace]` member,
and patch every Rexc crate the link crate needs with `[patch.crates-io]`. `rexc autolinking verify` reports missing pieces with the exact lines to add (`rexc explain REXC0502`).

Example workspace next to `package.json`:

```toml
[workspace]
resolver = "2"
members = ["crates/native", "crates/shared", ".rexc/link"]

[workspace.package]
version = "0.1.0"
edition = "2021"

[patch.crates-io]
rexc = { path = "node_modules/@improvelabs/rexc/crates/rexc" }
rexc-macros = { path = "node_modules/@improvelabs/rexc/crates/rexc-macros" }
rexc-buffer = { path = "node_modules/@improvelabs/rexc/crates/rexc-buffer" }
rexc-decl = { path = "node_modules/@improvelabs/rexc/crates/rexc-decl" }
rexc-codegen = { path = "node_modules/@improvelabs/rexc/crates/rexc-codegen" }
```

After `npm install`, run `rexc autolinking link`, commit `.rexc/link`, then `cargo check --workspace`.

Call `rexc_autolink::start()` from your own `JNI_OnLoad` when app setup must run before RexcLink's
`nativeStart`; the first call installs services, registers the modules and runs the start hooks, and RexcLink's
later call is a no-op that returns the same result. `rexc explain REXC0501` describes calling `start()` too late (Rexc does
not detect that automatically).

### Extra native libraries on Android

A module may ship additional `cdylib` crates alongside its main Rust crate (for example a layer loaded with
`dlopen` at runtime). List them under `rexc.android.libraries` in `expo-module.config.json`; the Gradle plugin builds
each for every app ABI and packages them into `jniLibs`. This is Android-only (`REXC0503`).

## Module authors and CLI

Run `rexc new my-module`, install its dependencies and run `rexc generate` there. Edit `crates/<crate>/src/rexc.rs`,
implement the generated Specs, and commit the outputs. The scaffold also generates them on `prepack`.
A package opts in with a `"rexc"` key in the `expo-module.config.json` next to its `package.json`. Expo
autolinking reads its own keys and ignores `"rexc"`; Rexc reads only `"rexc"` and checks it strictly. A package that
is only a Rexc module has a file with `"rexc"` alone, which Expo autolinking links on no platform. Omit unused parts.
A crate's start hooks are not configured here: they are `#[rexc::start]` functions in its Rust (see below).

```json
{
  "platforms": ["apple", "android"],
  "rexc": {
    "crate": "rust",
    "android": {
      "project": "android",
      "libraries": [{ "crate": "crates/extra-layer" }]
    },
    "apple": { "podspec": "ios/Greeter.podspec" }
  }
}
```

| Command | Purpose |
| --- | --- |
| `rexc generate [crate]`, `rexc check [crate]` | Generate bindings or check for drift. At an app root the default covers the whole app, as below. Use `--all` to force this even in a Cargo project. |
| `rexc explain REXC0203` | Print a generator diagnostic and its remedy. Codes `REXC05xx` cover autolinking. |
| `rexc autolinking resolve --json` | Inspect modules and paths. Gradle and CocoaPods pass `--platform android` or `--platform apple`. |
| `rexc autolinking verify` | Check config, duplicate installations, peer versions, native paths and generated files. |
| `rexc autolinking link` | Inspect the generated link crate without building it. |
| `rexc rust build --platform android` | Build the link crate. Add `--module <package>` for one test library. Apple builds accept `--platform apple --sdk iphonesimulator --archs arm64`. |
| `rexc cargo check` | Run Cargo with Rexc's crates and the app's module crates patched in (`[patch.crates-io]`). |

### Services and start hooks

The link crate also connects Rust crates that cannot depend on each other (REXC.md section 17). Each crate's
`generated/rexc.json` lists its `#[rexc::service]` traits, `#[rexc::provide]` impls and `#[rexc::start]` functions, and
the link crate reads them for every crate it reaches: the modules, `link.crates`, and every crate in their dependency
closure (normal dependencies; an optional one only when a default feature enables it; one in a
`[target.'cfg(…)'.dependencies]` table under that cfg, and only on the platforms it can hold on). Its `start()` installs one
provider per service, then registers the modules, then runs the start hooks, each crate's after those of the crates
it depends on. `install_services()` is the first step alone, for a program or a test without JavaScript or hooks:

```rust
pub fn install_services() -> bool { /* install(), once */ }

fn install() -> bool {
    let mut ok = true;
    // scene::Greeting <- frame::FrameGreeting
    ok &= ::rexc::services::install::<dyn scene::Greeting>(::std::boxed::Box::leak(
        ::std::boxed::Box::<frame::FrameGreeting>::default(),
    ));
    ok
}

fn run() -> bool {
    let mut ok = install_services();
    // ... rexc::js::register(...) as before
    let host = ::rexc::has_host();
    scene::start();
    if host { frame::subscribe(); } // #[rexc::start(host)]
    ok
}
```

A service with no provider (`REXC0504`), two providers on one platform (`REXC0505`) or a provider of a service no
linked crate declares (`REXC0506`) stops `rexc autolinking link`, `rexc generate --all` and every build, and
`rexc autolinking verify` reports them and a committed link crate that differs from the one Rexc writes. A test library
(`--module`) and the Node add-on warn instead. With `link.owner`, the owner crate cannot declare, provide or start
anything: the link crate cannot name it. An app with no service, provider or start hook gets the link crate it had
before.

### Generating for the whole app

`rexc generate --all` and `rexc check --all` cover the crate of each local module, each `link.crates` entry, and every
member of the Cargo workspace at or above the app root that depends on `rexc` (other than as a dev-dependency): a
type-only crate, a crate nested inside another, or one in a module directory with no `"rexc"` key in its `expo-module.config.json`. One
`cargo metadata --no-deps` finds the workspace crates. A crate reached more than one way is done once. A workspace
crate with no library, or with nothing declared in it, is passed over quietly and gets no `generated/` folder; a
crate the app names is always generated. `rexc autolinking verify` checks the same workspace crates.

### Flatcap packages

[Flatcap](https://github.com/leonsilicon/flatcap) (newer than 0.9.0) makes the Rust packages of a repository the
modules of one generated crate. Rexc treats each package as a crate, so what this page says of a crate goes for a
package:

- Its folder has no `Cargo.toml`. Wherever a crate is named, name that folder: `"crate"` in `expo-module.config.json`,
  `link.crates`, `rexc generate [crate]`. Its manifest is its `package.json`, whose `cargo` field has Cargo's tables,
  and `rexc-codegen --manifest-path` takes that file.
- Its settings are under `cargo.package.metadata.rexc` there, and the workspace's in `[workspace.metadata.rexc]`, as
  before.
- Its name is that of its module. That is the name it had as a crate, with `-` as `_` and one underscore for two in a
  row; files that say the old name are still its own.
- Its code names another package's types and services as `super::acme_clock::Time` or `crate::acme_clock::Time`, and a
  crate outside the packages' folder says `acme::acme_clock::Time`.

Rexc finds the packages in the shared crate's `[package.metadata.flatcap]`, so run `flatcap generate` before
`rexc generate`. With Flatcap's `crate.split`, each package is also in a crate of its own, which that table names:
`--all` and `verify` leave those out. The link crate depends once on the crate that Flatcap generates for apps, with a
feature for each package, and names a package as a module of it:

```toml
[dependencies.acme]
package = "acme-apps"
path = "../../packages/-apps"
features = ["acme_clock", "acme_clock+default", "acme_player"]
```

Cargo builds a library only for a crate of its own, so `link.owner` and an `android.libraries` crate cannot be packages.

## Design decisions from upstream code

- [Expo's resolver](https://github.com/expo/expo/tree/main/packages/expo-modules-autolinking/src/dependencies)
  and [React Native CLI config](https://github.com/react-native-community/cli/blob/main/packages/cli-config/src/loadConfig.ts)
  separate discovery from native consumers. Rexc walks Node lookup paths breadth first, resolves symlinks, follows
  dependencies, installed optional dependencies, required peers and root dev dependencies. Local modules win,
  then the shallowest copy. Zod checks config keys and smol-toml reads Cargo metadata.
- [Expo's Gradle plugins](https://github.com/expo/expo/tree/main/packages/expo-modules-autolinking/android)
  and [React Native settings](https://github.com/facebook/react-native/blob/main/packages/gradle-plugin/settings-plugin/src/main/kotlin/com/facebook/react/ReactSettingsExtension.kt)
  include projects from a CLI result. Rexc includes missing projects, resolves `dev.improve.rexc` from Maven Central
  (or a local `android/maven` override when present) and attaches `:rexc-link` to `:app` (override with
  `rexc.android.appProject`). The Kotlin compiler expands
  `discoveredExpoModules()` on the module classpath. A content provider starts the context and loads the Rust
  library. Standalone builds compile the C++ bridge from the package. Expo builds use the host's copy.
- [Tauri](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-plugin/src/build/mobile.rs) declares native
  halves in a Rust build script. Rexc puts those paths in npm metadata so native tools can discover them first.
  Like [Mozilla's Gradle tasks](https://github.com/mozilla/rust-android-gradle) and
  [cargo-ndk](https://github.com/bbqsrc/cargo-ndk/blob/main/src/cargo.rs), a variant task selects the NDK
  toolchain per ABI, sets 16 KB alignment and supplies generated JNI libraries to AGP. Set `rexc.android.abis`
  or `reactNativeArchitectures` (comma-separated, default `arm64-v8a`). For instrumentation tests use
  `rexc.android.testModules` with comma-separated package names.
- [Expo's pod manager](https://github.com/expo/expo/blob/main/packages/expo-modules-autolinking/scripts/ios/autolinking_manager.rb)
  skips existing pods. Rexc adds the missing pods, RexcCore and a generated RexcLink pod. The
  `rexc_module_dependencies(s)` helper supplies Swift macro and C module map flags. Xcode builds a static
  archive for each SDK and configuration, merging architectures with `lipo`. Objective-C `+load` starts it.
  With `autoStart: false`, call `RexcLinkBoot.start()` on Apple or `RexcLink.start(context)` on Android.
  Both build systems use Cargo's dependency tracking and preserve unchanged outputs. Debuggable Android
  variants and Debug Xcode configurations use Cargo dev. Others use release.
- [Mozilla's megazord](https://github.com/mozilla/application-services/blob/main/megazords/full/src/lib.rs)
  links components once. Rexc generates a workspace with path dependencies and registers Rust implementations
  from each `generated/rexc.json`. Rexc's crates are on crates.io as `rexc`, `rexc-macros`, `rexc-buffer`,
  `rexc-decl` and `rexc-codegen`, and code names them `rexc::`, `rexc_macros::` and so on.
  Module manifests use `rexc = { version = "*" }`, and the app's workspace root patches the name
  to its installed `@improvelabs/rexc/crates/rexc` with `[patch.crates-io]`, so an app always builds the crates of the npm version it installed. A module crate takes another linked module crate the same
  way, by package name with `version = "*"`, and the link crate patches that name to the module's
  directory. No `.cargo/config.toml` is needed.

## Distribution

One npm version pins the existing Bun and Node host, compiled CLI, declarations, templates, Android
Gradle plugin, Apple pods and macros, and Rust workspace. The crates.io crates carry the npm version;
Maven artifacts (`dev.improve.rexc` on Maven Central) are versioned independently. The Release workflow stages five matching optional `@improvelabs/rexc-<os>-<cpu>` packages
for macOS and glibc Linux on arm64/x64, and Windows x64. The CLI tries `REXC_CODEGEN`, a matching prebuilt
binary, then Cargo. A push to the `production` branch publishes the platform packages before the main package,
through npm trusted publishing, and then tags `v<version>` ([Releasing](RELEASING.md)). Use the manual dry run to
validate the matrix first. SwiftPM integration remains deferred.
