# @-/dev.improve.rexc.configs.release.crate-versions

Each crate on crates.io (`rexc-decl`, `rexc-buffer`, `rexc-macros`, `rexc-codegen`, `rexc`) has a version of its own, which
goes up only when that crate changed.

Cargo hashes a crate's version into its symbols and metadata. A new version of an unchanged crate therefore makes an app
compile it again, and every crate that uses it, although npm's package has the crates as sources. A changed crate needs a new
version as much: crates.io skips a version it has, and Cargo can take the old build of a crate whose files are older than
that build.

- `_raise-crate-versions [--minor]` raises the crates that changed since the release that published their version, in the
  manifests and in the lock files under `crates/`. It also raises a crate whose requirement no longer accepts what it
  depends on, as after `--minor`. Running it again changes nothing.
- `_check-crate-versions [--ref <commit>]` fails when a crate changed without a new version, has a new version without a
  change, or is new and asks for an older version of another crate than it was built with. The Release workflow runs it
  before every publish job.

What counts as a change is what an app compiles: `src/`, `build.rs`, and the manifest without its version and
dev-dependencies. The crates name each other in `[dev-dependencies]` by path alone, without a version: Cargo leaves such an
entry out when it publishes, and one crate's version doesn't change another's manifest.

Both compare with the release tags, so fetch them first (`git fetch --tags`).
