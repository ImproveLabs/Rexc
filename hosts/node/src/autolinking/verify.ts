// `rexc autolinking verify`: what would make an app's link wrong, found before a build.
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { linkCrate } from "./link.ts";
import { LinkError } from "./linked.ts";
import { APP_LINK_RLIB } from "./link-mode.ts";
import {
  findEnclosingWorkspace,
  isWorkspaceMember,
  readRootCratesIoPatch,
  requiredRexcPatchesFromLinkManifest,
  workspaceMemberPath,
} from "./workspace.ts";
import semver from "semver";
import { codegenTargetDir, findCodegen } from "./codegen.ts";
import { codegenCrates } from "./codegen-crates.ts";
import { readJson } from "./config.ts";
import { crateManifestPath, readCrate, type ResolvedCrate } from "./crate.ts";
import { PACKAGE_NAME, realpath } from "./paths.ts";
import type { Resolution } from "./resolve.ts";

export interface Problem {
  where: string;
  message: string;
}

export function verify(resolution: Resolution): Problem[] {
  const problems: Problem[] = [];
  const at = (path: string) => relative(resolution.projectRoot, path) || ".";
  for (const duplicate of resolution.duplicates) {
    problems.push({
      where: duplicate.name,
      message: `installed more than once (${duplicate.roots.map(at).join(", ")}); the app links the first. Dedupe it.`,
    });
  }
  const checkCrate = (crate: ResolvedCrate) => {
    if (crate.rexc && !crate.rexc.named && !crate.rexc.path?.startsWith(resolution.rexc.crates)) {
      problems.push({
        where: at(join(crate.dir, "Cargo.toml")),
        message: 'depends on rexc other than by name, which the app patches: write rexc = { version = "*" }',
      });
    }
  };
  for (const module of resolution.modules) {
    if (module.crate) checkCrate(module.crate);
    const pkg = existsSync(join(module.root, "package.json"))
      ? (readJson(join(module.root, "package.json")) as { peerDependencies?: Record<string, string> })
      : {};
    const range = pkg.peerDependencies?.[PACKAGE_NAME];
    if (range && !semver.satisfies(resolution.rexc.version, range, { includePrerelease: true })) {
      problems.push({
        where: module.name,
        message: `needs ${PACKAGE_NAME}@${range}, but the app has ${resolution.rexc.version}`,
      });
    }
    if (module.android && !existsSync(module.android.project)) {
      problems.push({ where: module.name, message: `no Android project at ${at(module.android.project)}` });
    }
    if (module.apple && !existsSync(module.apple.podspec)) {
      problems.push({ where: module.name, message: `no podspec at ${at(module.apple.podspec)}` });
    }
  }
  for (const crate of resolution.appCrates) checkCrate(crate);
  problems.push(...verifyLinkCrate(resolution));

  if (resolution.ownerCrate) {
    const owner = resolution.ownerCrate;
    checkCrate(owner);
    if (owner.services.length > 0 || owner.providers.length > 0 || owner.starts.length > 0) {
      problems.push({
        where: at(join(owner.dir, "Cargo.toml")),
        message:
          "the owner crate declares services, providers or start hooks, which the link crate cannot name since the owner depends on it: move them to a crate in link.crates",
      });
    }
    const linkDir = resolve(resolution.projectRoot, resolution.config.link.dir);
    if (!crateTypesInclude(owner, "cdylib") && !crateTypesInclude(owner, "staticlib")) {
      problems.push({
        where: at(join(owner.dir, "Cargo.toml")),
        message: 'the owner crate must set [lib] crate-type to include "cdylib" (Android) and/or "staticlib" (Apple)',
      });
    }
    const manifest = readFileSync(join(owner.dir, "Cargo.toml"), "utf8");
    const linkDep = relative(owner.dir, linkDir).replaceAll("\\", "/");
    if (!manifest.includes(linkDep) && !manifest.includes("rexc-autolink") && !manifest.includes(APP_LINK_RLIB)) {
      problems.push({
        where: at(join(owner.dir, "Cargo.toml")),
        message: `add a path dependency on the generated link crate at ${at(linkDir)}`,
      });
    }
    const libRs = join(owner.dir, owner.libPath);
    if (existsSync(libRs)) {
      const src = readFileSync(libRs, "utf8");
      if (!src.includes("::start()") && !src.includes("rexc_link_start")) {
        problems.push({
          where: at(libRs),
          message: `call ${APP_LINK_RLIB}::start() (or export rexc_link_start that does) from the app native entry point`,
        });
      }
    } else {
      problems.push({ where: at(owner.dir), message: `owner crate has no ${owner.libPath}` });
    }
    problems.push(...verifyEnclosingWorkspace(resolution));
  }

  for (const extra of resolution.androidExtraLibraries) {
    const crate = readCrate(extra.dir);
    if (!crateTypesInclude(crate, "cdylib")) {
      problems.push({
        where: at(join(crate.dir, "Cargo.toml")),
        message: `extra native library ${extra.lib} must be a cdylib crate`,
      });
    }
    checkCrate(crate);
  }

  return problems;
}

