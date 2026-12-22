# Autolinking fixture

Clock implements a JavaScript module in Rust. Greeter has Kotlin and Swift implementations and a Rust
startup hook. The fixture app uses the same Gradle and CocoaPods entry points as an installed package.

For a local checkout, run the following from the repository root. Use Node 26 and Bun 1.4.5, JDK 17,
Android SDK 36, CMake 3.22.1, NDK 27.1.12297006 for the Maven artifacts and 28.2.13676358 for the app,
Swift 6.4 and CocoaPods. Rust needs the Android and iOS simulator targets below.

```sh
app=hosts/node/__tests__/autolinking/app
(cd hosts/node && bun install --frozen-lockfile && bun test __tests__/autolinking.test.ts)
mkdir -p "$app/node_modules"
ln -s "$PWD/hosts/node" "$app/node_modules/@improvelabs/rexc"
node hosts/node/bin/rexc.ts autolinking verify --project "$app"

rustup target add aarch64-linux-android x86_64-linux-android aarch64-apple-ios-sim
# `dev.improve.rexc:0.3.2-rexc.3` resolves from Maven Central; to test an unpublished local fork instead:
# ./gradlew -PskipHermesEnvBuild -PrexcMavenRepo="$PWD/hosts/node/android/maven" \
#   :gradle-plugin:publishAllPublicationsToRexcLocalRepository \
#   :compiler-plugin:publishAllPublicationsToRexcLocalRepository \
#   :react:publishAllPublicationsToRexcLocalRepository
./gradlew -p "$app/android" -Prexc.android.abis=arm64-v8a,x86_64 \
  -Prexc.android.testModules=rexc-fixture-greeter \
  :app:assembleDebug :app:buildRexcRustRelease :app:buildRexcRustDebugTest0

swift build --package-path rexc-apple -c release --target RexcCore
# RexcCore pulls in RexcMacros; CocoaPods only adds the macro plugin when the binary exists at pod install time.
(cd "$app/ios" && pod install && xcodebuild -workspace RexcFixtureApp.xcworkspace \
  -scheme RexcFixtureApp -configuration Debug -sdk iphonesimulator \
  -destination 'generic/platform=iOS Simulator' ARCHS=arm64 CODE_SIGNING_ALLOWED=NO build)
```

The APK should contain one Rust library per ABI, `librexc_fixture.so`, alongside the C++ runtime and
JSI bridge. The separate `librexc_fixture_greeter_test.so` belongs only to the instrumentation target.
The Xcode build compiles both pods and links `librexc_fixture.a` into the app.
