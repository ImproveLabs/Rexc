# Releasing

Rexc publishes to **npm**, **Maven Central**, and **crates.io** when the `production` branch is updated:

- **npm**: `@improvelabs/rexc` and its five platform packages (`@improvelabs/rexc-<os>-<cpu>`), versioned from `hosts/node/package.json`.
- **Maven Central**: `dev.improve.rexc` (`expo-modules-v2-gradle-plugin`, `expo-modules-v2-react` + `-cpp.zip`, and `expo-modules-v2-compiler-plugin` for every Kotlin version in `gradle/kotlin-versions.txt`), versioned from `repos.gen/expo-modules-v2-android/gradle/libs.versions.toml`.
- **crates.io**: `rexc-decl`, `rexc-buffer`, `rexc-macros`, `rexc-codegen`, and `rexc` (published in dependency order), each versioned from `crates/<name>/Cargo.toml`.

Versions already present on each registry are skipped, so bumping one registry does not re-publish the others.

## Ship a release

1. On `trunk`, bump the version(s) you are releasing (`hosts/node/package.json`, the crates that changed [with `_raise-crate-versions`](#choosing-the-crates-versions), and/or `packages/dev/improve/rexc/configs/patching/codemods/expo-modules-v2-android/build-edits.ts` + `expo-modules-core-59.patch` + `DEFAULT_MAVEN_VERSION` in `RexcAutolinkingSettingsPlugin.groovy`) and merge as usual.
2. Push that commit to the release branch:

   ```sh
   git push origin trunk:production
   ```

The [Release workflow](../.github/workflows/release.yml) runs on `production`, skips anything already published,
publishes any new versions, and tags `v<npm-version>` once npm is live.

The workflow is generated: edit its TypeScript source,
[`release.wac.ts`](../packages/dev/improve/rexc/configs/github/workflows/release.wac.ts) and its job modules, and
`vp install` (or `vpx wac-fest generate`) writes `.github/workflows/release.yml`. Commit both. The steps it shares
with other ImproveLabs repositories come from [wac-fest](https://github.com/ImproveLabs/wac-fest).

To exercise the npm build and verification without publishing, run **Release** from the Actions tab with
**workflow_dispatch** (always a dry run).

### Choosing the crates' versions

Never raise the crates by hand or together. Run

```sh
git fetch --tags
bun packages/dev/improve/rexc/configs/release/crate-versions/_raise-crate-versions.ts   # --minor for a breaking change
```

It raises the crates that changed since they were published, and leaves the others alone, so their versions differ. A new
version makes every app compile that crate and all that use it again, even when its sources are the same. A release that only
changes the npm package raises none. The Release workflow
[checks this](../packages/dev/improve/rexc/configs/release/crate-versions/README.md) before it publishes anything.

Use `--minor` also whenever `rexc-macros` starts to write code that needs something new in `rexc`.
`rexc` asks for its macros by a range (`"0.16.0"` accepts any `0.16.x`), so after a patch release Cargo can pair the new
macros with the old `rexc`, which doesn't compile.

## One-time setup

### npm (environment: `npm`, restricted to `production`)
- Register trusted publishing (OIDC, no `NPM_TOKEN`) for each package on npmjs.com:

  ```sh
  npm trust github @improvelabs/rexc --repo ImproveLabs/Rexc --file release.yml --env npm --allow-publish
  npm trust github @improvelabs/rexc-darwin-arm64 --repo ImproveLabs/Rexc --file release.yml --env npm --allow-publish
  npm trust github @improvelabs/rexc-darwin-x64 --repo ImproveLabs/Rexc --file release.yml --env npm --allow-publish
  npm trust github @improvelabs/rexc-linux-arm64 --repo ImproveLabs/Rexc --file release.yml --env npm --allow-publish
  npm trust github @improvelabs/rexc-linux-x64 --repo ImproveLabs/Rexc --file release.yml --env npm --allow-publish
  npm trust github @improvelabs/rexc-win32-x64 --repo ImproveLabs/Rexc --file release.yml --env npm --allow-publish
  ```

### Maven Central (environment: `maven-central`, restricted to `production`)
- Environment secrets on `ImproveLabs/Rexc`:
  - `SIGNING_KEY_ID`, `SIGNING_PASSWORD`, `GPG_KEY_CONTENTS` (the GPG signing key published to `keyserver.ubuntu.com`)
  - `MAVEN_CENTRAL_USERNAME`, `MAVEN_CENTRAL_PASSWORD` (Sonatype Central Portal user token from Account → View Account → Generate User Token)

### crates.io (environment: `crates-io`, restricted to `production`)
- Register trusted publishing (OIDC via `rust-lang/crates-io-auth-action@v1`, no `CARGO_REGISTRY_TOKEN`) on crates.io
  for each crate (`rexc-decl`, `rexc-buffer`, `rexc-macros`, `rexc-codegen`, `rexc`):
  - Owner: `ImproveLabs`
  - Repository: `Rexc`
  - Workflow filename: `release.yml`
  - Environment: `crates-io`