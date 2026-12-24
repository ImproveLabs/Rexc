// What the link crate's `start()` does besides registering modules (SERVICES.md 3 and 4): install each service's
// provider, then run the start hooks, a crate's after those of the crates it depends on. The crates it reaches are
// the linked ones and every crate in their dependency closure that declares or provides a service or has a start
// hook, so a crate nothing lists by name still has its provider installed and its hooks run. A service with no
// provider, or with two, is an error here, when `rexc` writes the link crate, naming the service and the crates.
import { dirname, join, relative } from "node:path";
import { bothCfg, type Cfg, cfgMayHold, eitherCfg, formatCfg } from "./cfg.ts";
import { workspaceRexcCrates } from "./codegen-crates.ts";
import {
  findCrateManifest,
  type LinkedPlatform,
  type ManifestProvider,
  type ManifestService,
  type ManifestStart,
  readCrate,
  isRexcCrate,
  type ResolvedCrate,
} from "./crate.ts";

/** An error in what the app links, with its `rexc explain` code. */
export class LinkError extends Error {
  override name = "LinkError";
  readonly code: string;
  constructor(code: string, message: string) {
    super(`error[${code}]: ${message}`);
    this.code = code;
  }
}

export const LINKED_PLATFORMS: readonly LinkedPlatform[] = ["android", "apple", "web"];

interface Service extends ManifestService {
  crate: ResolvedCrate;
  /** `<lib>::<Trait>`, as providers name it. */
  path: string;
}

interface Provider extends ManifestProvider {
  crate: ResolvedCrate;
  /** The service as `<lib>::<Trait>`, with `crate` resolved to the provider's own crate. */
  servicePath: string;
}

export interface LinkedExtra {
  crate: ResolvedCrate;
  /** The condition the linked crates take it under, when only `[target.'cfg(…)'.dependencies]` tables lead to it:
   * the link crate depends on it under the same cfg. */
  cfg?: Cfg;
}

export interface Linked {
  /** The crates the link crate depends on beyond the modules and `link.crates`: those of their closure with any of
   * the three. */
  extra: LinkedExtra[];
  /** `run()`'s lines that install the providers, before anything else. */
  installs: string;
  /** `run()`'s lines that call the start hooks, after the modules are registered. */
  hooks: string;
  /** Whether those lines name `::rexc`, which the link crate then depends on. */
  needsRexc: boolean;
  /** Problems reported as warnings rather than errors (`strict: false`). */
  warnings: string[];
}

export interface LinkedOptions {
  projectRoot: string;
  /** The platforms whose providers are checked: Android and Apple for the app's library, the web for wasm. */
  platforms: readonly LinkedPlatform[];
  /** Errors for a missing or duplicate provider; `false` makes them warnings (a test library, the Node add-on). */
  strict: boolean;
}

/**
 * The services, providers and start hooks of `roots` (the linked crates) and of the crates their dependencies reach,
 * checked, with the lines `run()` gets. `byPackage` holds the module crates, which others take by package name.
 */
