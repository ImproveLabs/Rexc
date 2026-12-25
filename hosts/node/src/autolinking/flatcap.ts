// Flatcap's shared crate (docs/AUTOLINKING.md, "Flatcap packages"): a repository whose Rust packages are the modules of
// one generated crate. A package has no Cargo.toml: its package.json has Cargo's tables in its `cargo` field. Here it
// gets the Cargo.toml it would have as a crate, so the rest of autolinking knows of crates only.
import { existsSync, readFileSync } from "node:fs";
import { basename, dirname, join, relative, resolve } from "node:path";
import { parse } from "smol-toml";
import { ConfigError, readJson } from "./config.ts";

export type Table = Record<string, unknown>;
export const table = (value: unknown): Table => (value && typeof value === "object" ? (value as Table) : {});

/** The folder, beside the shared crate's own files, of the crate that crates outside depend on: each package is a
 * feature of it. */
const APPS = "-apps";

/** How a crate outside the packages' folder depends on a package. */
export interface PackageUse {
  /** The shared crate's name, which is the dependency's key, and `<name>::<module>` the package in Rust paths. */
  name: string;
  /** The crate to depend on, and its folder. */
  package: string;
  dir: string;
  /** Its features that turn the package on, with the package's default features if it has any. */
  features: string[];
}

interface Listed {
  module: string;
  dir: string;
  /** What `[package.metadata]` is in a crate. */
  metadata: Table;
}

interface SharedCrate {
  name: string;
  packages: { byName: Map<string, Listed>; byModule: Map<string, Listed>; byDir: Map<string, Listed> };
  apps: { dir: string; package: string; features: Table };
}

const sharedCrates = new Map<string, SharedCrate | undefined>();

export function clearSharedCrates(): void {
  sharedCrates.clear();
}

function readToml(manifest: string): Table {
  try {
    return parse(readFileSync(manifest, "utf8")) as Table;
  } catch (error) {
    throw new ConfigError(`${manifest}: ${(error as Error).message}`);
  }
}

/** The shared crate in `dir`, if the crate there is one. */
function sharedCrateIn(dir: string): SharedCrate | undefined {
  const manifest = join(dir, "Cargo.toml");
  if (sharedCrates.has(manifest)) return sharedCrates.get(manifest);
  const read = (): SharedCrate | undefined => {
    if (!existsSync(manifest) || !readFileSync(manifest, "utf8").includes("[package.metadata.flatcap")) return undefined;
    const pkg = table(readToml(manifest).package);
    const packages: SharedCrate["packages"] = { byName: new Map(), byModule: new Map(), byDir: new Map() };
    for (const [module, value] of Object.entries(table(table(pkg.metadata).flatcap))) {
      const { name, path, metadata } = table(value);
      if (typeof name !== "string" || typeof path !== "string") {
        throw new ConfigError(
          `${manifest}: [package.metadata.flatcap] does not say the name and path of ${module}: generate it with a Flatcap that writes both for every package (newer than 0.9.0)`,
        );
      }
      const listed = { module, dir: resolve(dir, path), metadata: table(metadata) };
      packages.byName.set(name, listed);
      packages.byModule.set(module, listed);
      packages.byDir.set(listed.dir, listed);
    }
    const appsManifest = join(dir, APPS, "Cargo.toml");
    const apps = existsSync(appsManifest) ? readToml(appsManifest) : {};
    const name = String(pkg.name);
    return {
      name,
      packages,
      apps: { dir: join(dir, APPS), package: String(table(apps.package).name ?? `${name}${APPS}`), features: table(apps.features) },
    };
  };
  const shared = read();
  sharedCrates.set(manifest, shared);
  return shared;
}

/** The package in `dir`, which has no Cargo.toml of its own, and the crate it is a module of. */
function packageAt(dir: string): { shared: SharedCrate; listed: Listed } | undefined {
  const at = resolve(dir);
  if (existsSync(join(at, "Cargo.toml")) || !existsSync(join(at, "package.json"))) return undefined;
  for (let above = dirname(at); ; above = dirname(above)) {
    if (existsSync(join(above, "Cargo.toml"))) {
      const shared = sharedCrateIn(above);
      const listed = shared?.packages.byDir.get(at);
      return shared && listed && { shared, listed };
    }
    if (dirname(above) === above) return undefined;
  }
}

/** The manifest of the package in `dir`; `undefined` when it is not the folder of a package. */
export function packageManifestPath(dir: string): string | undefined {
  return packageAt(dir) && join(dir, "package.json");
}

/** The packages that the crate in `dir` has as its modules, by folder; none when it is an ordinary crate. */
export function packagesIn(dir: string): string[] {
  return [...(sharedCrateIn(resolve(dir))?.packages.byDir.keys() ?? [])];
}

