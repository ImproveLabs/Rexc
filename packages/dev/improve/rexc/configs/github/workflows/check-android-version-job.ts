import { ACTIONS, checkoutStep } from "wac-fest";

/**
 * Stops a release whose Android sources changed while their version did not. Every publish job needs it: npm's C++ and
 * Maven Central's Kotlin have to come from the same sources.
 */
export const checkAndroidVersionJob = {
  name: "Check the Android version",
  "runs-on": "ubuntu-24.04",
  "timeout-minutes": 10,
  steps: [
    // The release tags, and the commits they name.
    checkoutStep({ with: { "fetch-depth": 0 } }),
    { name: "Set up Bun", uses: ACTIONS.setupBun },
    // Without the scripts, which need the upstream repositories.
    { name: "Install the workspace", run: "bun install --frozen-lockfile --ignore-scripts" },
    {
      name: "Check that changed Android sources have a new version",
      run: "bun packages/dev/improve/rexc/configs/release/android-version/_check-android-version.ts",
    },
  ],
};