export function linked(roots: ResolvedCrate[], byPackage: Map<string, ResolvedCrate>, options: LinkedOptions): Linked {
  const graph = dependencyGraph(roots, byPackage);
  const rootDirs = new Set(roots.map((c) => c.dir));
  const crates = [...graph.crates.values()].filter(
    (c) => rootDirs.has(c.dir) || c.services.length > 0 || c.providers.length > 0 || c.starts.length > 0,
  );
  const extra = crates
    .filter((c) => !rootDirs.has(c.dir))
    .sort((a, b) => a.package.localeCompare(b.package))
    .map((crate) => ({ crate, cfg: graph.cfg.get(crate.dir) }));
  // A crate taken only under a target cfg: on a platform where that cfg never holds it is not built, so it needs no
  // provider there and installs or starts nothing; elsewhere its lines carry the cfg.
  const builtOn = (crate: ResolvedCrate, platform: LinkedPlatform) => cfgMayHold(graph.cfg.get(crate.dir), platform);
  const at = (crate: ResolvedCrate, source: string) => relative(options.projectRoot, join(crate.dir, source)) || source;

  const services = new Map<string, Service>();
  for (const crate of crates) {
    for (const service of crate.services) {
      services.set(`${crate.lib}::${service.name}`, { ...service, crate, path: `${crate.lib}::${service.name}` });
    }
  }
  const providers = crates.flatMap((crate) => crate.providers.map((provider) => resolveProvider(crate, provider)));
  const warnings: string[] = [];
  const report = (error: LinkError) => {
    if (options.strict) throw error;
    warnings.push(error.message.replace(/^error/, "warning"));
  };

  for (const provider of providers) {
    if (services.has(provider.servicePath)) continue;
    const [expected] = provider.servicePath.split("::");
    const known = crates.find((c) => c.lib === expected);
    report(
      new LinkError(
        "REXC0506",
        `${provider.crate.lib}::${provider.type} (${at(provider.crate, provider.source)}) provides ${provider.servicePath}, ` +
          `which no linked crate declares\n  = help: ${
            known
              ? `crate ${known.package} declares no #[rexc::service] ${provider.servicePath.split("::").pop()}: run rexc generate there, or fix the trait's path`
              : `expected #[rexc::service] in a crate named ${expected}: link it (a dependency of a linked crate, or link.crates), or import the trait by name or write its path`
          }`,
      ),
    );
  }

  const installs: string[] = [];
  for (const service of [...services.values()].sort((a, b) => a.path.localeCompare(b.path))) {
    const own = providers.filter((p) => p.servicePath === service.path);
    for (const platform of options.platforms.filter((p) => service.platforms.includes(p) && builtOn(service.crate, p))) {
      const here = own.filter((p) => p.platforms.includes(platform));
      if (here.length === 0 && !service.optional) {
        report(
          new LinkError(
            "REXC0504",
            `service ${service.path} (${at(service.crate, service.source)}) has no provider on ${platform} among the linked crates ` +
              `(${crates.map((c) => c.package).join(", ")})\n  = help: ${missingProviderHelp(service, options.projectRoot, graph.crates)}`,
          ),
        );
      } else if (here.length > 1) {
        report(
          new LinkError(
            "REXC0505",
            `service ${service.path} has ${here.length} providers on ${platform}: ${here
              .map((p) => `${p.crate.lib}::${p.type} (${at(p.crate, p.source)})`)
              .join(" and ")}\n  = help: keep one provider per service, or limit each to its platforms with #[rexc::provide(android)]`,
          ),
        );
      }
    }
    for (const provider of own) {
      const platforms = LINKED_PLATFORMS.filter(
        (p) => provider.platforms.includes(p) && service.platforms.includes(p) && builtOn(provider.crate, p) && builtOn(service.crate, p),
      );
      if (platforms.length === 0) continue;
      const cfg = bothCfg(graph.cfg.get(service.crate.dir), graph.cfg.get(provider.crate.dir));
      const line = `ok &= ::rexc::services::install::<dyn ${service.crate.rustPath}::${service.name}>(::std::boxed::Box::leak(
        ::std::boxed::Box::<${provider.crate.rustPath}::${provider.type}>::default(),
    ));`;
      installs.push(`    // ${service.path} <- ${provider.crate.lib}::${provider.type}\n${gate(platforms, line, cfg)}`);
    }
  }

  const ordered = startOrder(crates.filter((c) => c.starts.length > 0), graph.closures);
  const starts = ordered.flatMap((crate) =>
    crate.starts
      .map((start) => ({ crate, start: { ...start, platforms: start.platforms.filter((p) => builtOn(crate, p)) } }))
      .filter(({ start }) => start.platforms.length > 0),
  );
  const anyHost = starts.some(({ start }) => start.host);
  const hooks = starts.map(({ crate, start }) => {
    const call = `${crate.rustPath}::${start.name}();`;
    const line = gate(
      LINKED_PLATFORMS.filter((p) => start.platforms.includes(p)),
      start.host ? `if host { ${call} }` : call,
      graph.cfg.get(crate.dir),
    );
    return `    // ${start.host ? "#[rexc::start(host)] " : ""}${at(crate, start.source)}\n${line}`;
  });
  return {
    extra,
    installs: installs.map((line) => `${line}\n`).join(""),
    hooks: `${anyHost ? "    #[allow(unused_variables)]\n    let host = ::rexc::has_host();\n" : ""}${hooks.map((line) => `${line}\n`).join("")}`,
    needsRexc:
      installs.length > 0 || anyHost || starts.some(({ start }) => LINKED_PLATFORMS.some((p) => !start.platforms.includes(p))),
    warnings,
  };
}

/** A statement on the platforms named: inside `rexc`'s platform macros unless it is on every one, and under `cfg`
 * when it names a crate the link crate takes under one. */
function gate(platforms: readonly LinkedPlatform[], line: string, cfg?: Cfg): string {
  const statement = cfg === undefined ? line : `#[cfg(${formatCfg(cfg)})] { ${line} }`;
  if (LINKED_PLATFORMS.every((p) => platforms.includes(p))) return `    ${statement}`;
  return platforms.map((p) => `    ::rexc::on_${p}! { ${statement} }`).join("\n");
}

