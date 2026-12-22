#!/bin/bash
# Recreates the Rexc spike app: Expo SDK 59 (React Native 0.89, Hermes, new architecture), prebuilt
# Android project, consuming this checkout's expo-modules-v2 fork instead of the published 0.3.2.
#
#   packages/dev/improve/rexc/android/rexc-expo-app/create-app.sh <app-dir>
#
# No account, no EAS, telemetry off. Steps (each one is what a consumer does):
#   1. create-expo-app (blank-typescript@sdk-59), npm install
#   2. copy the Rexc Rust crates (rexc, rexc-buffer, rexc-macros, rexc-decl, rexc-codegen) to <app>/rexc/crates
#      (the Android fork `dev.improve.rexc:0.3.2-rexc.4` resolves from Maven Central)
#   3. add the local module package modules/rexc-spike (autolinked: nothing lists it)
#   4. expo prebuild --platform android
#   5. patch expo-modules-core (expo-modules-core-59.patch)
#   6. the app's Rexc lines: MainApplication starts Rexc; repository; arm64 only; core from source
# Then: cd <app>/android && ./gradlew :app:assembleDebug :app:assembleDebugAndroidTest
#   (release: -PrexcTestBuildType=release :app:assembleRelease :app:assembleReleaseAndroidTest)
set -euo pipefail
APP="${1:?usage: create-app.sh <app-dir>}"
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../../../../../.." && pwd)"
export CI=1 EXPO_NO_TELEMETRY=1 EXPO_NO_GIT_STATUS=1 DO_NOT_TRACK=1 EXPO_NO_DOCTOR=1
mkdir -p "$(dirname "$APP")"
APP="$(cd "$(dirname "$APP")" && pwd)/$(basename "$APP")"

# 1. The app.
if [ ! -d "$APP" ]; then
  (cd "$(dirname "$APP")" && npx --yes create-expo-app@latest "$(basename "$APP")" --template blank-typescript@sdk-59 --no-install)
fi
cd "$APP"
node -e '
  const fs = require("fs");
  const app = JSON.parse(fs.readFileSync("app.json"));
  app.expo.android = { ...app.expo.android, package: "dev.rexcspike.app" };
  fs.writeFileSync("app.json", JSON.stringify(app, null, 2) + "\n");'
npm install --no-audit --no-fund

# 2. The Rexc Rust crates, from this checkout (`dev.improve.rexc:0.3.2-rexc.4` resolves from Maven Central).
mkdir -p "$APP/rexc/crates"
for crate in rexc rexc-buffer rexc-macros rexc-decl rexc-codegen; do
  rsync -a --delete --exclude target "$REPO/crates/$crate/" "$APP/rexc/crates/$crate/"
done

# 3. The local module package and the JS harness.
mkdir -p modules
rsync -a --delete --exclude build --exclude target "$HERE/@assets/modules/rexc-spike/" modules/rexc-spike/
cp "$HERE/@assets/overlay/index.ts" "$HERE/@assets/overlay/rexcHarness.ts" .

# 4. The native project.
rm -rf android
npx expo prebuild --platform android --no-install

# 5. expo-modules-core.
patch -p1 -d node_modules/expo-modules-core < "$HERE/expo-modules-core-59.patch"

# 6. The app's own lines.
rsync -a "$HERE/@assets/overlay/android/" android/
perl -pi -e 's/^reactNativeArchitectures=.*/reactNativeArchitectures=arm64-v8a/; s/^org\.gradle\.jvmargs=.*/org.gradle.jvmargs=-Xmx4096m -XX:MaxMetaspaceSize=1024m/' android/gradle.properties
printf '\n# Rexc: the prebuilt expo-modules-core libraries were built against the stock expo-modules-v2.\nexpo.core.buildFromSource=true\n' >> android/gradle.properties
perl -0pi -e 's/^react \{\n/react {\n    \/\/ Rexc spike: the debug build embeds its JS bundle too, so headless hosts need no Metro.\n    debuggableVariants = []\n/m; s/^android \{\n/android {\n    if (findProperty("rexcTestBuildType")) { testBuildType findProperty("rexcTestBuildType") }\n/m; s/(        applicationId \x27dev\.rexcspike\.app\x27\n)/$1        testInstrumentationRunner "androidx.test.runner.AndroidJUnitRunner"\n        testProguardFiles "test-proguard-rules.pro"\n/; s/^dependencies \{\n/dependencies {\n    androidTestImplementation("androidx.test:runner:1.7.0")\n    androidTestImplementation("androidx.test:core:1.7.0")\n    androidTestImplementation("androidx.test.ext:junit:1.3.0")\n    androidTestImplementation("junit:junit:4.13.2")\n/m' android/app/build.gradle
perl -0pi -e 's/(  <\/application>)/    <activity android:name=".ProbeActivity" android:exported="false"\/>\n$1/' android/app/src/main/AndroidManifest.xml
printf '\n# Rexc spike: the instrumentation tests call RexcProbe by name, and the test runner uses\n# androidx.tracing and the Kotlin stdlib from the app (the test APK leaves them out). Nothing here\n# keeps Rexc or module classes.\n-keep class dev.rexcspike.app.RexcProbe { *; }\n-keep class androidx.tracing.** { *; }\n-keep class kotlin.** { *; }\n' >> android/app/proguard-rules.pro
echo "created $APP"
