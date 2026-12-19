import { ACTIONS, checkoutStep, setupJavaStep, setupNodeStep, sh, uploadArtifactStep } from "wac-fest";

/**
 * Android ART microbenchmarks using `androidx.benchmark` on a Linux x86_64 KVM emulator (API 34).
 * Runs 3 independent trials in parallel (one VM per trial, ~26 min wall time) and merges them in
 * the summary job. Recorded under `art-emulator` (x86_64 ART, not Quest 3 arm64).
 */
export const floorsArtEmulatorJob = {
  name: "Floors: Android ART Emulator (trial ${{ matrix.trial }}/3)",
  "runs-on": "ubuntu-24.04",
  "timeout-minutes": 45,
  strategy: {
    "fail-fast": false,
    matrix: { trial: [1, 2, 3] },
  },
  steps: [
    checkoutStep(),
    setupJavaStep("17"),
    setupNodeStep("26"),
    {
      name: "Set up Gradle",
      uses: "gradle/actions/setup-gradle@v4",
      with: { "gradle-version": "8.11.1" },
    },
    {
      name: "Set up Android SDK & NDK",
      uses: ACTIONS.setupAndroid,
      with: { packages: "platform-tools platforms;android-35 build-tools;35.0.0 ndk;27.1.12297006 cmake;3.22.1" },
    },
    {
      name: "Enable KVM permissions",
      run: sh`
        echo 'KERNEL=="kvm", GROUP="kvm", MODE="0666", OPTIONS+="static_node=kvm"' | sudo tee /etc/udev/rules.d/99-kvm4all.rules
        sudo udevadm control --reload-rules
        sudo udevadm trigger --name-match=kvm
      `,
    },
    {
      name: "Run androidx.benchmark suite on x86_64 ART emulator",
      uses: "reactivecircus/android-emulator-runner@v2",
      with: {
        "api-level": 34,
        arch: "x86_64",
        target: "default",
        "emulator-options": "-no-snapshot-save -no-window -gpu swiftshader_indirect -noaudio -no-boot-anim -camera-back none",
        "disable-animations": true,
        script: sh`
          node floors/android/benchmark/run.mjs --platform=art-emulator --trials=1 --out-dir=results/ci-trial-\${{ matrix.trial }} && cat floors/android/benchmark/results/ci-trial-\${{ matrix.trial }}/art-emulator.md >> "$GITHUB_STEP_SUMMARY"
        `,
      },
    },
    uploadArtifactStep(
      "floors-art-emulator-trial-${{ matrix.trial }}",
      "floors/android/benchmark/results/ci-trial-${{ matrix.trial }}",
    ),
  ],
};
