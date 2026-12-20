# Integrating Rexc

This page describes how an app consumes Rexc: where each part comes from, what to apply, and what a version bump
looks like, for an app that builds Rexc from a pinned checkout. Rexc is also published, as `@improvelabs/rexc` on npm
and the `rexc` crates on crates.io; [AUTOLINKING.md](AUTOLINKING.md) covers installing it that way.

The two example apps do every step on this page from scratch, and are the reference when this page and an app
disagree:

- `packages/dev/improve/rexc/android/rexc-expo-app/create-app.sh <dir>`: an Expo 59 app for Android, with a local module package and a Rust
  library.
- `rexc-apple/examples/expo-app/expo-app.mjs --app <dir>`: the same for iOS (simulator).

## 1. Rexc as a git submodule

Add Rexc as a submodule pinned to a commit:

```sh
git submodule add <rexc repository url> rexc
git -C rexc checkout <commit>
git add rexc .gitmodules
```

Everything below refers to that checkout as `rexc/`. The commit is the version: the Android artifacts, the Rust
crates, the Swift package and the expo-modules-core patches must all come from the same commit.

## 2. Android artifacts in a local Maven repository

Build Rexc's fork of expo-modules-v2 into a Maven repository inside the app, under its named version (see
[UPSTREAM.md](../UPSTREAM.md)):

```sh
(cd rexc && vp install)    # writes repos.gen/, upstream with Rexc's changes, which the Gradle build compiles
(cd rexc && ./gradlew -PkotlinVersion=2.3.21 -PrexcMavenRepo="$PWD/maven" -PskipHermesEnvBuild \
  :compiler-plugin:publishAllPublicationsToRexcLocalRepository \
  :gradle-plugin:publishAllPublicationsToRexcLocalRepository \
  :react:publishAllPublicationsToRexcLocalRepository)
```

This writes `rexc/maven/dev/improve/rexc/...`. Keep it out of the submodule's tracked files (it is build output), or
publish to a directory of the app's own; the patched files below must point at the same directory. A private Maven
server works the same way.

Then make the app's Gradle builds resolve it:

- **The app** (`android/build.gradle`): add the repository to both `buildscript.repositories` and
  `allprojects.repositories`, before the others:

  ```groovy
  maven { url "$rootDir/../rexc/maven" }
  ```

- **expo-modules-core**: apply the patch (section 4). It sets `expoModulesV2Version = "0.3.2-rexc.1"`, adds the
  repository to expo-modules-core's included Gradle plugin build, and depends on the `dev.improve.rexc` artifacts.
- **`android/gradle.properties`**: `expo.core.buildFromSource=true`. The prebuilt expo-modules-core libraries were
  built against Expo's own expo-modules-v2; building from source compiles `librexc-core` into the app from the
  fork's `cpp` zip, with the app's NDK (28.2.13676358 in Expo 59).
- **`MainApplication`**: start Rexc before React Native, so Rust can call modules from the start and every React host
  serves the same instances:

  ```kotlin
  override fun onCreate() {
    super.onCreate()
    RexcAndroidContext.start(this, ExpoModulesV2ModuleList().getModules())
    loadReactNative(this)
  }
  ```

The fork's consumer ProGuard rules keep Rexc's classes and `@RexcModule` members, so an R8 release build needs no
rules of its own for Rexc.

## 3. Rust crates and the Swift package

**Rust**: depend on the crates by path (`rexc`, `rexc-buffer`, ...; code names them `rexc`, `rexc_buffer`). A crate that
declares or calls modules depends on `rexc`; the macros expand its Rust API in place, and `rexc-codegen generate` writes
its committed `generated/` folder ([WRITING-A-MODULE.md](WRITING-A-MODULE.md), section 12). No build script is needed:

```toml
[dependencies]
rexc = { path = "../rexc/crates/rexc" }
rexc-buffer = { path = "../rexc/crates/rexc-buffer" }   # only if it declares buffer layouts
```

