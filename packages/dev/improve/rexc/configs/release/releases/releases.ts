/** Reads Rexc's releases, which are the tags `v<npm version>`, from Git. */
import path from "node:path";

/** The Rexc checkout: seven levels above `packages/dev/improve/rexc/configs/release/releases`. */
export const ROOT = path.resolve(import.meta.dir, "../../../../../../..");

/** The releases that `ref` contains, the newest first. */
export function releasesIn(root: string, ref: string): string[] {
  const releases = git(root, ["tag", "--merged", ref, "--list", "v*", "--sort=-v:refname"])
    .split("\n")
    .filter(Boolean);
  if (releases.length === 0) {
    throw new Error("This checkout has no release tags to compare with. Run: git fetch --tags");
  }
  return releases;
}

/**
 * The first release that had `version`: a registry keeps what that one published. Releases since then that have it
 * too were skipped there.
 */
export function firstReleaseWith(
  releases: readonly string[],
  version: string,
  versionAt: (release: string) => string | undefined,
): string | undefined {
  let first: string | undefined;
  for (const release of releases) {
    if (versionAt(release) === version) first = release;
    else if (first !== undefined) break;
  }
  return first;
}

export function git(root: string, args: readonly string[]): string {
  const result = Bun.spawnSync(["git", ...args], { cwd: root, stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) {
    throw new Error(
      `git ${args.join(" ")} exited ${result.exitCode}: ${result.stderr.toString().trim()}`,
    );
  }
  return result.stdout.toString();
}
