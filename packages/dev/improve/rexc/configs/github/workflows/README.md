# @-/dev.improve.rexc.configs.github.workflows

Rexc's GitHub Actions workflows as code, with [wac-fest](https://github.com/ImproveLabs/wac-fest). `release.wac.ts`
is the Release workflow (`.github/workflows/release.yml`); each of its jobs is a module of its own
(`check-android-version-job.ts`, `build-codegen-job.ts`, `build-apple-job.ts`, `stage-job.ts`, `publish-job.ts`, `publish-maven-central-job.ts`,
`publish-crates-job.ts`).

`vp install` writes the YAML (the root `postinstall` runs `wac-fest generate`), so edit the `.ts` sources, never
`.github/workflows/*.yml`, and commit the regenerated YAML with them. Release builds on a push to `production`, and
`gh workflow run release.yml --ref trunk` is a dry run, which builds and stages without publishing.
