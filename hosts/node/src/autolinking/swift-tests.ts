// The generator of the tests' clients for Swift, which is in the program of Rexc's macros: `rexc swift-tests`.
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import type { RexcPaths } from "./paths.ts";

/** `$REXC_MACROS`, the program that the package ships or, in a checkout, one that `swift build` left. */
function findMacros(rexc: RexcPaths): string {
  if (process.env.REXC_MACROS) return process.env.REXC_MACROS;
  const release = dirname(rexc.apple.macros);
  const folders = rexc.checkout ? [release, join(release, "../debug")] : [release];
  const programs = folders.flatMap((folder) => ["RexcMacros", "RexcMacros-tool"].map((name) => join(folder, name)));
  const found = programs.find(existsSync);
  if (!found) {
    const fix = rexc.checkout ? `run \`swift build --target RexcTesting\` in ${rexc.apple.core}` : "it is only for macOS";
    throw new Error(`no RexcMacros at ${rexc.apple.macros}: ${fix}`);
  }
  return found;
}

/** Runs the generator in this folder, and returns its exit status. */
export function runSwiftTests(rexc: RexcPaths, args: readonly string[]): number {
  const result = spawnSync(findMacros(rexc), ["swift-tests", ...args], { stdio: "inherit" });
  if (result.error) throw result.error;
  return result.status ?? 1;
}
