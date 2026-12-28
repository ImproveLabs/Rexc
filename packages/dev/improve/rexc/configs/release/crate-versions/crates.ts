/** Reads the published crates' manifests, at a commit or in the working tree, and compares them with a release. */
import { readFileSync } from "node:fs";
import path from "node:path";
import { firstReleaseWith, git } from "@-/dev.improve.rexc.configs.release.releases";

/** The crates on crates.io, each after those it depends on. */
export const CRATES = ["rexc-decl", "rexc-buffer", "rexc-macros", "rexc-codegen", "rexc"] as const;

export type CrateName = (typeof CRATES)[number];

type Dependencies = Record<string, unknown>;

interface Manifest {
  package: { version?: string };
  dependencies?: Dependencies;
  "dev-dependencies"?: Dependencies;
  target?: Record<string, { "dev-dependencies"?: Dependencies }>;
}

export interface Crate {
  version: string;
  /** The versions it asks for of the other published crates, dev-dependencies left out. */
  requirements: Map<CrateName, string>;
  /** What its users compile, besides its sources and `requirements`: the manifest without version and dev-dependencies. */
  rest: string;
}

export const manifestPath = (crate: CrateName): string => `crates/${crate}/Cargo.toml`;

/** A crate at a commit, or in the working tree without one. */
export function readCrate(root: string, crate: CrateName, ref?: string): Crate {
  const file = manifestPath(crate);
  const text =
    ref === undefined
      ? readFileSync(path.join(root, file), "utf8")
      : git(root, ["show", `${ref}:${file}`]);
  const manifest = Bun.TOML.parse(text) as Manifest;
  const { version } = manifest.package;
  if (version === undefined) throw new Error(`${file} sets no version`);

  delete manifest.package.version;
  delete manifest["dev-dependencies"];
  for (const target of Object.values(manifest.target ?? {})) delete target["dev-dependencies"];
  const requirements = new Map<CrateName, string>();
  for (const other of CRATES) {
    const dependency = manifest.dependencies?.[other] as { version?: string } | undefined;
    if (dependency === undefined) continue;
    if (dependency.version === undefined) {
      throw new Error(`${file} asks for no version of ${other}, so it can't be published`);
    }
    requirements.set(other, dependency.version);
    delete dependency.version;
  }
  return { version, requirements, rest: JSON.stringify(manifest) };
}

/** The first of `releases` (the newest first) that had a crate's version, and so published it. */
export function releaseThatPublished(
  root: string,
  releases: readonly string[],
  crate: CrateName,
  version: string,
): string | undefined {
  const file = manifestPath(crate);
  return firstReleaseWith(releases, version, (release) =>
    // The oldest releases are from before some of the crates.
    git(root, ["ls-tree", "--name-only", release, "--", file]).trim() === ""
      ? undefined
      : readVersion(git(root, ["show", `${release}:${file}`])),
  );
}

const readVersion = (manifest: string): string | undefined =>
  (Bun.TOML.parse(manifest) as Manifest).package.version;

/** The crate's files that its users compile and that differ between a release and `ref`, or the working tree. */
export function changedFiles(
  root: string,
  crate: CrateName,
  release: string,
  ref?: string,
): string[] {
  const sources = [`crates/${crate}/src`, `crates/${crate}/build.rs`];
  const range = ref === undefined ? [release] : [release, ref];
  const files = git(root, ["diff", "--name-only", ...range, "--", ...sources])
    .split("\n")
    .filter(Boolean);
  if (readCrate(root, crate, release).rest !== readCrate(root, crate, ref).rest) {
    files.push(manifestPath(crate));
  }
  return files;
}

/** Whether Cargo takes `version` for the requirement `required`. Its ranges and npm's `^` agree. */
export const accepts = (required: string, version: string): boolean =>
  Bun.semver.satisfies(version, `^${required}`);
