# @-/dev.improve.rexc.configs.release.android-version

`_check-android-version [--ref <commit>]` checks that a commit can be released without pairing new Android sources
with an older Android library.

An app compiles the C++ in the npm package `@improvelabs/rexc`, and takes the Kotlin it calls from Maven Central
(`dev.improve.rexc`, `0.3.2-rexc.N`). The Release workflow skips an Android version that is already on Maven Central, so
sources that changed under the same version would give apps new C++ beside old Kotlin. 0.19.0 did that, and crashed.

The check fails when:

- the version is on Maven Central, and the Android sources differ from those of the first release that had it
- the version is on Maven Central, but no release tag has it (a release that failed partway), so there is nothing to
  compare with
- the files that make an app resolve the library (`RexcAutolinkingSettingsPlugin.groovy`, `expo-modules-core-59.patch`)
  name another version

The fix is to raise the version to the next `-rexc.N`, as [UPSTREAM.md](../../../../../../../UPSTREAM.md) says under
"Publishing". `check-android-version.ts` lists the sources it compares. They include the codemods' `*.ts`, so an edit
that only touches upstream's tests asks for a new version too.

The Release workflow runs it before every publish job. To run it by hand:

```sh
git fetch --tags
bun packages/dev/improve/rexc/configs/release/android-version/_check-android-version.ts
```
