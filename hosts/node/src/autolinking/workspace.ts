// App-owned owner crates inside the app's Cargo workspace (rexc 0.4.1).
import { spawnSync, type SpawnSyncReturns } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { parse as parseToml } from "smol-toml";
import type { ResolvedCrate } from "./crate.ts";

const posix = (path: string) => path.split("\\").join("/");

export interface EnclosingWorkspace {
  rootManifest: string;
  rootDir: string;
  /** Absolute paths to member Cargo.toml files from `cargo metadata`. */
  members: string[];
}

function cargo(args: string[], cwd: string): SpawnSyncReturns<string> {
  // A large workspace's `cargo metadata` passes Node's default 1 MiB buffer.
  const result = spawnSync(process.env.CARGO ?? "cargo", args, { cwd, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 });
  // A cargo that could not run, or whose output was cut off, must not read as "no enclosing workspace".
  if (result.error) throw new Error(`cargo ${args[0]} failed in ${cwd}: ${result.error.message}`);
  return result;
}

/** When the owner crate is a member of a larger workspace, return that workspace root. */
export function findEnclosingWorkspace(owner: ResolvedCrate): EnclosingWorkspace | undefined {
  const ownerManifest = join(owner.dir, "Cargo.toml");
  const located = cargo(
    ["locate-project", "--workspace", "--manifest-path", ownerManifest, "--message-format", "plain"],
    owner.dir,
  );
  if (located.status !== 0) return undefined;
  const rootManifest = located.stdout.trim().split(/\r?\n/)[0]!.trim();
  if (!rootManifest || resolve(rootManifest) === resolve(ownerManifest)) return undefined;

  const meta = cargo(["metadata", "--format-version", "1", "--manifest-path", rootManifest, "--no-deps"], dirname(rootManifest));
  if (meta.status !== 0) return undefined;
  let data: { packages?: { manifest_path: string }[] };
  try {
    data = JSON.parse(meta.stdout) as { packages?: { manifest_path: string }[] };
  } catch {
    return undefined;
  }
  const packages = data.packages ?? [];
  const ownerInWorkspace = packages.some((p) => resolve(p.manifest_path) === resolve(ownerManifest));
  if (!ownerInWorkspace) return undefined;
  const members = packages.map((p) => p.manifest_path);
  return { rootManifest, rootDir: dirname(rootManifest), members };
}

export function isWorkspaceMember(workspace: EnclosingWorkspace, manifestPath: string): boolean {
  return workspace.members.some((m) => resolve(m) === resolve(manifestPath));
}

export function workspaceMemberPath(workspace: EnclosingWorkspace, projectRoot: string, dir: string): string {
  return posix(relative(workspace.rootDir, resolve(projectRoot, dir)));
}

type PatchedManifest = { patch?: { "crates-io"?: Record<string, { path?: string }> } };

/** The `[patch.crates-io]` entries of a link crate in `linkDir`, as paths relative to `workspaceRoot`. */
export function requiredRootPatches(patch: Record<string, { path: string }>, linkDir: string, workspaceRoot: string): Record<string, string> {
  return Object.fromEntries(
    Object.entries(patch).map(([name, { path }]) => [name, posix(relative(workspaceRoot, resolve(linkDir, path)))]),
  );
}

export function readRootCratesIoPatch(rootManifest: string): Record<string, { path?: string }> {
  const parsed = parseToml(readFileSync(rootManifest, "utf8")) as PatchedManifest;
  return parsed.patch?.["crates-io"] ?? {};
}
/**
 * The root of the nearest enclosing Cargo workspace whose `members` list `dir` (exactly, or by a `*` glob), read from
 * the manifest rather than `cargo metadata`, which fails while a listed member has not been generated yet.
 */
export function declaredWorkspaceMember(dir: string): string | undefined {
  let current = dirname(resolve(dir));
  for (;;) {
    const manifest = join(current, "Cargo.toml");
    if (existsSync(manifest)) {
      const parsed = parseToml(readFileSync(manifest, "utf8")) as { workspace?: { members?: string[]; exclude?: string[] } };
      if (parsed.workspace) {
        const path = posix(relative(current, resolve(dir)));
        const matches = (pattern: string) =>
          new RegExp(`^${pattern.replace(/\/$/, "").replace(/[.+?^${}()|[\]\\]/g, "\\$&").replaceAll("*", "[^/]*")}$`).test(path);
        if ((parsed.workspace.exclude ?? []).some(matches)) return undefined;
        return (parsed.workspace.members ?? []).some(matches) ? current : undefined;
      }
    }
    const parent = dirname(current);
    if (parent === current) return undefined;
    current = parent;
  }
}
