// Rust modules on Bun and Node: opens a link crate built with `rexc rust build --platform node` (the `node` feature of
// the `rexc` crate: rexc_js.h over Node-API) and installs its modules in `globalThis.expo.modules`, where every generated
// `<Module>.gen.ts` looks them up, as it does on Hermes. Runs unchanged on Bun and on Node.

import { existsSync, realpathSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

/** What the add-on's scope holds: pending calls, held listeners, live object wrappers, listener errors reported. */
export interface RexcRustStats {
  pending: number;
  listeners: number;
  objects: number;
  reports: number;
}

interface RustDirectMember {
  name: string;
  entry: bigint;
  args: string[];
  ret: string;
}

interface RustHost {
  stats(): RexcRustStats;
  onListenerError(reporter: ((error: unknown) => void) | undefined): void;
  directMembers?: Record<string, RustDirectMember[]>;
}

type BunFFI = {
  linkSymbols(symbols: Record<string, { ptr: number; args: unknown[]; returns: unknown }>): {
    symbols: Record<string, (...args: unknown[]) => unknown>;
  };
  FFIType: Record<string, unknown>;
};

let bunFFI: BunFFI | null | undefined;
function getBunFFI(): BunFFI | null {
  if (bunFFI !== undefined) return bunFFI;
  if (typeof (globalThis as { Bun?: unknown }).Bun === "undefined") {
    bunFFI = null;
    return null;
  }
  try {
    bunFFI = createRequire(import.meta.url)("bun:ffi") as BunFFI;
  } catch {
    bunFFI = null;
  }
  return bunFFI;
}

function mapFFIType(FFIType: Record<string, unknown>, name: string): unknown | undefined {
  switch (name) {
    case "bool": return FFIType.bool;
    case "i8": return FFIType.i8;
    case "i16": return FFIType.i16;
    case "i32": return FFIType.i32;
    case "i64": return FFIType.i64;
    case "u8": return FFIType.u8;
    case "u16": return FFIType.u16;
    case "u32": return FFIType.u32;
    case "u64": return FFIType.u64;
    case "f32": return FFIType.f32;
    case "f64": return FFIType.f64;
    case "void": return FFIType.void;
    default: return undefined;
  }
}

function makeArgValidator(kind: string): (v: unknown) => boolean {
  switch (kind) {
    case "bool": return (v) => typeof v === "boolean";
    case "f32":
    case "f64": return (v) => typeof v === "number";
    case "i8": return (v) => typeof v === "number" && Number.isInteger(v) && v >= -128 && v <= 127;
    case "i16": return (v) => typeof v === "number" && Number.isInteger(v) && v >= -32768 && v <= 32767;
    case "i32": return (v) => typeof v === "number" && Number.isInteger(v) && v >= -2147483648 && v <= 2147483647;
    case "u8": return (v) => typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= 255;
    case "u16": return (v) => typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= 65535;
    case "u32": return (v) => typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= 4294967295;
    case "i64":
    case "u64": return (v) => typeof v === "bigint";
    default: return () => false;
  }
}

function installRustDirectMembers(modules: Record<string, Record<string, unknown>>, host: RustHost): void {
  const byModule = host.directMembers;
  if (!byModule) return;
  const ffi = getBunFFI();
  if (!ffi) return;
  for (const [moduleName, directs] of Object.entries(byModule)) {
    const mod = modules[moduleName];
    if (!mod || directs.length === 0) continue;
    const defs: Record<string, { ptr: number; args: unknown[]; returns: unknown }> = {};
    const valid: RustDirectMember[] = [];
    for (const dm of directs) {
      const prop = Object.getOwnPropertyDescriptor(mod, dm.name);
      if (!prop || !prop.configurable || typeof prop.value !== "function") continue;
      const args: unknown[] = [];
      let ok = true;
      for (const a of dm.args) {
        const mapped = mapFFIType(ffi.FFIType, a);
        if (mapped === undefined) { ok = false; break; }
        args.push(mapped);
      }
      const ret = mapFFIType(ffi.FFIType, dm.ret);
      if (!ok || ret === undefined) continue;
      defs[dm.name] = { ptr: Number(dm.entry), args, returns: ret };
      valid.push(dm);
    }
    if (valid.length === 0) continue;
    const { symbols } = ffi.linkSymbols(defs);
    for (const dm of valid) {
      const fn = symbols[dm.name]!;
      const fallback = mod[dm.name] as Function;
      const arity = dm.args.length;
      const checks = dm.args.map(makeArgValidator);
      let wrapper: Function;
      if (arity === 0) {
        wrapper = function (this: object) {
          if (arguments.length !== 0) return fallback.apply(this, arguments);
          return fn();
        };
      } else if (arity === 1) {
        const c0 = checks[0]!;
        wrapper = function (this: object, a0: unknown) {
          if (arguments.length !== 1 || !c0(a0)) return fallback.apply(this, arguments);
          return fn(a0);
        };
      } else if (arity === 2) {
        const c0 = checks[0]!, c1 = checks[1]!;
        wrapper = function (this: object, a0: unknown, a1: unknown) {
          if (arguments.length !== 2 || !c0(a0) || !c1(a1)) return fallback.apply(this, arguments);
          return fn(a0, a1);
        };
      } else {
        wrapper = function (this: object) {
          if (arguments.length !== arity) return fallback.apply(this, arguments);
          const callArgs: unknown[] = new Array(arity);
          for (let i = 0; i < arity; i++) {
            const v = arguments[i];
            if (!checks[i]!(v)) return fallback.apply(this, arguments);
            callArgs[i] = v;
          }
          return fn.apply(null, callArgs);
        };
      }
      Object.defineProperty(mod, dm.name, { value: wrapper, writable: true, enumerable: true, configurable: true });
    }
  }
}

export interface RexcRustLibrary {
  /** The library file, resolved. */
  readonly path: string;
  /** The module objects by their JavaScript name, as Hermes sees them in `expo.modules`. */
  readonly modules: Readonly<Record<string, Record<string, unknown>>>;
  /** One module, typed by the generated declarations. Throws for a name the library lacks. */
  module<T = Record<string, unknown>>(name: string): T;
  stats(): RexcRustStats;
  /**
   * Receive exceptions thrown by JavaScript listeners that Rust calls. Without a reporter they are uncaught, as an
   * exception from an EventEmitter listener is. Pass undefined to remove it.
   */
  onListenerError(reporter: ((error: unknown) => void) | undefined): void;
}

export interface LoadRustOptions {
  /** Install the modules in `globalThis.expo.modules` for the generated `<Module>.gen.ts`. Default true. */
  global?: boolean;
}

type ExpoGlobal = { expo?: { modules?: Record<string, unknown> } };

const libraries = new Map<string, RexcRustLibrary>();

function toPath(location: string | URL): string {
  return location instanceof URL || location.startsWith("file:") ? fileURLToPath(location) : location;
}

/**
 * Open a Rexc link library built for Bun and Node and make its Rust modules callable. Call a generated
 * `<Module>.gen.ts` only after this returns: it looks in `globalThis.expo.modules` at its first use.
 */
export function loadRexcRustLibrary(library: string | URL, options: LoadRustOptions = {}): RexcRustLibrary {
  let path = toPath(library);
  try {
    path = realpathSync(path);
  } catch {
    throw Object.assign(new Error(`rexc-node: no library at ${path}; build it with \`rexc rust build --platform node\``), {
      code: "ERR_REXC_NO_LIBRARY",
    });
  }
  const cached = libraries.get(path);
  if (cached) {
    if (options.global !== false) install(cached);
    return cached;
  }
  const addon = { exports: {} as Record<string, unknown> };
  process.dlopen(addon, path);
  const { __rexcHost, ...exported } = addon.exports;
  if (!__rexcHost) {
    throw Object.assign(new Error(`rexc-node: ${path} is not a Rexc Rust library (no __rexcHost export)`), {
      code: "ERR_REXC_NOT_RUST",
    });
  }
  const host = __rexcHost as RustHost;
  const rawModules = exported as Record<string, Record<string, unknown>>;
  installRustDirectMembers(rawModules, host);
  const modules = Object.freeze(rawModules);
  const loaded: RexcRustLibrary = {
    path,
    modules,
    module<T>(name: string): T {
      const found = modules[name];
      if (!found) throw Object.assign(new Error(`rexc-node: ${path} has no module ${name}`), { code: "ERR_REXC_NO_MODULE" });
      return found as T;
    },
    stats: () => host.stats(),
    onListenerError: (reporter) => host.onListenerError(reporter),
  };
  libraries.set(path, loaded);
  if (options.global !== false) install(loaded);
  return loaded;
}

/** Two libraries may not install modules of the same name. */
function install(library: RexcRustLibrary): void {
  const global = globalThis as ExpoGlobal;
  const expo = (global.expo ??= {});
  const modules = (expo.modules ??= {});
  for (const [name, module] of Object.entries(library.modules)) {
    const existing = modules[name];
    if (existing !== undefined && existing !== module) {
      throw Object.assign(new Error(`rexc-node: another library already installed the module ${name}`), {
        code: "ERR_REXC_DUPLICATE",
      });
    }
    modules[name] = module;
  }
}

/** A module of any Rust library loaded so far, for `requireRexcModule`. */
export function loadedRustModule(name: string): Record<string, unknown> | undefined {
  for (const library of libraries.values()) {
    if (Object.hasOwn(library.modules, name)) return library.modules[name];
  }
  return undefined;
}

export interface EnsureRexcRustOptions extends LoadRustOptions {
  /** Explicit path to the built Node add-on. Defaults to `<projectRoot>/.rexc/node/rexc_node.node`. */
  library?: string | URL;
  /** Project directory (or directory to walk up from to locate `.rexc/node/rexc_node.node`). Defaults to `process.cwd()`. */
  project?: string;
  /** Warn instead of throwing when the add-on is missing. Default false. */
  optional?: boolean;
}

/** Find `<dir>/.rexc/node/rexc_node.node`, walking up parent directories from `start`. */
export function findRexcRustLibrary(start = process.cwd()): string | undefined {
  for (let dir = resolve(start); ; dir = dirname(dir)) {
    const candidate = join(dir, ".rexc", "node", "rexc_node.node");
    if (existsSync(candidate)) return candidate;
    if (dirname(dir) === dir) return undefined;
  }
}

function defaultLibraryPath(start: string): string {
  const found = findRexcRustLibrary(start);
  if (found) return found;
  for (let dir = resolve(start); ; dir = dirname(dir)) {
    if (existsSync(join(dir, "package.json"))) return join(dir, ".rexc", "node", "rexc_node.node");
    if (dirname(dir) === dir) return join(resolve(start), ".rexc", "node", "rexc_node.node");
  }
}

const warnedMissing = new Set<string>();

/**
 * Load the built Rust Node/Bun add-on (`.rexc/node/rexc_node.node`) into `globalThis.expo.modules` if not already
 * loaded. Safe to call repeatedly. Throws `ERR_REXC_NO_LIBRARY` when missing unless `optional: true`.
 */
export function ensureRexcRustLoaded(options: EnsureRexcRustOptions = {}): RexcRustLibrary | undefined {
  const library =
    options.library !== undefined ? toPath(options.library) : defaultLibraryPath(options.project ?? process.cwd());
  if (!existsSync(library)) {
    if (options.optional) {
      if (!warnedMissing.has(library)) {
        warnedMissing.add(library);
        console.warn(`Rust modules are not loaded: ${library} is missing. Build it with \`rexc rust build --platform node\`.`);
      }
      return undefined;
    }
    throw Object.assign(
      new Error(`rexc-node: no library at ${library}; build it with \`rexc rust build --platform node\``),
      { code: "ERR_REXC_NO_LIBRARY" },
    );
  }
  return loadRexcRustLibrary(library, { global: options.global });
}
