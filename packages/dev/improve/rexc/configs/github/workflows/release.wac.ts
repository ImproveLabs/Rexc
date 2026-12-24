import { defineWorkflow } from "wac-fest";
import { buildAppleJob } from "#build-apple-job";
import { buildCodegenJob } from "#build-codegen-job";
import { checkAndroidVersionJob } from "#check-android-version-job";
import { publishCratesJob } from "#publish-crates-job";
import { publishJob } from "#publish-job";
import { publishMavenCentralJob } from "#publish-maven-central-job";
import { stageJob } from "#stage-job";

/**
 * Builds, stages and publishes `@improvelabs/rexc` and its platform packages. Bump `hosts/node/package.json` on
 * `trunk`, then `git push origin trunk:production`. `gh workflow run release.yml --ref trunk` is a dry run: everything
 * but the publish jobs.
 */
export const releaseWorkflow = defineWorkflow("release", {
  name: "Release",
  on: { push: { branches: ["production"] }, workflow_dispatch: {} },
  concurrency: { group: "release-${{ github.ref }}", "cancel-in-progress": false },
  jobs: {
    "check-android-version": checkAndroidVersionJob,
    "build-codegen": buildCodegenJob,
    "build-apple": buildAppleJob,
    stage: stageJob,
    publish: publishJob,
    "publish-maven-central": publishMavenCentralJob,
    "publish-crates": publishCratesJob,
  },
});
