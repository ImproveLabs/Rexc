/**
 * Cargo hashes a crate's version into everything that is compiled with it. So a new version of an unchanged crate makes
 * every app compile that crate, and all of its own that use it, again. And crates.io keeps the first sources it got for a
 * version, so a changed crate without a new version never reaches it. This finds both before anything is published.
 */
import { ROOT, releasesIn } from "@-/dev.improve.rexc.configs.release.releases";
import {
  accepts,
  CRATES,
  type CrateName,
  changedFiles,
  readCrate,
  releaseThatPublished,
} from "#crates";

const RAISE = 'Run _raise-crate-versions (docs/RELEASING.md, "Choosing the crates\' versions").';

export interface CrateVersionsReport {
  /** The version of each crate, and the release that published it. Undefined when this commit would be the first. */
  crates: { name: CrateName; version: string; publishedBy: string | undefined }[];
  /** Why the commit must not be released. Empty when it may be. */
  problems: string[];
}

export interface CheckCrateVersionsOptions {
  /** The commit to check, as it would be released. */
  ref: string;
  /** The Rexc repository. Default: this checkout. */
  root?: string;
  /** Whether crates.io has a version, which the release workflow then skips. */
  isPublished?: (crate: CrateName, version: string) => Promise<boolean>;
}

export async function checkCrateVersions({
  ref,
  root = ROOT,
  isPublished = isOnCratesIo,
}: CheckCrateVersionsOptions): Promise<CrateVersionsReport> {
  const releases = releasesIn(root, ref);
  const now = new Map(CRATES.map((name) => [name, readCrate(root, name, ref)]));
  const report: CrateVersionsReport = { crates: [], problems: [] };

  for (const [name, crate] of now) {
    const { version, requirements } = crate;
    const publishedBy = releaseThatPublished(root, releases, name, version);
    report.crates.push({ name, version, publishedBy });

    if (publishedBy !== undefined) {
      const changed = changedFiles(root, name, publishedBy, ref);
      const before = readCrate(root, name, publishedBy).requirements;
      for (const [other, required] of requirements) {
        if (before.get(other) !== required) changed.push(`its requirement of ${other}`);
      }
      if (changed.length > 0) {
        report.problems.push(
          `${name} changed, but its version is still ${version}, which ${publishedBy} published. crates.io would keep ` +
            `the old sources. ${RAISE}\nChanged since ${publishedBy}:\n${changed.map((file) => `  ${file}`).join("\n")}`,
        );
      }
      continue;
    }

    if (await isPublished(name, version)) {
      // From a release that failed before its tag, so there is nothing to compare with.
      report.problems.push(
        `${name} ${version} is already on crates.io, but no release tag has that version, so its sources are ` +
          "unknown. Raise it once more.",
      );
    }
    const last = releases[0]!;
    const before = readCrate(root, name, last);
    const outgrown = [...before.requirements].some(
      ([other, required]) => !accepts(required, now.get(other)!.version),
    );
    if (!outgrown && changedFiles(root, name, last, ref).length === 0) {
      report.problems.push(
        `${name} has not changed since ${last}, but its version went from ${before.version} to ${version}. Every app ` +
          `would compile it, and each crate that uses it, again. Set it back to ${before.version}, and what others ask ` +
          "for with it.",
      );
      continue;
    }
    for (const [other, required] of requirements) {
      const current = now.get(other)!.version;
      if (required !== current) {
        report.problems.push(
          `${name} ${version} is new and was built with ${other} ${current}, but asks for ${required}. ${RAISE}`,
        );
      }
    }
  }
  return report;
}

async function isOnCratesIo(crate: CrateName, version: string): Promise<boolean> {
  const url = `https://crates.io/api/v1/crates/${crate}/${version}`;
  const { status } = await fetch(url, {
    headers: { "User-Agent": "ImproveLabs-Rexc-Release" },
    signal: AbortSignal.timeout(30_000),
  });
  if (status === 200) return true;
  if (status === 404) return false;
  throw new Error(
    `Cannot tell whether ${crate} ${version} is on crates.io: HTTP ${status} from ${url}`,
  );
}