/** The shared crate whose packages the crate at `dir` gives to crates outside their folder, if that is what it is. */
const sharedCrateFor = (dir: string) => (basename(dir) === APPS ? sharedCrateIn(dirname(dir)) : undefined);

/** Whether crates outside the packages' folder take packages from the crate at `dir`. */
export const givesPackages = (dir: string): boolean => sharedCrateFor(dir) !== undefined;

/** The folders of the packages that `features` turn on in the crate at `dir`, when that is the one crates outside the
 * packages' folder depend on; `undefined` for any other crate. */
export function packagesTaken(dir: string, features: Iterable<string>): string[] | undefined {
  const shared = sharedCrateFor(dir);
  if (!shared) return undefined;
  const modules = [...features].map((feature) => feature.replace(/\+default$/, ""));
  return [...new Set(modules)].flatMap((module) => shared.packages.byModule.get(module)?.dir ?? []);
}

/** Whether a dependency on a shared crate's packages, as a link crate has it, no longer fits the packages there are. */
export function isPackageUseStale(dir: string, features: string[]): boolean {
  const shared = sharedCrateFor(dir);
  if (!shared) return false;
  const now = features.filter((name) => shared.packages.byModule.has(name) && name in shared.apps.features);
  const wanted = new Set(now.flatMap((module) => featuresOf(shared, module)));
  return wanted.size !== features.length || !features.every((feature) => wanted.has(feature));
}

function featuresOf(shared: SharedCrate, module: string): string[] {
  const defaults = `${module}+default`;
  return defaults in shared.apps.features ? [module, defaults] : [module];
}

/** The name Flatcap gives the module of a package that was the crate `name`. */
export const moduleName = (name: string) => name.replaceAll("-", "_").replace(/_+/g, "_");

/** The manifest of the package in `dir` as the Cargo.toml of a crate named as its module, and how another crate
 * depends on it; `undefined` when `dir` is not the folder of a package. */
export function readPackageManifest(dir: string): { toml: Table; use: PackageUse } | undefined {
  const found = packageAt(dir);
  if (!found) return undefined;
  const { shared, listed: { module, metadata } } = found;
  const cargo = table(table(readJson(join(dir, "package.json"))).cargo);
  const taken = new Set<string>();
  // Another package is a crate taken by path, named as its module.
  const dependencies = (value: unknown): Table =>
    Object.fromEntries(
      Object.entries(table(value)).map(([name, spec]) => {
        const options = typeof spec === "string" ? { version: spec } : table(spec);
        const listed = shared.packages.byName.get(name);
        if (listed) {
          taken.add(listed.module);
          return [listed.module, { optional: options.optional, path: listed.dir }];
        }
        return [name, options.version === "catalog:" ? { ...options, workspace: true } : options];
      }),
    );
  const tables = (value: Table): Table => ({
    dependencies: dependencies(value.dependencies),
    "build-dependencies": dependencies(value["build-dependencies"]),
  });
  const own = tables(cargo);
  const target = Object.fromEntries(Object.entries(table(cargo.target)).map(([cfg, value]) => [cfg, tables(table(value))]));
  // A feature names a package by its package name or by the crate name it had.
  const dependency = (name: string) => {
    const known = shared.packages.byName.get(name)?.module ?? moduleName(name);
    return taken.has(known) ? known : name;
  };
  const feature = (entry: unknown): unknown => {
    if (typeof entry !== "string") return entry;
    const [, dep = "", name = "", rest = ""] = /^(dep:)?((?:@[^/]*\/)?[^/?]*)(.*)$/.exec(entry) ?? [];
    return `${dep}${dependency(name)}${rest}`;
  };
  const features = Object.entries(table(cargo.features)).map(([name, entries]) => [name, Array.isArray(entries) ? entries.map(feature) : entries]);
  return {
    toml: { package: { name: module, metadata }, lib: { path: "+.rs" }, ...own, target, features: Object.fromEntries(features) },
    use: { name: shared.name, package: shared.apps.package, dir: shared.apps.dir, features: featuresOf(shared, module) },
  };
}

/** What is wrong with a crate's folder that has no Cargo.toml and is not a package's. */
export function missingManifest(dir: string): string {
  const manifest = join(dir, "package.json");
  const isPackage = existsSync(manifest) && "cargo" in table(readJson(manifest));
  return isPackage
    ? `${manifest}: no crate above the package lists it in [package.metadata.flatcap]: run flatcap generate`
    : `${join(dir, "Cargo.toml")}: no Cargo.toml`;
}

/** The error for a package where Cargo has to build a library. */
export function notAnOwnCrate(key: string, dir: string, projectRoot: string): ConfigError {
  return new ConfigError(
    `${key}: ${relative(projectRoot, dir)} is a Flatcap package, a module of a crate: Cargo builds a library only for a crate of its own, outside the packages' folder`,
  );
}
