// The resolver: the Rexc modules an app links, found the way expo-modules-autolinking finds Expo modules
// (docs/AUTOLINKING.md, "The resolver").
import { existsSync, readdirSync, statSync } from "node:fs";
import { basename, join, relative, resolve } from "node:path";
import { type AppConfig, type ModuleConfig, readAppConfig, readJson, readModuleConfig } from "./config.ts";
import { clearCrateCache, type ResolvedCrate, readCrate } from "./crate.ts";
import { notAnOwnCrate } from "./flatcap.ts";
import { nodeModulePaths, realpath, type RexcPaths, rexcPathsFor } from "./paths.ts";

export type Platform = "android" | "apple" | "web";

export interface AndroidExtraLibrary {
  module: string;
  dir: string;
  package: string;
  lib: string;
}

export interface ResolvedModule {
  name: string;
  version: string;
  root: string;
  /** From the app's local modules directory rather than node_modules. */
  local: boolean;
  /** 0 for the app's own dependencies, 1 for theirs, and so on; local modules are 0. */
  depth: number;
  config: ModuleConfig;
  crate?: ResolvedCrate;
  android?: { project: string; gradlePath: string };
  apple?: { podspec: string; pod: string };
}

export interface Duplicate {
  name: string;
  /** The copy that is used, then the others. */
  roots: string[];
}

export interface Resolution {
  projectRoot: string;
  config: AppConfig;
  rexc: RexcPaths;
  modules: ResolvedModule[];
  /** The app's own crates (`link.crates`). */
  appCrates: ResolvedCrate[];
  /** The app-owned native library crate (`link.owner`), when set. */
  ownerCrate?: ResolvedCrate;
  androidExtraLibraries: AndroidExtraLibrary[];
  duplicates: Duplicate[];
}

export interface ResolveOptions {
  platform?: Platform;
  rexc?: RexcPaths;
}

