// A module's or app's Rust crate, as autolinking needs it: read from Cargo.toml with smol-toml (for a Flatcap package,
// from its package.json) and from the generated rexc.json manifest.
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { parse } from "smol-toml";
import { type Cfg, eitherCfg, targetCfg } from "./cfg.ts";
import { ConfigError, readJson, type LinkPlatform } from "./config.ts";
import {
  clearSharedCrates,
  missingManifest,
  packageManifestPath,
  packagesTaken,
  type PackageUse,
  readPackageManifest,
  type Table,
  table,
} from "./flatcap.ts";

/** Rexc's crates, by their crates.io names, which are also their folders under `crates/` (docs/AUTOLINKING.md, "How a
 * module crate depends on Rexc"). A module crate takes them by name (`rexc = { version = "*" }`), and
 * the app's workspace root patches each name to the crate of the Rexc it installed. */
export const REXC_CRATES = ["rexc", "rexc-macros", "rexc-buffer", "rexc-decl", "rexc-codegen"] as const;
export type RexcCrate = (typeof REXC_CRATES)[number];
/** The runtime crate's package name, which is also its name in Rust paths. */
export const REXC_PACKAGE = "rexc";
export const isRexcCrate = (name: string): name is RexcCrate => (REXC_CRATES as readonly string[]).includes(name);

export interface RexcDependency {
  /** Taken by name from crates.io (no `path`, `git` or `registry`), which the app's workspace root patches. */
  named: boolean;
  path?: string;
  features: string[];
}

export interface ResolvedCrate {
  dir: string;
  /** Its Cargo.toml, or a Flatcap package's package.json. */
  manifest: string;
  /** `[lib] crate-type` from Cargo.toml when present. */
  crateTypes: string[];
  /** The package name (`[package] name`), the dependency key in the link crate. */
  package: string;
  /** The library name (`[lib] name`, else the package name with `-` as `_`), the name in Rust paths. */
  lib: string;
  /** What names it in the link crate: `lib`, or `<shared crate>::<lib>` for a Flatcap package. */
  rustPath: string;
  /** For a Flatcap package, how the link crate depends on it. */
  use?: PackageUse;
  /** The library entry file (`[lib] path`, defaulting to `"src/lib.rs"`). */
  libPath: string;
  /** How the crate depends on `rexc`, when it does. */
  rexc?: RexcDependency;
  /** The other crates it takes by name from crates.io: module crates it depends on, which the app patches to their
   * directories, among ordinary crates.io dependencies. */
  namedDependencies: string[];
  /** The directories of the crates it takes by path, its workspace's `{ workspace = true }` ones included: the crates
   * they take by name need patching too. */
  pathDependencies: string[];
  /** Pure Rust `#[rexc::module] impl` types (registered as `REXC_JS` and `REXC_WEB`). */
  rustModules: string[];
  /** Every wasm buffer module, including `#[rexc::object]` types (`REXC_WEB` only). */
  rustWebModules: string[];
  /** For a `link.crates` entry that names its platforms, the link crates it joins; otherwise every one. */
  linkPlatforms?: LinkPlatform[];
  /** The Kotlin classes implementing its modules on Android (`kotlin` in rexc.json). */
  kotlinModules: string[];
  /** The Swift classes implementing its modules on Apple (`swift` in rexc.json). */
  swiftModules: string[];
  /** The crates linked into a library with it: its `[dependencies]` for any target, with an optional one only when a
   * default feature turns it on. Build and dev dependencies are not linked. `cfg` holds, by path or package name,
   * those only `[target.'cfg(…)'.dependencies]` tables name: the condition Cargo builds them under. */
  linked: { paths: string[]; named: string[]; cfg: Map<string, Cfg> };
  /** Its `#[rexc::service]` traits (`services` in rexc.json, SERVICES.md 3.2). */
  services: ManifestService[];
  /** Its `#[rexc::provide]` impls (`providers` in rexc.json). */
  providers: ManifestProvider[];
  /** Its `#[rexc::start]` functions, in source order (`starts` in rexc.json). */
  starts: ManifestStart[];
}

/** A platform as rexc.json names it: Rexc's backends. */
export type LinkedPlatform = "android" | "apple" | "web";

export interface ManifestService {
  name: string;
  optional: boolean;
  platforms: LinkedPlatform[];
  source: string;
}

export interface ManifestProvider {
  /** The provider's type, public at its crate's root. */
  type: string;
  /** The service trait as `<crate>::<Trait>`, the crate as the provider's crate imports it, or `crate` for its own. */
  service: string;
  platforms: LinkedPlatform[];
  source: string;
}

export interface ManifestStart {
  name: string;
  /** Skipped when the process has no host (`#[rexc::start(host)]`). */
  host: boolean;
  platforms: LinkedPlatform[];
  source: string;
}

interface WorkspaceInfo {
  dir: string;
  dependencies: Table;
  rexcMetadata: Table;
}

const workspaces = new Map<string, WorkspaceInfo | undefined>();