Build the library for each target the app ships: `aarch64-linux-android` (a `cdylib`, linked with the NDK's clang,
for example `aarch64-linux-android24-clang`), `aarch64-apple-ios` and `aarch64-apple-ios-sim` (a `staticlib`).

**Swift, with SwiftPM** (a macOS app, a command-line tool, a Node add-on): a path dependency on `rexc/rexc-apple`, and
the `RexcCore` product (plus `RexcNodeAPI` for an add-on):

```swift
dependencies: [.package(path: "rexc/rexc-apple")],
targets: [
  .target(name: "AppModules", dependencies: [.product(name: "RexcCore", package: "rexc-apple")]),
]
```

**Swift, in an Expo app** (CocoaPods): the iOS example ships `RexcCore` as a local pod built from
`rexc-apple/Sources/RexcCore` and `Sources/RexcCoreC`, with Rexc's macro plugin loaded through `OTHER_SWIFT_FLAGS`:

```ruby
'OTHER_SWIFT_FLAGS' => '$(inherited) -Xfrontend -internalize-at-link ' \
  '-load-plugin-executable "${PODS_TARGET_SRCROOT}/bin/RexcMacros#RexcMacros" ' \
  '-Xcc -fmodule-map-file="${PODS_TARGET_SRCROOT}/RexcCoreC/module.modulemap"'
```

The module pod depends on `ExpoModulesCore` and `RexcCore`, vendors the Rust static library
(`s.vendored_libraries`), and sets `platforms = { :ios => '18.0' }`. `-internalize-at-link` lets dead stripping drop
the vtables of modules Rust does not use; without it every module's thunks stay in the binary. Copy
`rexc-apple/examples/expo-app/module/ios/*.podspec` as the starting point. In `ios/Podfile.properties.json`, set
`"ios.deploymentTarget": "18.0"`.

## 4. The expo-modules-core patches

Both patches are against `expo-modules-core@59.0.3`, applied inside its package directory:

```sh
patch -p1 -d node_modules/expo-modules-core < rexc/packages/dev/improve/rexc/android/rexc-expo-app/expo-modules-core-59.patch   # Android
patch -p1 -d node_modules/expo-modules-core < rexc/rexc-apple/patches/expo-modules-core+59.0.3.patch   # iOS
```

Apply them on every install: with patch-package, put them in `patches/` under its naming; or run them from a
`postinstall` script. The Android patch also names the Maven repository by a path relative to the package
(`../../../rexc/maven`); change it there if the repository lives elsewhere. The iOS patch is needed only for Rexc modules
that subclass Expo's `Module`. See [UPSTREAM.md](../UPSTREAM.md) for what each patch changes.

## 5. Autolinking

Rexc adds nothing to the app's list of modules: Expo's autolinking finds Rexc modules as it finds Expo modules.

