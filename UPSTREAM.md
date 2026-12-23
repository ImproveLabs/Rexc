# Upstream

## Pins

| Component | Version | In this repository |
| --- | --- | --- |
| [expo/expo-modules-macros](https://github.com/expo/expo-modules-macros) | v0.49.0 (a9b296deb6) | submodule `repos/expo-modules-macros`, patched into `repos.gen/expo-modules-macros` (below) |
| [expo/expo-modules-v2-android](https://github.com/expo/expo-modules-v2-android) | v0.3.2 (b6f8b78) | submodule `repos/expo-modules-v2-android`, patched into `repos.gen/expo-modules-v2-android` (below), the root project of the Gradle build |
| [expo/kolibri](https://github.com/expo/kolibri) | 0.3.2 | not imported: the Gradle build consumes the published runtime and its `cpp` zip |
| Expo SDK | 59 | expo-modules-core 59.0.3 depends on exactly expo-modules-macros 0.49.0 and uses expo-modules-v2-android 0.3.2 |
| expo-modules-core | 59.0.3 | patched in the consuming app (below) |
| React Native | 0.89.0 | the Expo 59 example apps |
| Kotlin | 2.3.21 | `-PkotlinVersion=2.3.21`; the catalog default stays upstream's 2.2.10 |
| Android NDK | 28.2.13676358 | what expo-modules-core 59 compiles `librexc-core` with in an app; the fork's own `:react` and `:rexc-device` builds pin 27.1.12297006 |
| Android Gradle Plugin, JDK | 9.2.1, 17 | as upstream |
| Swift | 6.4, Swift 6 language mode | swift-syntax 604 |

Minimum platforms: **iOS 18 and macOS 15** (`rexc-apple/Package.swift`; RexcCore and the fixtures use the
Synchronization module), and Android minSdk 24 (the `expo-modules-v2-react` AAR).

A Rexc module is also an Expo module, so each half must match the Expo SDK the consuming app runs. Move a pin only
together with that Expo SDK.

## Submodules and codemods

Each upstream is a Git submodule in `repos/<name>`, pinned at the commit in the table, and left unedited. Rexc's changes
to it are [jssg](https://docs.codemod.com/jssg) codemods in
[`packages/dev/improve/rexc/configs/patching/codemods`](packages/dev/improve/rexc/configs/patching/codemods), one
package per set of changes, each naming its repository and the files it edits. `vpx _patch-repos`
([generator](packages/dev/improve/rexc/configs/patching/generator/README.md)) copies the pinned commit of each
submodule to `repos.gen/<name>` (not committed) and runs the codemods there; the builds use that copy. After a clone:

```sh
git submodule update --init
vp install          # runs `vpx _patch-repos`
```

A codemod selects the declaration it edits by its syntax kind and replaces exact text inside it, so `_patch-repos`
fails, naming the file and the text, when upstream moves the file or changes that text. Each codemod package's
`__tests__/expected.patch` is the full diff it makes to the pinned commit, and its test checks it.

Keep Rexc's own code in Rexc's own directories, and edit an upstream file only where Rexc has no other way in: every edit
is a codemod to maintain. Mark each edit with a `Rexc` comment. Do not rename Expo's packages or identifiers.

Rexc's own Android files are in [`packages/dev/improve/rexc/android`](packages/dev/improve/rexc/android/README.md). The
Gradle build is Rexc's (`settings.gradle.kts` at the root of this repository): it makes
`repos.gen/expo-modules-v2-android` its root project, so upstream's settings and build scripts run as they are, and
adds Rexc's projects. The codemod adds Rexc's source directories to the upstream modules that need them, so the
upstream trees only get edits, never new files.

Until the codemods, Rexc carried copies of the upstreams with its changes in place: `apple/` (expo-modules-macros) and
`android/` (expo-modules-v2-android, imported by a subtree merge with its history). Both are in this repository's
history.

## Taking upstream changes

expo-modules-macros, to a newer release tag:

```sh
git -C repos/expo-modules-macros fetch --tags
git -C repos/expo-modules-macros checkout <tag>
vpx _patch-repos expo-modules-macros        # fails if a codemod's anchors drifted: update the codemod
REXC_UPDATE_EXPECTED=1 bun test packages/dev/improve/rexc/configs/patching/codemods/expo-modules-macros
(cd rexc-apple && swift build && swift test)
git add repos/expo-modules-macros packages/dev/improve/rexc/configs/patching/codemods/expo-modules-macros
```

Review the change to `expected.patch`, and update this table.

expo-modules-v2-android, the same way:

```sh
git -C repos/expo-modules-v2-android fetch --tags
git -C repos/expo-modules-v2-android checkout <tag>
vpx _patch-repos expo-modules-v2-android    # fails if a codemod's anchors drifted: update the codemod
REXC_UPDATE_EXPECTED=1 bun test packages/dev/improve/rexc/configs/patching/codemods/expo-modules-v2-android
./gradlew :rexc-test:test :compiler-plugin:test :api:test :test-app:test -PskipHermesEnvBuild
git add repos/expo-modules-v2-android packages/dev/improve/rexc/configs/patching/codemods/expo-modules-v2-android
```

Then check that the replacement `env.cpp` (below) still matches the `env.h` of the Kolibri version the tag's
`gradle/libs.versions.toml` uses, set Rexc's version (`<upstream>-rexc.1`, in the codemod's `build-edits.ts`), and
rebase the expo-modules-core patches on the matching Expo SDK.

## Rexc's changes inside the upstream trees

### expo-modules-macros

5 files, in the codemod package
[`expo-modules-macros`](packages/dev/improve/rexc/configs/patching/codemods/expo-modules-macros/README.md):

| File | Change |
| --- | --- |
| `Package.swift` | Exports the `ExpoModulesMacrosCore` library product, which `rexc-apple` builds on. |
| `MacroHelpers.swift`, `JSMacro.swift` | `isModuleClass`: `@JS` accepts a `@RexcModule` class as a module. |
| `Detection.swift`, `ScanPackages.swift` | `scan-packages` reports a `@RexcModule` class as `Class._RexcExpoModule`, so autolinking lists it. |

### expo-modules-v2-android

83 files (+1683/−175 lines), in the codemod package
[`expo-modules-v2-android`](packages/dev/improve/rexc/configs/patching/codemods/expo-modules-v2-android/README.md). Everything else Rexc adds is in
[`packages/dev/improve/rexc/android`](packages/dev/improve/rexc/android/README.md). No JSI file is touched.

| Area | Change |
| --- | --- |
| `api` | `build.gradle.kts`, `CMakeLists.txt`: Rexc's Kotlin and C++ (`librexc-core`, rexc-jsi, the Kolibri patch) from Rexc's directories. `ExpoContext.sharesModules` and `ModuleRegistry` (a module owned by Rexc's context stays bound there, and a module once looked up by its class is found without a scan); `Module.rexc$ExpoModulesV2()` (the stamped member table); `AsyncContext`, `PromiseHandle` (Rust awaits `suspend` and `Promise` results); `FunctionConverter` (a `ForeignFunction` supplies the lambda); `Event` (Rust subscribers count as observers); `ExpectedType.cpp` (a function slot is an `Object`); `SharedRefConverter` (a platform object crosses the binary buffer as a JNI global-reference handle, lent or given, instead of failing); `RecordConverter`, `BinaryValueCodec`, `BufferRecordReader` and `BufferRecordWriter` (each thread keeps one record reader and one writer, instead of a new one for every record). |
| `compiler-plugin` | `build.gradle.kts`: Rexc's sources, test fixtures and test data; the two compat `GenerateTests.kt` generate Rexc's test suites (`RexcJvmBoxTestGenerated`, `RexcJvmDiagnosticTestGenerated`, `JvmTypegenTestGenerated`). Source files: `@RexcModule` and a `@RexcSpec`'s members treated as `@ExpoModule` and `@JS`, Rexc's checks, the member table Rust binds against. Also the `moduleFunctions` box test and a diagnostics test. |
| `gradle-plugin` | No Rexc option: the `rexcManifest` option went with the class-first path (REXC.md section 13, S5). The typegen extension and its task's source directory, carried from upstream's typegen work. |
| `react` | `ExpoModulesV2React` loads the JSI bridge itself (Kolibri lives in `librexc-core`); `ReactRuntime.attach` takes any `ExpoContext`; `ReactExpoContext` implements `AndroidExpoContext`; `ReactContextExtensions`; `build.gradle.kts`: Rexc's Kotlin and C++, `librexc-core` in the AAR and the `cpp` zip, and Rexc's consumer rules (`packages/dev/improve/rexc/android/react/consumer-rules.pro`: keeps `dev.improve.rexc.**`, `@RexcModule` members and `SharedRef.getRef` for R8); `CMakeLists.txt` (`librexc-core`). |
| Root | `build.gradle.kts` (group `dev.improve.rexc`, POM metadata for `ImproveLabs/Rexc`, Central publishing skipping the `io.github.expo` plugin marker, and optional `-PrexcMavenRepo`), `gradle/libs.versions.toml` (`0.3.2-rexc.5`, the test libraries). Rexc's projects are in Rexc's own `settings.gradle.kts`, and typegen's documentation in Rexc's [Android README](packages/dev/improve/rexc/android/README.md). |
| `test-support` | `build.gradle.kts`, `CMakeLists.txt`: links rexc-jsi. |

**Kolibri's `env.cpp` is replaced.** Kolibri cached each thread's `JNIEnv` forever, which crashes after JNA or jni-rs
detaches a thread Kolibri saw attached (see DESIGN.md). Rexc's version is
`packages/dev/improve/rexc/android/api/cpp/kolibri-patches/kolibri/env.cpp`, built in two ways:

- **Desktop JVM build** (`api/build.gradle.kts`): `unpackKolibriCpp` unpacks Kolibri's `cpp` zip without
  `kolibri/env.cpp` and adds the `kolibri-patches` directory in its place.
- **Android build** (`react/src/main/cpp/CMakeLists.txt`): Kolibri for Android is a prebuilt static archive.
  CMake copies it to `libkolibri-rexc.a`, deletes the `env.cpp.o` member (`ar d`), links the copy whole-archive into
  `librexc-core`, and compiles the replacement `env.cpp` into `librexc-core` with default visibility, as the rest of
  Kolibri is exported.

**Packages and coordinates.** Rexc's own Kotlin code is in `dev.improve.rexc` (and `dev.improve.rexc.extra` for the
sample library); its JNI descriptors and the compiler plugin's identifiers follow. Upstream's
`io.github.expo.modules.v2` packages keep their names. The fork publishes under the Maven group `dev.improve.rexc`
with upstream's artifact ids (`expo-modules-v2-gradle-plugin`, `expo-modules-v2-compiler-plugin`,
`expo-modules-v2-react`) and the version `<upstream>-rexc.N`.

## Publishing `0.3.2-rexc.N` to Maven Central (and local Maven)

The version is set in `gradle/libs.versions.toml` by the codemod (`packages/dev/improve/rexc/configs/patching/codemods/expo-modules-v2-android/build-edits.ts`):
`expo-modules-v2` and `compiler-plugin`, both `0.3.2-rexc.5` today. Bump both to the next `-rexc.N` for any release whose artifacts change, and `DEFAULT_MAVEN_VERSION`,
`expo-modules-core-59.patch` and the docs with them. An app compiles `librexc-core` from the npm package but takes the
Kotlin from Maven Central, and the Release workflow skips a version that is already there: 0.19.0 changed both sides
without a bump, so its C++ registers natives the published Kotlin does not declare. The workflow now stops before publishing
anything when that happens (`packages/dev/improve/rexc/configs/release/android-version`).

`0.3.2-rexc.5` is published on Maven Central under `dev.improve.rexc`:

- `dev.improve.rexc:expo-modules-v2-gradle-plugin:0.3.2-rexc.5` (the `io.github.expo.modules.v2` plugin marker is
  skipped during Central publishing because Rexc does not own `io.github.expo`; consumers put this artifact on the
  buildscript classpath directly);
- `dev.improve.rexc:expo-modules-v2-compiler-plugin:0.3.2-rexc.5-<kotlin>` for all Kotlin versions in
  `repos.gen/expo-modules-v2-android/gradle/kotlin-versions.txt` (`2.2.10`–`2.4.21`);
- `dev.improve.rexc:expo-modules-v2-react:0.3.2-rexc.5`, the AAR with the `api` classes (without `librexc-core.so`),
  plus its `cpp` zip (classifier `cpp`), which holds `rexc/` and the Kolibri patch for expo-modules-core's CMake build.

For local testing of an unpublished fork, `-PrexcMavenRepo=<dir>` adds a file repository named `rexcLocal` to every
published project (upstream's `build.gradle.kts`, edited), so the publish tasks are
`publishAllPublicationsToRexcLocalRepository`. From the root of this repository:

```sh
./gradlew -PkotlinVersion=2.3.21 -PrexcMavenRepo=<dir> -PskipHermesEnvBuild \
  :compiler-plugin:publishAllPublicationsToRexcLocalRepository \
  :gradle-plugin:publishAllPublicationsToRexcLocalRepository \
  :react:publishAllPublicationsToRexcLocalRepository
```

A distinct version, not Gradle dependency substitution, is deliberate: the fork replaces four
different consumers (the buildscript classpath of expo-modules-core's included Gradle plugin build, the per-Kotlin
compiler-plugin classpath, each module's classpath, and the `cpp` zip CMake unpacks). A missed substitution would
silently mix Expo's `0.3.2` with the fork; a distinct version resolves the same way everywhere and cannot collide with
upstream's Maven Central artifact.

## The expo-modules-core 59 patches

Both are `diff -ru a/ b/` against the root of the npm package `expo-modules-core@59.0.3`, applied with
`patch -p1` inside `node_modules/expo-modules-core` (or kept as a patch-package patch). They touch different files.

**Android**, `packages/dev/improve/rexc/android/rexc-expo-app/expo-modules-core-59.patch`, 3 files:

| File | Change |
| --- | --- |
| `android/build.gradle` | `expoModulesV2Version = "0.3.2-rexc.5"`; depends on `dev.improve.rexc:expo-modules-v2-react` and its `cpp` zip. |
| `android/src/main/java/expo/modules/v2/ExpoModulesV2Host.kt` | A React host serves Rexc's instance of a `@RexcModule` class (`RexcAndroidContext.sharedInstance`) instead of creating one. |
| `expo-module-gradle-plugin/build.gradle.kts` | Depends on `dev.improve.rexc:expo-modules-v2-gradle-plugin:0.3.2-rexc.5` (resolved from Maven Central). |

**Apple**, `rexc-apple/patches/expo-modules-core+59.0.3.patch`, 8 files, each hunk marked `Rexc`:

| File | Change |
| --- | --- |
| `ios/ExpoModulesCore/Core/Modules/Module.swift` | `BaseModule.init(_detached:)`, which needs no app context, and `_attach(appContext:)`, for `@RexcModule` classes that subclass Expo's `Module`. |
| `ios/ExpoModulesCore/Core/ModuleRegistry.swift` | `_SharedInstanceModule`: `register(moduleType:)` registers the type's one instance. |
| `ios/ExpoModulesCore/Core/Events/EventDispatcher.swift` | `_forward`, `_listening` and `_runListeningHooks`: events reach Rust, and the hooks follow Rexc's count. |
| `ios/ExpoModulesCore/Core/ModuleHolder.swift` | The listening hooks ask that gate. |
| `ios/ExpoModulesCore/Core/AppContext.swift`, `ios/ExpoModulesCore/JS/ExpoRuntimeInstaller.swift` | Modules implemented in Rust: `expo.modules` looks a name up in Rexc (`_RexcRustModulesProviding`, which `RexcCore/RexcExpo.swift` implements) after Swift's modules, and lists both. |
| `ios/ExpoModulesCoreObjC/JS/EXJSUtils.mm`, `ios/ExpoModulesCoreObjC/include/ExpoModulesCore/EXJSUtils.h` | `EXJSUtilsReportJSError`, so a Rust module's JavaScript error reaches React Native's handler. |

To regenerate a patch (for a fix, or for a new Expo SDK):

```sh
npm pack expo-modules-core@59.0.3
mkdir -p a b
tar -xzf expo-modules-core-59.0.3.tgz -C a --strip-components=1
cp -R a/. b/
# apply the current patches to b/, or re-make each `Rexc` hunk by hand on a new version, then:
for patch in packages/dev/improve/rexc/android/rexc-expo-app/expo-modules-core-59.patch rexc-apple/patches/expo-modules-core+59.0.3.patch; do
  for f in $(awk '/^\+\+\+ /{sub("^b/", "", $2); print $2}' "$REXC/$patch"); do
    diff -u --label "a/$f" --label "b/$f" "a/$f" "b/$f"
  done > "$(basename "$patch")"
done
```

(`$REXC` is the Rexc checkout.) On a new version, rename the Apple patch to the version, as patch-package names it.

Diff only the files each patch touches: a diff of the whole package also picks up anything else that differs.
After regenerating, rebuild the example apps (`packages/dev/improve/rexc/android/rexc-expo-app/create-app.sh`,
`rexc-apple/examples/expo-app/expo-app.mjs`), which apply the patches.