/** `[workspace.dependencies]` and `[workspace.metadata.rexc]` of the Cargo workspace at or above `dir`. */
function enclosingWorkspace(dir: string): WorkspaceInfo | undefined {
  for (let current = resolve(dir); ; ) {
    const manifest = join(current, "Cargo.toml");
    if (existsSync(manifest)) {
      const text = readFileSync(manifest, "utf8");
      if (/^\[workspace(?:\.|\])/m.test(text)) {
        if (!workspaces.has(manifest)) {
          let info: WorkspaceInfo | undefined;
          try {
            const ws = table((parse(text) as Table).workspace);
            info = {
              dir: current,
              dependencies: table(ws.dependencies),
              rexcMetadata: table(table(ws.metadata).rexc),
            };
          } catch {
            info = undefined;
          }
          workspaces.set(manifest, info);
        }
        return workspaces.get(manifest);
      }
    }
    const parent = dirname(current);
    if (parent === current) return undefined;
    current = parent;
  }
}

/** Where `rexc-codegen` writes `dir`'s manifest (`generated/rexc.json` unless `manifest-dir` / `manifest-file` is set). */
export function crateManifestPath(dir: string, crateToml?: Table, workspace = enclosingWorkspace(dir)): string {
  let toml = crateToml;
  if (!toml) {
    try {
      toml = readManifest(dir).toml;
    } catch {
      toml = undefined;
    }
  }
  const own = table(table(table(toml?.package).metadata).rexc);
  const ws = workspace?.rexcMetadata ?? {};
  const manifestDir = typeof own["manifest-dir"] === "string"
    ? own["manifest-dir"]
    : typeof ws["manifest-dir"] === "string"
      ? ws["manifest-dir"]
      : "generated";
  const manifestFile = typeof own["manifest-file"] === "string"
    ? own["manifest-file"]
    : typeof ws["manifest-file"] === "string"
      ? ws["manifest-file"]
      : "rexc.json";
  return join(dir, manifestDir, manifestFile);
}

const crateCache = new Map<string, ResolvedCrate>();

export function clearCrateCache(): void {
  crateCache.clear();
  clearSharedCrates();
}

/** The manifest of the crate in `dir`: its Cargo.toml, or a Flatcap package's package.json. `undefined` when `dir` is
 * the folder of neither. */
export function findCrateManifest(dir: string): string | undefined {
  const manifest = join(dir, "Cargo.toml");
  return existsSync(manifest) ? manifest : packageManifestPath(dir);
}

function readManifest(dir: string): { manifest: string; toml: Table; use?: PackageUse } {
  const manifest = join(dir, "Cargo.toml");
  if (!existsSync(manifest)) {
    const found = readPackageManifest(dir);
    if (!found) throw new ConfigError(missingManifest(dir));
    return { manifest: join(dir, "package.json"), ...found };
  }
  try {
    return { manifest, toml: parse(readFileSync(manifest, "utf8")) as Table };
  } catch (error) {
    throw new ConfigError(`${manifest}: ${(error as Error).message}`);
  }
}

export function readCrate(dir: string): ResolvedCrate {
  const key = resolve(dir);
  const cached = crateCache.get(key);
  if (cached) return cached;
  const result = readCrateUncached(dir);
  crateCache.set(key, result);
  return result;
}