- **Android.** A module package applies `expo-module-gradle-plugin` with `expoModule { v2 true }`, as any Expo
  Modules 2.0 package, and compiles its crate's `generated/android/kotlin` with the module
  ([WRITING-A-MODULE.md](WRITING-A-MODULE.md), section 2). The compiler plugin
  generates the module list (`ExpoModulesV2ModuleList`, Expo's `discoveredExpoModules()`), which
  `RexcAndroidContext.start` takes. A package with a Rust crate runs cargo from Gradle per variant, before
  `merge<Variant>JniLibFolders`, and adds the `.so` to the variant's `jniLibs`; see
  `packages/dev/improve/rexc/android/rexc-expo-app/modules/rexc-spike/android/build.gradle`.
- **iOS.** Expo's autolinking runs the expo-modules-macros binary to scan Swift sources. Replace
  `node_modules/expo-modules-macros/apple/ExpoModulesMacros` with Rexc's build of it (`swift build -c release
  --product ExpoModulesMacrosTool` in `rexc/repos.gen/expo-modules-macros`), which reports each `@RexcModule` class to the generated
  `ExpoModulesProvider`. Each module's Swift Spec is generated from its Rust declaration
  (`rexc-codegen generate`) and checked in. The autolinking scan discovers the implementing class for Expo registration.
- **Bun and Node.** Build the Swift library with `REXC_NODE` and `RexcNodeAPI`. Package the Rust crate’s
  `generated/rexc.json` as `rexc.json` beside the library, pass its location to `loadRexcLibrary`, or generate a
  typed loader with `rexc-node-types` from that file.
- **Without Expo.** On Apple, Rexc creates each module on first use; Rust needs nothing registered. On Android, call
  `RexcHost.start(discoveredExpoModules())` from `Application.onCreate`.

The Rust library is loaded by the app, not by Rexc: `System.loadLibrary` on Android after Rexc has started, and static
linking on iOS. Rust finds the modules by itself in both cases.

## 6. A version bump

A new Rexc version is a new commit of the submodule. When its Android artifacts changed, it also has a new
`0.3.2-rexc.N`:

1. In Rexc: bump `expo-modules-v2` and `compiler-plugin` (in `packages/dev/improve/rexc/configs/patching/codemods/expo-modules-v2-android/build-edits.ts`, the edit to
   upstream's `gradle/libs.versions.toml`) to the next
   `-rexc.N`, and the version in `packages/dev/improve/rexc/android/rexc-expo-app/expo-modules-core-59.patch` to match. Commit.
2. In the app: move the submodule to that commit (`git -C rexc fetch && git -C rexc checkout <commit> && git add rexc`).
3. Republish the artifacts into the local Maven repository (section 2). The old version may stay; nothing resolves it
   once the patch names the new one.
4. Reinstall `node_modules` (or reapply the patches), rebuild the Rust libraries, and run `rexc-codegen check` on
   every declaration crate, which fails if a declaration changed without regenerating.

A new Expo SDK means new pins: see [UPSTREAM.md](../UPSTREAM.md).

## 7. Building from a clean clone

```sh
git clone --recurse-submodules <app repository url> app && cd app
npm install                                                    # or the app's package manager
# Rexc's patched upstream repositories (repos.gen/)
(cd rexc && vp install)
# Rexc's Android artifacts
(cd rexc && ./gradlew -PkotlinVersion=2.3.21 -PrexcMavenRepo="$PWD/maven" -PskipHermesEnvBuild \
  :compiler-plugin:publishAllPublicationsToRexcLocalRepository \
  :gradle-plugin:publishAllPublicationsToRexcLocalRepository \
  :react:publishAllPublicationsToRexcLocalRepository)
# expo-modules-core
patch -p1 -d node_modules/expo-modules-core < rexc/packages/dev/improve/rexc/android/rexc-expo-app/expo-modules-core-59.patch
patch -p1 -d node_modules/expo-modules-core < rexc/rexc-apple/patches/expo-modules-core+59.0.3.patch
# Rexc's Apple tools: the macros binary for autolinking, the macro plugin
(cd rexc/repos.gen/expo-modules-macros && swift build -c release --product ExpoModulesMacrosTool)
cp rexc/repos.gen/expo-modules-macros/.build/release/ExpoModulesMacrosTool node_modules/expo-modules-macros/apple/ExpoModulesMacros
(cd rexc/rexc-apple && swift build -c release --target RexcCore)
# native projects
npx expo prebuild
# Android: Gradle builds the Rust libraries through the module packages' cargo tasks
(cd android && ./gradlew :app:assembleRelease)
# iOS: build the Rust static library, then
(cd ios && pod install && xcodebuild -workspace App.xcworkspace -scheme App -configuration Release build)
```

Toolchains: JDK 17, Android SDK 36 with NDK 28.2.13676358, Rust stable with the targets above, Xcode with Swift
6.4, CocoaPods.