/**
 * The link crate as `rexc` would write it: its services must each have one provider (`REXC0504`, `REXC0505`,
 * `REXC0506`), and the committed copy must be the same, or a stale one could hide a missing provider. A link crate not
 * written yet is not checked: the build writes it.
 */
function verifyLinkCrate(resolution: Resolution): Problem[] {
  let link: ReturnType<typeof linkCrate>;
  try {
    link = linkCrate(resolution);
  } catch (error) {
    if (error instanceof LinkError) return [{ where: "link crate", message: error.message }];
    throw error;
  }
  if (!existsSync(join(link.dir, "Cargo.toml"))) return [];
  const stale = Object.entries(link.files)
    .filter(([file, contents]) => !existsSync(join(link.dir, file)) || readFileSync(join(link.dir, file), "utf8") !== contents)
    .map(([file]) => relative(resolution.projectRoot, join(link.dir, file)));
  return stale.length === 0
    ? []
    : [{
        where: relative(resolution.projectRoot, link.dir) || ".",
        message: `differs from what rexc writes (${stale.join(", ")}): run rexc autolinking link and commit the result`,
      }];
}

function crateTypesInclude(crate: ResolvedCrate, kind: string): boolean {
  if (crate.crateTypes.length === 0) return kind === "cdylib";
  return crate.crateTypes.includes(kind);
}

/** `rexc check` warnings: Kotlin/Swift platform halves with no `web=` attribute. */
export function verifyWebWarnings(manifestPath: string): string[] {
  const rexcJsonPath = crateManifestPath(dirname(manifestPath));
  if (!existsSync(rexcJsonPath)) return [];
  const manifest = readJson(rexcJsonPath) as {
    modules?: { name: string; kotlin?: string; swift?: string; web?: string }[];
  };
  const warnings: string[] = [];
  for (const module of manifest.modules ?? []) {
    const native = Boolean(module.kotlin || module.swift);
    if (native && !module.web) {
      warnings.push(
        `module ${module.name} has a native platform half but no web= implementation (members will throw ERR_REXC_UNSUPPORTED_PLATFORM on web unless pure Rust)`,
      );
    }
  }
  return warnings;
}

export function verifyCodegen(resolution: Resolution, binary = findCodegen(resolution.rexc, codegenTargetDir(resolution.rexc, resolution.projectRoot))): Problem[] {
  const problems: Problem[] = [];
  const at = (path: string) => relative(resolution.projectRoot, path) || ".";
  const named = [...resolution.modules.flatMap((m) => m.crate ?? []), ...resolution.appCrates].map((crate) => ({
    dir: crate.dir,
    manifest: join(crate.dir, "Cargo.toml"),
    discovered: false,
  }));
  const seen = new Set(named.map((crate) => realpath(crate.dir)));
  const discovered = codegenCrates(resolution).filter((crate) => crate.discovered && !seen.has(crate.dir));
  const crates = [...named, ...discovered];
  if (crates.length === 0) return problems;
  const args = [
    "check",
    ...crates.flatMap((crate) => [crate.discovered ? "--declared-manifest" : "--manifest-path", crate.manifest]),
  ];
  const result = spawnSync(binary, args, {
    cwd: resolution.projectRoot,
    encoding: "utf8",
  });
  if (result.error) {
    problems.push({ where: ".", message: result.error.message });
  } else if (result.status !== 0) {
    const detail = `${result.stderr ?? ""}${result.stdout ?? ""}`.trim();
    problems.push({ where: ".", message: detail || `rexc-codegen check exited ${result.status}` });
  }
  return problems;
}

function verifyEnclosingWorkspace(resolution: Resolution): Problem[] {
  const owner = resolution.ownerCrate;
  if (!owner) return [];
  const workspace = findEnclosingWorkspace(owner);
  if (!workspace) return [];

  const problems: Problem[] = [];
  const at = (path: string) => relative(resolution.projectRoot, path) || ".";
  const linkDir = resolve(resolution.projectRoot, resolution.config.link.dir);
  const linkManifest = join(linkDir, "Cargo.toml");

  if (!isWorkspaceMember(workspace, linkManifest)) {
    const member = workspaceMemberPath(workspace, resolution.projectRoot, resolution.config.link.dir);
    problems.push({
      where: at(workspace.rootManifest),
      message: `add "${member}" to [workspace] members (required when link.owner is in this workspace; rexc explain REXC0502)`,
    });
  }

  const link = linkCrate(resolution);
  const linkToml = link.files["Cargo.toml"];
  if (linkToml) {
    const need = requiredRexcPatchesFromLinkManifest(linkToml, linkDir, workspace.rootDir);
    const have = readRootCratesIoPatch(workspace.rootManifest);
    const missing = Object.keys(need)
      .filter((name) => {
        const expected = need[name]!;
        const actual = have[name]?.path?.replaceAll("\\", "/");
        return actual !== expected;
      })
      .sort();
    if (missing.length > 0) {
      const lines = missing.map((name) => `${name} = { path = "${need[name]}" }`).join("\n");
      problems.push({
        where: at(workspace.rootManifest),
        message: `add [patch.crates-io] entries:\n${lines}\n(rexc explain REXC0502)`,
      });
    }
  }

  return problems;
}
