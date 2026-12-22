/**
 * An app compiles the C++ in the npm package `@improvelabs/rexc`, and takes the Kotlin it calls from Maven Central
 * (`dev.improve.rexc`). The release workflow publishes both from one commit, but skips an Android version that is
 * already on Maven Central. So Android sources that changed while the version stayed the same reach apps as new C++
 * beside old Kotlin, which crashes. This finds that before anything is published.
 */
import path from "node:path";

/** The Rexc checkout: seven levels above `packages/dev/improve/rexc/configs/release/android-version`. */
const ROOT = path.resolve(import.meta.dir, "../../../../../../..");

const CODEMODS = "packages/dev/improve/rexc/configs/patching/codemods/expo-modules-v2-android";
const ANDROID = "packages/dev/improve/rexc/android";

/** Where the version is set: the `libs.versions.toml` of the patched upstream repository. */
const VERSION_SOURCE = `${CODEMODS}/build-edits.ts`;

/** The files that make an app resolve a version, which have to name the one this commit publishes. */
const VERSION_USERS = [
  VERSION_SOURCE,
  "hosts/node/android/autolinking/src/main/groovy/dev/improve/rexc/autolinking/RexcAutolinkingSettingsPlugin.groovy",
  `${ANDROID}/rexc-expo-app/expo-modules-core-59.patch`,
];

/**
 * What the Maven artifacts are built from: upstream's commit, Rexc's edits to it, and Rexc's own sources. The edits
 * also cover upstream's tests, so an edit to those alone asks for a new version too.
 */
const PUBLISHED_SOURCES = [
  "repos/expo-modules-v2-android",
  `:(glob)${CODEMODS}/*.ts`,
  `${ANDROID}/api/cpp/kolibri-patches`,
  `${ANDROID}/api/cpp/rexc`,
  `${ANDROID}/api/kotlin`,
  `${ANDROID}/compiler-plugin/src`,
  `${ANDROID}/gradle-plugin/src`,
  `${ANDROID}/react`,
  "rexc-apple/Sources/rexc-jsi",
];

const VERSION = /\b\d+\.\d+\.\d+-rexc\.\d+\b/g;

export interface AndroidVersionReport {
  /** The Android version the commit has. */
  version: string;
  /** The release whose sources are on Maven Central under that version. Undefined when it is not there yet. */
  comparedWith?: string;
  /** Why the commit must not be released. Empty when it may be. */
  problems: string[];
}

export interface CheckAndroidVersionOptions {
  /** The commit to check, as it would be released. */
  ref: string;
  /** The Rexc repository. Default: this checkout. */
  root?: string;
  /** Whether a version is on Maven Central, which the release workflow then skips. */
  isPublished?: (version: string) => Promise<boolean>;
}

export async function checkAndroidVersion({
  ref,
  root = ROOT,
  isPublished = isOnMavenCentral,
}: CheckAndroidVersionOptions): Promise<AndroidVersionReport> {
  const version = versionAt(root, ref);
  if (version === undefined) throw new Error(`${VERSION_SOURCE} sets no Android version at ${ref}`);

  const problems = [];
  for (const file of VERSION_USERS) {
    const other = versionsIn(root, ref, file).filter((found) => found !== version);
    if (other.length > 0) {
      problems.push(
        `${file} names the Android library ${[...new Set(other)].join(", ")}, but this commit publishes ${version}.`,
      );
    }
  }
  if (!(await isPublished(version))) return { version, problems };

  const release = firstReleaseWith(root, ref, version);
  if (release === undefined) {
    // Maven Central got it from a release that failed before its tag, so there is nothing to compare with.
    problems.push(
      `The Android library ${version} is already on Maven Central, but no release tag has that version, so its ` +
        `sources are unknown. Raise ${version} to the next -rexc.N (UPSTREAM.md, "Publishing").`,
    );
    return { version, problems };
  }
  const changed = git(root, ["diff", "--name-only", release, ref, "--", ...PUBLISHED_SOURCES])
    .split("\n")
    .filter(Boolean);
  if (changed.length > 0) {
    problems.push(
      `The Android library's sources changed, but its version is still ${version}, which ${release} published. Maven ` +
        `Central would keep the old Kotlin, and apps would run this commit's C++ with it. Raise ${version} to the ` +
        `next -rexc.N (UPSTREAM.md, "Publishing").\nChanged since ${release}:\n` +
        changed.map((file) => `  ${file}`).join("\n"),
    );
  }
  return { version, comparedWith: release, problems };
}

/**
 * The first release that had `version`: Maven Central keeps what that one published. Releases since then that have it
 * too were skipped there.
 */
function firstReleaseWith(root: string, ref: string, version: string): string | undefined {
  const releases = git(root, ["tag", "--merged", ref, "--list", "v*", "--sort=-v:refname"])
    .split("\n")
    .filter(Boolean);
  if (releases.length === 0) {
    throw new Error("This checkout has no release tags to compare with. Run: git fetch --tags");
  }
  let first: string | undefined;
  for (const release of releases) {
    if (versionAt(root, release) === version) first = release;
    else if (first !== undefined) break;
  }
  return first;
}

function versionAt(root: string, ref: string): string | undefined {
  return versionsIn(root, ref, VERSION_SOURCE)[0];
}

/** The Android versions a file names at a commit. None when the file is not there, as in older releases. */
function versionsIn(root: string, ref: string, file: string): string[] {
  if (git(root, ["ls-tree", "--name-only", ref, "--", file]).trim() === "") return [];
  return git(root, ["show", `${ref}:${file}`]).match(VERSION) ?? [];
}

async function isOnMavenCentral(version: string): Promise<boolean> {
  const artifact = "expo-modules-v2-react";
  const url = `https://repo1.maven.org/maven2/dev/improve/rexc/${artifact}/${version}/${artifact}-${version}.aar`;
  const { status } = await fetch(url, { method: "HEAD", signal: AbortSignal.timeout(30_000) });
  if (status === 200) return true;
  if (status === 404) return false;
  throw new Error(`Cannot tell whether ${version} is on Maven Central: HTTP ${status} from ${url}`);
}

function git(root: string, args: readonly string[]): string {
  const result = Bun.spawnSync(["git", ...args], { cwd: root, stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) {
    throw new Error(
      `git ${args.join(" ")} exited ${result.exitCode}: ${result.stderr.toString().trim()}`,
    );
  }
  return result.stdout.toString();
}
