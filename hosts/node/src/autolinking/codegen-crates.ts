// The crates `rexc generate --all` and `rexc check --all` cover: those the app names, and every crate of its Cargo
// workspace that depends on `rexc` (docs/AUTOLINKING.md, "Generating for the whole app").
import { spawnSync } from "node:child_process";
import { dirname } from "node:path";
import { findCrateManifest, readCrate, REXC_PACKAGE } from "./crate.ts";
import { packagesIn } from "./flatcap.ts";
import { realpath } from "./paths.ts";
import type { Resolution } from "./resolve.ts";

export interface CodegenCrate {
  /** The crate's directory, with links resolved. */
  dir: string;
  /** Its Cargo.toml, or a Flatcap package's package.json. */
  manifest: string;
  /**
   * Found in the Cargo workspace rather than named by the app. rexc-codegen passes over such a crate when it has no
   * library or declares nothing (`--declared-only`), so a crate that only uses Rexc gets no generated folder.
   */
  discovered: boolean;
}

interface CargoMetadata {
  packages: {
    id: string;
    name: string;
    manifest_path: string;
    dependencies: { name: string; kind: string | null }[];
    metadata: { flatcap?: Record<string, { crate?: string }> } | null;
  }[];
  workspace_members: string[];
}

/**
 * The manifests of the members of the Cargo workspace at or above `projectRoot` that depend on `rexc` (not only as a
 * dev-dependency), from one `cargo metadata --no-deps`. Empty when there is no Cargo project there. Flatcap's shared
 * crate stands for its packages, also for those it splits into crates of their own (`crate.split`).
 */
export function workspaceRexcCrates(projectRoot: string): string[] {
  const result = spawnSync(
    process.env.CARGO ?? "cargo",
    ["metadata", "--no-deps", "--format-version", "1", "--offline"],
    { cwd: projectRoot, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 },
  );
  if (result.error) throw result.error;
  if (result.status !== 0) {
    if (/could not find `Cargo\.toml`/.test(result.stderr)) return [];
    throw new Error(`cargo metadata in ${projectRoot} failed: ${result.stderr.trim()}`);
  }
  const metadata = JSON.parse(result.stdout) as CargoMetadata;
  const members = new Set(metadata.workspace_members);
  // These hold the same packages again, each behind a `#[cfg(feature)]`.
  const split = new Set(
    metadata.packages.flatMap((p) => Object.values(p.metadata?.flatcap ?? {}).flatMap(({ crate }) => crate ?? [])),
  );
  return metadata.packages
    .filter((p) => members.has(p.id) && p.dependencies.some((d) => d.name === REXC_PACKAGE && d.kind !== "dev"))
    .flatMap((p) => {
      const packages = packagesIn(dirname(p.manifest_path));
      if (packages.length > 0) return packages.map(readCrate).flatMap((c) => (c.rexc ? [c.manifest] : []));
      return split.has(p.name) ? [] : [p.manifest_path];
    })
    .sort();
}

/**
 * The app's local module crates and `link.crates`, then the other Rexc crates of its Cargo workspace, each once.
 */
export function codegenCrates(resolution: Resolution): CodegenCrate[] {
  const named = [...resolution.modules.filter((m) => m.local && m.crate).map((m) => m.crate!.dir),
    ...resolution.appCrates.map((c) => c.dir)];
  const crates = new Map<string, CodegenCrate>();
  const add = (dir: string, discovered: boolean) => {
    const real = realpath(dir);
    if (!crates.has(real)) crates.set(real, { dir: real, manifest: findCrateManifest(real)!, discovered });
  };
  for (const dir of named) add(dir, false);
  for (const manifest of workspaceRexcCrates(resolution.projectRoot)) add(dirname(manifest), true);
  return [...crates.values()];
}