function readCrateUncached(dir: string): ResolvedCrate {
  const { manifest, toml, use } = readManifest(dir);
  const pkg = table(toml.package);
  if (typeof pkg.name !== "string") throw new ConfigError(`${manifest}: no [package] name`);
  const libTable = table(toml.lib);
  const libName = libTable.name;
  const libPath = typeof libTable.path === "string" && libTable.path.length > 0 ? libTable.path : "src/lib.rs";
  const crateType = libTable["crate-type"];
  const crateTypes = Array.isArray(crateType)
    ? crateType.filter((t): t is string => typeof t === "string")
    : typeof crateType === "string"
      ? [crateType]
      : [];
  const dependencies: { group: Record<string, unknown>; cfg?: Cfg; normal: boolean }[] = [
    { group: table(toml.dependencies), normal: true },
    { group: table(toml["build-dependencies"]), normal: false },
  ];
  for (const [key, target] of Object.entries(table(toml.target))) {
    const cfg = targetCfg(key);
    dependencies.push({ group: table(table(target).dependencies), cfg, normal: true });
    dependencies.push({ group: table(table(target)["build-dependencies"]), cfg, normal: false });
  }
  const { enabled, features: addedFeatures } = defaultEnabledDependencies(table(toml.features));
  const linked: ResolvedCrate["linked"] = { paths: [], named: [], cfg: new Map() };
  // Each linked dependency's condition, null when some table names it for every target.
  const conditions = new Map<string, Cfg | null>();
  const link = (list: string[], id: string, cfg: Cfg | undefined) => {
    if (!list.includes(id)) list.push(id);
    const known = conditions.get(id);
    conditions.set(id, known === null ? null : (known === undefined ? cfg : eitherCfg(known, cfg)) ?? null);
  };
  let rexc: RexcDependency | undefined;
  const namedDependencies: string[] = [];
  const pathDependencies: string[] = [];
  const workspace = enclosingWorkspace(dir);
  const entries = dependencies.flatMap(({ group, cfg, normal }) => Object.entries(group).map(([key, value]) => ({ key, value, cfg, normal })));
  for (const { key, value, cfg, normal: isNormal } of entries) {
    let spec = typeof value === "string" ? { version: value } : table(value);
    let base = dir;
    const features = [...strings(spec.features), ...(addedFeatures.get(key) ?? [])];
    if (spec.workspace === true && workspace) {
      const inherited = workspace.dependencies[key];
      spec = { ...(typeof inherited === "string" ? { version: inherited } : table(inherited)), ...spec };
      features.push(...strings(table(inherited).features));
      base = workspace.dir;
    }
    const name = typeof spec.package === "string" ? spec.package : key;
    const byName = typeof spec.path !== "string" && spec.git === undefined && spec.registry === undefined;
    // Flatcap packages are taken as features of one crate: each is a crate taken by path here.
    const path = typeof spec.path === "string" ? resolve(base, spec.path) : undefined;
    const paths = path === undefined ? [] : packagesTaken(path, features) ?? [path];
    if (isNormal && name !== REXC_PACKAGE && (spec.optional !== true || enabled.has(key))) {
      if (byName) link(linked.named, name, cfg);
      for (const taken of paths) link(linked.paths, taken, cfg);
    }
    if (name === REXC_PACKAGE) {
      rexc = {
        named: byName,
        path: typeof spec.path === "string" ? resolve(dir, spec.path) : undefined,
        features: strings(spec.features),
      };
    } else if (byName) {
      namedDependencies.push(name);
    } else {
      pathDependencies.push(...paths);
    }
  }
  for (const [id, cfg] of conditions) if (cfg !== null) linked.cfg.set(id, cfg);
  const lib = typeof libName === "string" ? libName : pkg.name.replaceAll("-", "_");
  return {
    dir,
    manifest,
    crateTypes,
    package: pkg.name,
    lib,
    rustPath: use ? `${use.name.replaceAll("-", "_")}::${lib}` : lib,
    use,
    libPath,
    rexc,
    namedDependencies,
    pathDependencies,
    linked,
    ...manifestModules(crateManifestPath(dir, toml, workspace)),
  };
}

/** The directory containing a crate's library entry file (e.g. `<dir>/src` by default, or `<dir>` for `[lib] path = "+.rs"`). */
export function crateSourceDir(crate: Pick<ResolvedCrate, "dir" | "libPath">): string {
  return dirname(join(crate.dir, crate.libPath));
}

const strings = (value: unknown): string[] => (Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : []);

/** The optional dependencies the `default` feature turns on, directly or through other features, and the features it
 * adds to dependencies. */
function defaultEnabledDependencies(features: Table): { enabled: Set<string>; features: Map<string, string[]> } {
  const enabled = new Set<string>();
  const added = new Map<string, string[]>();
  const seen = new Set<string>();
  const visit = (feature: string) => {
    if (seen.has(feature)) return;
    seen.add(feature);
    const entries = features[feature];
    if (!Array.isArray(entries)) {
      // A feature that is not declared is an optional dependency's implicit feature.
      if (feature !== "default") enabled.add(feature);
      return;
    }
    for (const entry of entries) {
      if (typeof entry !== "string") continue;
      if (entry.startsWith("dep:")) enabled.add(entry.slice(4));
      else if (entry.includes("/")) {
        const [dependency = "", on = ""] = entry.split("/");
        const name = dependency.replace(/\?$/, "");
        added.set(name, [...(added.get(name) ?? []), on]);
        // `name?/feature` only adds a feature when something else turns the dependency on.
        if (dependency && !dependency.endsWith("?")) enabled.add(dependency);
      } else visit(entry);
    }
  };
  visit("default");
  return { enabled, features: added };
}

interface ManifestModule {
  name: string;
  implementation?: string;
  kotlin?: string;
  swift?: string;
  platforms?: string[];
}

function manifestModules(
  path: string,
): Pick<
  ResolvedCrate,
  "rustModules" | "rustWebModules" | "kotlinModules" | "swiftModules" | "services" | "providers" | "starts"
> {
  const manifest = existsSync(path)
    ? (readJson(path) as {
        modules?: ManifestModule[];
        objects?: { name: string }[];
        services?: ManifestService[];
        providers?: ManifestProvider[];
        starts?: ManifestStart[];
      })
    : {};
  const modules = manifest.modules ?? [];
  const objects = manifest.objects ?? [];
  const on = (m: ManifestModule, platform: string) => m.implementation !== "rust" && (m.platforms ?? []).includes(platform);
  const rustModules = modules.filter((m) => m.implementation === "rust").map((m) => m.name);
  return {
    rustModules,
    rustWebModules: [...rustModules, ...objects.map((object) => object.name)],
    kotlinModules: modules.flatMap((m) => (on(m, "android") && m.kotlin ? [m.kotlin] : [])),
    swiftModules: modules.flatMap((m) => (on(m, "apple") && m.swift ? [m.swift] : [])),
    services: manifest.services ?? [],
    providers: manifest.providers ?? [],
    starts: manifest.starts ?? [],
  };
}
