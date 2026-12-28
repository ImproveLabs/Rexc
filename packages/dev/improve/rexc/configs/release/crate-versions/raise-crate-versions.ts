/** Raises the versions of the crates that changed since they were published, and of no others. */
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { git, ROOT, releasesIn } from "@-/dev.improve.rexc.configs.release.releases";
import {
  accepts,
  CRATES,
  type Crate,
  type CrateName,
  changedFiles,
  manifestPath,
  readCrate,
  releaseThatPublished,
} from "#crates";

export type RaiseLevel = "patch" | "minor";

export interface RaisedCrate {
  name: CrateName;
  from: string;
  to: string;
}

export interface RaiseCrateVersionsOptions {
  level: RaiseLevel;
  /** The Rexc repository. Default: this checkout. */
  root?: string;
}

/** Edits the manifests and lock files of the working tree. A crate that already has an unpublished version keeps it. */
export function raiseCrateVersions({
  level,
  root = ROOT,
}: RaiseCrateVersionsOptions): RaisedCrate[] {
  const releases = releasesIn(root, "HEAD");
  const versions = new Map<CrateName, string>();
  const raised: RaisedCrate[] = [];

  // In the order of CRATES, so the versions of what a crate depends on are settled before its own.
  for (const name of CRATES) {
    const crate = readCrate(root, name);
    const publishedBy = releaseThatPublished(root, releases, name, crate.version);
    if (publishedBy !== undefined && !needsVersion(root, name, crate, publishedBy, versions)) {
      versions.set(name, crate.version);
      continue;
    }
    const version = publishedBy === undefined ? crate.version : next(crate.version, level);
    versions.set(name, version);
    if (version !== crate.version) raised.push({ name, from: crate.version, to: version });
    writeManifest(root, name, crate, version, versions);
  }
  if (raised.length > 0) writeLockFiles(root, raised);
  return raised;
}

function needsVersion(
  root: string,
  name: CrateName,
  crate: Crate,
  publishedBy: string,
  versions: ReadonlyMap<CrateName, string>,
): boolean {
  const published = readCrate(root, name, publishedBy).requirements;
  return (
    changedFiles(root, name, publishedBy).length > 0 ||
    [...crate.requirements].some(
      ([other, required]) =>
        required !== published.get(other) || !accepts(required, versions.get(other)!),
    )
  );
}

function next(version: string, level: RaiseLevel): string {
  const [major, minor, patch] = version.split(".").map(Number) as [number, number, number];
  return level === "minor" ? `${major}.${minor + 1}.0` : `${major}.${minor}.${patch + 1}`;
}

/** Edits the text, which keeps its comments. The new sources may use anything of the crates they were built with. */
function writeManifest(
  root: string,
  name: CrateName,
  crate: Crate,
  version: string,
  versions: ReadonlyMap<CrateName, string>,
): void {
  const file = path.join(root, manifestPath(name));
  let text = replaceOnce(
    readFileSync(file, "utf8"),
    `version = "${crate.version}"`,
    `version = "${version}"`,
    file,
  );
  for (const [other, required] of crate.requirements) {
    text = replaceOnce(
      text,
      `${other} = { version = "${required}"`,
      `${other} = { version = "${versions.get(other)!}"`,
      file,
    );
  }
  writeFileSync(file, text);
}

/** Replaces a line's start, which `Cargo.toml` has to have exactly once. */
function replaceOnce(text: string, from: string, to: string, file: string): string {
  const parts = `\n${text}`.split(`\n${from}`);
  if (parts.length !== 2) throw new Error(`${file} should have one line that starts with ${from}`);
  return parts.join(`\n${to}`).slice(1);
}

/** The test crates have lock files of their own. An entry with a `source` is a crate from crates.io, not this one. */
function writeLockFiles(root: string, raised: readonly RaisedCrate[]): void {
  const files = git(root, ["ls-files", ":(glob)crates/**/Cargo.lock"]).split("\n").filter(Boolean);
  for (const file of files) {
    const before = readFileSync(path.join(root, file), "utf8");
    let text = before;
    for (const { name, to } of raised) {
      text = text.replace(
        new RegExp(`(\\[\\[package\\]\\]\\nname = "${name}"\\nversion = )"[^"]+"(?!\\nsource)`),
        `$1"${to}"`,
      );
    }
    if (text !== before) writeFileSync(path.join(root, file), text);
  }
}
