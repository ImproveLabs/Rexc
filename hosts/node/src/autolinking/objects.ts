// Where a Rexc object is defined. The crate whose rexc.json lists an object is the one whose module declaration returns
// it, which may import the type from another crate (a Watch type next to the listener it wraps). The link names the
// object at the crate that defines it, so no crate has to re-export another's type.
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { crateSourceDir, findCrateManifest, readCrate, type ResolvedCrate } from "./crate.ts";
import { moduleName } from "./flatcap.ts";

const NOT_CRATES = new Set(["crate", "self", "super", "std", "core", "alloc"]);
const ROOT_SKIP_DIRS = new Set([
  "node_modules",
  "target",
  "generated",
  "__tests__",
  "tests",
  "benches",
  "examples",
  "android",
  "ios",
  "apple",
  ".git",
  ".rexc",
]);

function sources(dir: string, rootDir?: string): string[] {
  if (!existsSync(dir)) return [];
  const atRoot = rootDir !== undefined && resolve(dir) === rootDir;
  return readdirSync(dir).flatMap((entry) => {
    const path = join(dir, entry);
    if (statSync(path).isDirectory()) {
      if (atRoot && ROOT_SKIP_DIRS.has(entry)) return [];
      if (rootDir !== undefined && findCrateManifest(path) !== undefined) return [];
      return sources(path, rootDir);
    }
    if (atRoot && entry === "build.rs") return [];
    return path.endsWith(".rs") ? [readFileSync(path, "utf8")] : [];
  });
}

/** The paths a `use` tree imports, as arrays of segments (`a::{b, c::D as E}` is `[a b]` and `[a c D]`). */
function flatten(tree: string): string[][] {
  const text = tree.trim();
  const brace = text.indexOf("{");
  if (brace < 0) {
    return [
      text
        .replace(/\s+as\s+\w+$/, "")
        .split("::")
        .map((s) => s.trim())
        .filter(Boolean),
    ];
  }
  const prefix = text
    .slice(0, brace)
    .split("::")
    .map((s) => s.trim())
    .filter(Boolean);
  const inner = text.slice(brace + 1, text.lastIndexOf("}"));
  const parts: string[] = [];
  let depth = 0;
  let current = "";
  for (const ch of inner) {
    if (ch === "{") depth++;
    if (ch === "}") depth--;
    if (ch === "," && depth === 0) {
      parts.push(current);
      current = "";
    } else {
      current += ch;
    }
  }
  parts.push(current);
  return parts.filter((p) => p.trim()).flatMap((part) => flatten(part).map((path) => [...prefix, ...path]));
}

const sourcesCache = new Map<string, string[]>();

function cachedSources(srcDir: string, rootDir?: string): string[] {
  const key = `${srcDir}\0${rootDir ?? ""}`;
  let cached = sourcesCache.get(key);
  if (!cached) {
    cached = sources(srcDir, rootDir);
    sourcesCache.set(key, cached);
  }
  return cached;
}

/** What a `use` path in `declaring` calls the crate it starts from, in the terms of `dependency`. A Flatcap package is
 * named after what leads to it: `super` or `crate` in another package, and the shared crate's name elsewhere. */
function crateNamed(path: string[], declaring: ResolvedCrate, dependency: ResolvedCrate): string | undefined {
  if (!dependency.use) return NOT_CRATES.has(path[0] ?? "") ? undefined : path[0];
  const leads = declaring.use ? ["crate", "self", "super"] : [dependency.rustPath.split("::")[0]];
  return moduleName(path.find((segment) => !leads.includes(segment)) ?? "");
}

/** The crate that defines `name`, when `declaring` imports it from another path dependency; otherwise `undefined`
 * (the declaring crate defines it, and names it at its root). */
export function definingCrate(declaring: ResolvedCrate, name: string): ResolvedCrate | undefined {
  const sourceDir = crateSourceDir(declaring);
  const rootDir = resolve(sourceDir) === resolve(declaring.dir) ? resolve(declaring.dir) : undefined;
  const files = cachedSources(sourceDir, rootDir);
  if (files.some((text) => new RegExp(`\\b(struct|enum)\\s+${name}\\b`).test(text))) return undefined;
  for (const text of files) {
    for (const match of text.matchAll(/\buse\s+([^;]+);/g)) {
      for (const path of flatten(match[1] ?? "")) {
        if (path.length < 2 || path[path.length - 1] !== name) continue;
        for (const dir of declaring.pathDependencies) {
          if (findCrateManifest(dir) === undefined) continue;
          const dependency = readCrate(dir);
          if (dependency.lib === crateNamed(path, declaring, dependency)) return dependency;
        }
      }
    }
  }
  return undefined;
}
