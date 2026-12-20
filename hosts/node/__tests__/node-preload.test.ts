import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ensureRexcRustLoaded, findRexcRustLibrary } from "../src/index.ts";

const temps: string[] = [];
function makeTemp(): string {
  const dir = mkdtempSync(join(tmpdir(), "rexc-node-preload-"));
  temps.push(dir);
  return dir;
}

afterEach(() => {
  for (const dir of temps.splice(0)) rmSync(dir, { recursive: true, force: true });
});

describe("ensureRexcRustLoaded", () => {
  test("findRexcRustLibrary walks up parent directories", () => {
    const root = makeTemp();
    const nested = join(root, "a", "b");
    mkdirSync(nested, { recursive: true });
    expect(findRexcRustLibrary(nested)).toBeUndefined();

    const libDir = join(root, ".rexc", "node");
    mkdirSync(libDir, { recursive: true });
    const libPath = join(libDir, "rexc_node.node");
    writeFileSync(libPath, "");
    expect(findRexcRustLibrary(nested)).toBe(libPath);
  });

  test("throws ERR_REXC_NO_LIBRARY when missing unless optional", () => {
    const root = makeTemp();
    writeFileSync(join(root, "package.json"), "{}\n");
    expect(() => ensureRexcRustLoaded({ project: root })).toThrow(/rexc rust build --platform node/);
    expect(ensureRexcRustLoaded({ project: root, optional: true })).toBeUndefined();
  });
});