function resolveProvider(crate: ResolvedCrate, provider: ManifestProvider): Provider {
  const [first, ...rest] = provider.service.split("::");
  const servicePath = first === "crate" ? [crate.lib, ...rest].join("::") : provider.service;
  return { ...provider, crate, servicePath };
}

/** Where a missing provider could come from: a workspace crate the app does not link that has one. */
function missingProviderHelp(service: Service, projectRoot: string, linked: Map<string, ResolvedCrate>): string {
  const fallback = `provide it with #[rexc::provide] in a linked crate, or declare it #[rexc::service(optional)]`;
  let manifests: string[];
  try {
    manifests = workspaceRexcCrates(projectRoot);
  } catch {
    return fallback;
  }
  for (const manifest of manifests) {
    const dir = dirname(manifest);
    if (linked.has(dir)) continue;
    const crate = readCrate(dir);
    const provider = crate.providers.map((p) => resolveProvider(crate, p)).find((p) => p.servicePath === service.path);
    if (provider) {
      return `${crate.package} (${relative(projectRoot, dir)}) provides it with ${crate.lib}::${provider.type}, but the app does not link it: add "${relative(projectRoot, dir)}" to link.crates`;
    }
  }
  return fallback;
}

interface Graph {
  /** Every crate reached, by directory. */
  crates: Map<string, ResolvedCrate>;
  /** The directories each crate depends on, directly or not. */
  closures: Map<string, Set<string>>;
  /** The condition the roots reach a crate under, by directory, for a crate every path to which passes through a
   * `[target.'cfg(…)'.dependencies]` table; the roots and every other crate are reached on every target. */
  cfg: Map<string, Cfg>;
}

/** The crates `roots` link, following their linked dependencies by path and by name (module crates, by package). */
function dependencyGraph(roots: ResolvedCrate[], byPackage: Map<string, ResolvedCrate>): Graph {
  const crates = new Map<string, ResolvedCrate>();
  const closures = new Map<string, Set<string>>();
  const edges = new Map<string, { crate: ResolvedCrate; cfg?: Cfg }[]>();
  const direct = (crate: ResolvedCrate): ResolvedCrate[] => {
    const list = [
      ...crate.linked.paths
        .filter((dir) => findCrateManifest(dir) !== undefined)
        .map((dir) => ({ crate: crates.get(dir) ?? readCrate(dir), cfg: crate.linked.cfg.get(dir) })),
      ...crate.linked.named
        .filter((name) => !isRexcCrate(name))
        .flatMap((name) => {
          const dependency = byPackage.get(name);
          return dependency ? [{ crate: dependency, cfg: crate.linked.cfg.get(name) }] : [];
        }),
    ];
    edges.set(crate.dir, list);
    return list.map((edge) => edge.crate);
  };
  const visit = (crate: ResolvedCrate): Set<string> => {
    const known = closures.get(crate.dir);
    if (known) return known;
    crates.set(crate.dir, crate);
    const closure = new Set<string>();
    // Cargo forbids cycles; this placeholder only stops a malformed graph from recursing forever.
    closures.set(crate.dir, closure);
    for (const dependency of direct(crate)) {
      closure.add(dependency.dir);
      for (const dir of visit(dependency)) closure.add(dir);
    }
    return closure;
  };
  roots.forEach(visit);
  // Each crate's condition is any of its dependents' conditions joined with the edge's: walk dependents first.
  const reached = new Map<string, Cfg | null>(roots.map((root) => [root.dir, null]));
  for (const crate of startOrder([...crates.values()], closures).reverse()) {
    const own = reached.get(crate.dir);
    if (own === undefined) continue;
    for (const edge of edges.get(crate.dir) ?? []) {
      const cfg = bothCfg(own ?? undefined, edge.cfg);
      const known = reached.get(edge.crate.dir);
      reached.set(edge.crate.dir, (known === undefined ? cfg : eitherCfg(known ?? undefined, cfg)) ?? null);
    }
  }
  const cfg = new Map<string, Cfg>();
  for (const [dir, condition] of reached) if (condition !== null) cfg.set(dir, condition);
  return { crates, closures, cfg };
}

/** The crates in an order where each comes after those it depends on; otherwise by library name. */
function startOrder(crates: ResolvedCrate[], closures: Map<string, Set<string>>): ResolvedCrate[] {
  const left = [...crates].sort((a, b) => a.lib.localeCompare(b.lib));
  const order: ResolvedCrate[] = [];
  while (left.length > 0) {
    const next = left.findIndex((crate) => !left.some((other) => other !== crate && closures.get(crate.dir)?.has(other.dir)));
    order.push(...left.splice(next === -1 ? 0 : next, 1));
  }
  return order;
}