const MAX_DEPTH = 9;
const IGNORED = [/^@types\//, /^@babel\//, /^@eslint\//, /^eslint(-|$)/, /^typescript$/];

interface PackageJson {
  name?: string;
  version?: string;
  dependencies?: Record<string, string>;
  optionalDependencies?: Record<string, string>;
  devDependencies?: Record<string, string>;
  peerDependencies?: Record<string, string>;
  peerDependenciesMeta?: Record<string, { optional?: boolean }>;
}

function readPackage(root: string): PackageJson {
  return readJson(join(root, "package.json")) as PackageJson;
}

function dependencyNames(pkg: PackageJson, top: boolean): string[] {
  const peers = Object.keys(pkg.peerDependencies ?? {}).filter((n) => !pkg.peerDependenciesMeta?.[n]?.optional);
  const names = [...Object.keys(pkg.dependencies ?? {}), ...Object.keys(pkg.optionalDependencies ?? {}),
    ...(top ? Object.keys(pkg.devDependencies ?? {}) : []), ...peers];
  return [...new Set(names)].filter((n) => !IGNORED.some((pattern) => pattern.test(n)));
}

function findPackage(name: string, from: string): string | undefined {
  for (const dir of nodeModulePaths(from)) {
    const candidate = join(dir, name);
    if (existsSync(join(candidate, "package.json"))) return realpath(candidate);
  }
  return undefined;
}

export function gradlePath(name: string): string {
  return `:${name.replace(/^@/, "").replaceAll("/", "_")}`;
}

function module(root: string, pkg: PackageJson, config: ModuleConfig, local: boolean, depth: number, platform?: Platform) {
  const name = pkg.name ?? basename(root);
  const crate = config.crate ? readCrate(resolve(root, config.crate)) : undefined;
  const result: ResolvedModule = { name, version: pkg.version ?? "0.0.0", root, local, depth, config, crate };
  if (config.android && platform !== "apple") {
    result.android = { project: resolve(root, config.android.project), gradlePath: gradlePath(name) };
  }
  if (config.apple && platform !== "android") {
    const podspec = resolve(root, config.apple.podspec);
    result.apple = { podspec, pod: basename(podspec).replace(/\.podspec(\.json)?$/, "") };
  }
  return result;
}

/** The app's local modules: each directory of `autolinking.localModules` with a module config. */
function localModules(projectRoot: string, config: AppConfig, platform?: Platform): ResolvedModule[] {
  const dir = resolve(projectRoot, config.autolinking.localModules);
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .sort()
    .map((entry) => join(dir, entry))
    .filter((root) => {
      try {
        return statSync(root).isDirectory();
      } catch {
        return false;
      }
    })
    .flatMap((root) => {
      const moduleConfig = readModuleConfig(root);
      if (!moduleConfig) return [];
      const pkg: PackageJson = existsSync(join(root, "package.json")) ? readPackage(root) : { name: basename(root) };
      return [module(realpath(root), pkg, moduleConfig, true, 0, platform)];
    });
}

export function resolveModules(projectRoot: string, options: ResolveOptions = {}): Resolution {
  const root = realpath(resolve(projectRoot));
  const config = readAppConfig(root);
  const rexc = options.rexc ?? rexcPathsFor(root);
  const excluded = new Set(config.autolinking.exclude);
  const local = localModules(root, config, options.platform).filter((m) => !excluded.has(m.name));
  const localNames = new Set(local.map((m) => m.name));

  // Breadth-first, so the shallowest copy of a package is the one kept, as Expo keeps it.
  const found = new Map<string, { root: string; depth: number; pkg: PackageJson }>();
  const others = new Map<string, Set<string>>();
  const visited = new Set([root, ...local.map((m) => m.root)]);
  let queue = dependencyNames(readPackage(root), true).map((name) => ({ name, from: root }));
  for (let depth = 0; depth <= MAX_DEPTH && (depth === 0 || queue.length > 0); depth++) {
    const next: typeof queue = [];
    if (depth === 0) {
      for (const { root: from } of local) {
        if (existsSync(join(from, "package.json"))) {
          next.push(...dependencyNames(readPackage(from), false).map((name) => ({ name, from })));
        }
      }
    }
    for (const { name, from } of queue) {
      if (localNames.has(name)) continue;
      const dir = findPackage(name, from);
      if (!dir) continue;
      const seen = found.get(name);
      if (seen && seen.root !== dir) {
        others.set(name, (others.get(name) ?? new Set()).add(dir));
      }
      if (visited.has(dir)) continue;
      visited.add(dir);
      const pkg = readPackage(dir);
      if (!seen) found.set(name, { root: dir, depth, pkg });
      next.push(...dependencyNames(pkg, false).map((dependency) => ({ name: dependency, from: dir })));
    }
    queue = next;
  }

  const modules = [...local];
  for (const [name, { root: dir, depth, pkg }] of found) {
    if (excluded.has(name)) continue;
    const moduleConfig = readModuleConfig(dir);
    if (moduleConfig) modules.push(module(dir, pkg, moduleConfig, false, depth, options.platform));
  }
  const kept = modules.filter((m) => !excluded.has(m.name));
  const duplicates = kept
    .filter((m) => others.has(m.name))
    .map((m) => ({ name: m.name, roots: [m.root, ...[...others.get(m.name)!].sort()] }));

  // Cargo builds these libraries themselves, which it does not for a package.
  const ownCrate = (dir: string, key: string): ResolvedCrate => {
    const crate = readCrate(dir);
    if (crate.use) throw notAnOwnCrate(key, dir, root);
    return crate;
  };
  const ownerCrate = config.link.owner ? ownCrate(resolve(root, config.link.owner), "link.owner") : undefined;
  const androidExtraLibraries: AndroidExtraLibrary[] = [];
  if (options.platform !== "apple") {
    for (const module of kept) {
      for (const entry of module.config.android?.libraries ?? []) {
        const crate = ownCrate(resolve(module.root, entry.crate), `${module.name} android.libraries`);
        androidExtraLibraries.push({
          module: module.name,
          dir: crate.dir,
          package: crate.package,
          lib: crate.lib,
        });
      }
    }
  }

  return {
    projectRoot: root,
    config,
    rexc,
    modules: kept,
    // An entry naming its platforms joins only those link crates (linkCrate filters by `linkPlatforms`).
    appCrates: config.link.crates.map((entry) =>
      typeof entry === "string"
        ? readCrate(resolve(root, entry))
        : { ...readCrate(resolve(root, entry.path)), linkPlatforms: entry.platforms },
    ),
    ownerCrate,
    androidExtraLibraries,
    duplicates,
  };
}

/**
 * The resolution after `rexc-codegen generate`, which rewrites the `rexc.json` each crate is read with and nothing else
 * that a resolution reads: the crates are read again, and the app's packages are not walked again.
 */
export function withCratesReread(resolution: Resolution): Resolution {
  clearCrateCache();
  return {
    ...resolution,
    modules: resolution.modules.map((m) => (m.crate ? { ...m, crate: readCrate(m.crate.dir) } : m)),
    appCrates: resolution.appCrates.map((c) => ({ ...c, ...readCrate(c.dir) })),
    ownerCrate: resolution.ownerCrate && readCrate(resolution.ownerCrate.dir),
  };
}

/** The resolution as the Gradle plugin and the Podfile read it (`rexc autolinking resolve --json`). */
export function resolutionJson(resolution: Resolution) {
  const { projectRoot, config, rexc } = resolution;
  return {
    projectRoot,
    rexc: {
      root: rexc.root,
      version: rexc.version,
      cli: rexc.cli,
      crates: rexc.crates,
      android: rexc.android,
      apple: rexc.apple,
    },
    link: {
      ...config.link,
      dir: resolve(projectRoot, config.link.dir),
      owner: resolution.ownerCrate
        ? { dir: resolution.ownerCrate.dir, package: resolution.ownerCrate.package, lib: resolution.ownerCrate.lib }
        : null,
      ownership: resolution.ownerCrate ? "app" : "rexc",
      shippedLibrary: resolution.ownerCrate?.lib ?? config.link.library,
      registersJavaScript: [...resolution.modules.flatMap((m) => m.crate ?? []), ...resolution.appCrates].some(
        (c) => c.rustModules.length > 0,
      ),
    },
    androidExtraLibraries: resolution.androidExtraLibraries,
    modules: resolution.modules.map((m) => ({
      name: m.name,
      version: m.version,
      root: m.root,
      local: m.local,
      crate: m.crate ? { dir: m.crate.dir, package: m.crate.package, lib: m.crate.lib } : null,
      android: m.android ?? null,
      apple: m.apple ?? null,
    })),
    crates: [
      ...new Set([
        ...resolution.modules.flatMap((m) => m.crate ?? []),
        ...resolution.appCrates,
        ...(resolution.ownerCrate ? [resolution.ownerCrate] : []),
        ...resolution.androidExtraLibraries.map((e) => ({ dir: e.dir })),
      ].map((c) => c.dir)),
    ],
    duplicates: resolution.duplicates,
  };
}

/** A line per module, for people. */
export function resolutionText(resolution: Resolution): string {
  const lines = resolution.modules.map((m) => {
    const parts = [m.crate && "rust", m.android && "android", m.apple && "apple"].filter(Boolean).join(", ");
    const where = relative(resolution.projectRoot, m.root) || ".";
    return `${m.name}@${m.version} (${parts || "no native parts"}) ${where}`;
  });
  for (const duplicate of resolution.duplicates) lines.push(`duplicate ${duplicate.name}: ${duplicate.roots.join(", ")}`);
  return lines.length ? lines.join("\n") : "no Rexc modules";
}
