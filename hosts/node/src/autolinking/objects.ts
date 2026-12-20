// Where a Rexc object is defined. The crate whose rexc.json lists an object is the one whose module declaration returns
// it, which may import the type from another crate (a Watch type next to the listener it wraps). The link names the
// object at the crate that defines it, so no crate has to re-export another's type.
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { readCrate, type ResolvedCrate } from "./crate.ts";

const NOT_CRATES = new Set(["crate", "self", "super", "std", "core", "alloc"]);

function sources(dir: string): string[] {
  if (!existsSync(dir)) return [];
  return readdirSync(dir).flatMap((entry) => {
    const path = join(dir, entry);
    if (statSync(path).isDirectory()) return sources(path);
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

function cachedSources(srcDir: string): string[] {
  let cached = sourcesCache.get(srcDir);
  if (!cached) {
    cached = sources(srcDir);
    sourcesCache.set(srcDir, cached);
  }
  return cached;
}

/** The crate that defines `name`, when `declaring` imports it from another path dependency; otherwise `undefined`
 * (the declaring crate defines it, and names it at its root). */
export function definingCrate(declaring: ResolvedCrate, name: string): ResolvedCrate | undefined {
  const files = cachedSources(join(declaring.dir, "src"));
  if (files.some((text) => new RegExp(`\\b(struct|enum)\\s+${name}\\b`).test(text))) return undefined;
  for (const text of files) {
    for (const match of text.matchAll(/\buse\s+([^;]+);/g)) {
      for (const path of flatten(match[1] ?? "")) {
        if (path.length < 2 || path[path.length - 1] !== name || NOT_CRATES.has(path[0] ?? "")) continue;
        for (const dir of declaring.pathDependencies) {
          if (!existsSync(join(dir, "Cargo.toml"))) continue;
          const dependency = readCrate(dir);
          if (dependency.lib === path[0]) return dependency;
        }
      }
    }
  }
  return undefined;
}
