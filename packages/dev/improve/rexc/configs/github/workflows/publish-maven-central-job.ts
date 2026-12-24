import {
  ACTIONS,
  checkoutStep,
  requireCommitOnBranchStep,
  setupJavaStep,
  sh,
} from "wac-fest";
import { workspaceSteps } from "#workspace-steps";

/**
 * Publishes any missing `dev.improve.rexc` Android artifacts (`expo-modules-v2-gradle-plugin`,
 * `expo-modules-v2-react` with `-cpp.zip`, and `expo-modules-v2-compiler-plugin` for every Kotlin version in
 * `gradle/kotlin-versions.txt`) to Maven Central. Skips cleanly when all artifacts at the current versions in
 * `repos.gen/expo-modules-v2-android/gradle/libs.versions.toml` are already on Maven Central.
 */
export const publishMavenCentralJob = {
  name: "Publish to Maven Central",
  needs: "check-android-version",
  if: "github.event_name == 'push' && github.ref == 'refs/heads/production'",
  "runs-on": "ubuntu-24.04",
  "timeout-minutes": 45,
  environment: "maven-central",
  env: {
    GRADLE_OPTS: "-Dorg.gradle.jvmargs=-Xmx4g -Dorg.gradle.daemon=false -Dkotlin.incremental=false",
  },
  steps: [
    checkoutStep({ with: { submodules: true, "fetch-depth": 0 } }),
    ...workspaceSteps().slice(1),
    requireCommitOnBranchStep("trunk"),
    {
      name: "Check which artifacts are missing on Maven Central",
      id: "check",
      run: sh`
        set -euo pipefail
        TOML="repos.gen/expo-modules-v2-android/gradle/libs.versions.toml"
        KOTLIN_VERSIONS="repos.gen/expo-modules-v2-android/gradle/kotlin-versions.txt"
        BASE="https://repo1.maven.org/maven2/dev/improve/rexc"

        v2_ver="$(python3 -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["versions"]["expo-modules-v2"])' "$TOML")"
        cp_ver="$(python3 -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["versions"]["compiler-plugin"])' "$TOML")"
        if [ -z "$v2_ver" ] || [ -z "$cp_ver" ]; then
          echo "::error::Could not read expo-modules-v2 or compiler-plugin version from $TOML"
          exit 1
        fi

        exists_on_central() {
          local code
          code="$(curl -s -o /dev/null -w '%{http_code}' "$BASE/$1")"
          case "$code" in
            200) return 0 ;;
            404) return 1 ;;
            *)
              echo "::error::Unexpected HTTP $code checking $BASE/$1"
              exit 1
              ;;
          esac
        }

        needs_universal=false
        for p in \
          "expo-modules-v2-gradle-plugin/$v2_ver/expo-modules-v2-gradle-plugin-$v2_ver.jar" \
          "expo-modules-v2-react/$v2_ver/expo-modules-v2-react-$v2_ver.aar" \
          "expo-modules-v2-react/$v2_ver/expo-modules-v2-react-$v2_ver-cpp.zip"; do
          if ! exists_on_central "$p"; then
            echo "Missing: $p"
            needs_universal=true
          fi
        done

        missing_kotlin=()
        while IFS= read -r kv; do
          [ -z "$kv" ] && continue
          p="expo-modules-v2-compiler-plugin/$cp_ver-$kv/expo-modules-v2-compiler-plugin-$cp_ver-$kv.jar"
          if ! exists_on_central "$p"; then
            echo "Missing: $p"
            missing_kotlin+=("$kv")
          fi
        done < "$KOTLIN_VERSIONS"

        has_missing=false
        if [ "$needs_universal" = true ] || [ "\${#missing_kotlin[@]}" -gt 0 ]; then
          has_missing=true
        fi

        {
          echo "v2_ver=$v2_ver"
          echo "cp_ver=$cp_ver"
          echo "needs_universal=$needs_universal"
          echo "missing_kotlin=$(IFS=' '; echo "\${missing_kotlin[*]}")"
          echo "has_missing=$has_missing"
        } >> "$GITHUB_OUTPUT"

        if [ "$has_missing" = false ]; then
          echo "All dev.improve.rexc artifacts ($v2_ver / compiler-plugin $cp_ver) are already on Maven Central."
        fi
      `,
    },
    {
      ...setupJavaStep("17"),
      if: "steps.check.outputs.has_missing == 'true'",
    },
    {
      name: "Setup Android SDK & NDK",
      if: "steps.check.outputs.needs_universal == 'true'",
      uses: ACTIONS.setupAndroid,
      with: { packages: "platform-tools" },
    },
    {
      name: "Install NDK 27.1.12297006",
      if: "steps.check.outputs.needs_universal == 'true'",
      run: `sdkmanager "platforms;android-36" "ndk;27.1.12297006" "cmake;3.22.1"`,
    },
    {
      name: "Build, sign, and stage missing artifacts",
      if: "steps.check.outputs.has_missing == 'true'",
      env: {
        ORG_GRADLE_PROJECT_signingInMemoryKeyId: "${{ secrets.SIGNING_KEY_ID }}",
        ORG_GRADLE_PROJECT_signingInMemoryKeyPassword: "${{ secrets.SIGNING_PASSWORD }}",
        ORG_GRADLE_PROJECT_signingInMemoryKey: "${{ secrets.GPG_KEY_CONTENTS }}",
        NEEDS_UNIVERSAL: "${{ steps.check.outputs.needs_universal }}",
        MISSING_KOTLIN: "${{ steps.check.outputs.missing_kotlin }}",
      },
      run: sh`
        set -euo pipefail
        BUNDLE="repos.gen/expo-modules-v2-android/build/central-bundle"
        rm -rf "$BUNDLE"

        if [ "$NEEDS_UNIVERSAL" = true ]; then
          echo "=== Staging :gradle-plugin and :react ==="
          ./gradlew -PskipHermesEnvBuild \
            :gradle-plugin:publishAllPublicationsToCentralBundleRepository \
            :react:publishAllPublicationsToCentralBundleRepository
        fi

        for kv in $MISSING_KOTLIN; do
          echo "=== Staging :compiler-plugin for Kotlin $kv ==="
          ./gradlew -PkotlinVersion="$kv" -PskipHermesEnvBuild -PskipDesktopNative -PskipReact \
            :compiler-plugin:publishAllPublicationsToCentralBundleRepository
        done

        bad="$(find "$BUNDLE" -type f ! -path "$BUNDLE/dev/improve/rexc/*")"
        if [ -n "$bad" ]; then
          echo "::error::Unexpected files outside dev/improve/rexc in bundle:"
          echo "$bad"
          exit 1
        fi
      `,
    },
    {
      name: "Upload deployment to Maven Central",
      if: "steps.check.outputs.has_missing == 'true'",
      env: {
        MAVEN_CENTRAL_USERNAME: "${{ secrets.MAVEN_CENTRAL_USERNAME }}",
        MAVEN_CENTRAL_PASSWORD: "${{ secrets.MAVEN_CENTRAL_PASSWORD }}",
        V2_VER: "${{ steps.check.outputs.v2_ver }}",
      },
      run: sh`
        repos.gen/expo-modules-v2-android/scripts/publish-to-maven-central.sh \
          repos.gen/expo-modules-v2-android/build/central-bundle \
          "dev.improve.rexc-$V2_VER"
      `,
    },
  ],
};
