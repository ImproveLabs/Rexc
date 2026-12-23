/**
 * The codemod on the commit checked out in `repos/expo-modules-v2-android` makes exactly the diff in `expected.patch`,
 * and a second run changes nothing. After a deliberate change, rewrite it with
 * `REXC_UPDATE_EXPECTED=1 bun test packages/dev/improve/rexc/configs/patching/codemods/expo-modules-v2-android`.
 */
import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  REPOS,
  codemodDiff,
  git,
  runCodemod,
} from "@-/dev.improve.rexc.configs.patching.generator";
import { API_EDITS } from "#api-edits";
import { BUILD_EDITS } from "#build-edits";
import { COMPILER_PLUGIN_EDITS } from "#compiler-plugin-edits";
import { GRADLE_PLUGIN_EDITS } from "#gradle-plugin-edits";
import { REACT_EDITS } from "#react-edits";
import patch from "../patch.json";

const PACKAGE = path.join(import.meta.dir, "..");
const EXPECTED = path.join(import.meta.dir, "expected.patch");

test("the codemod makes the expected diff to upstream, and a second run changes nothing", () => {
  const diff = codemodDiff({ directory: PACKAGE });
  if (process.env.REXC_UPDATE_EXPECTED === "1") writeFileSync(EXPECTED, diff);
  expect(diff).toBe(readFileSync(EXPECTED, "utf8"));
  expect(codemodDiff({ directory: PACKAGE, twice: true })).toBe(diff);
  // The codemod CLI runs once per file: 83 files, three times.
}, 300_000);

test("patch.json lists every file the codemod edits, or the edit would never run", () => {
  const edited = [API_EDITS, BUILD_EDITS, COMPILER_PLUGIN_EDITS, GRADLE_PLUGIN_EDITS, REACT_EDITS];
  const listed = new Set(patch.bundles.map((bundle) => bundle.path));
  expect(edited.flatMap(Object.keys).filter((file) => !listed.has(file))).toEqual([]);
});

test("a file whose anchor drifted fails the codemod, naming the file and the text", () => {
  const directory = mkdtempSync(path.join(tmpdir(), "rexc-expo-modules-v2-android-drift-"));
  try {
    const file = "build.gradle.kts";
    const target = path.join(directory, file);
    mkdirSync(path.dirname(target), { recursive: true });
    const upstream = git(["show", `HEAD:${file}`], path.join(REPOS, "expo-modules-v2-android"));
    writeFileSync(
      target,
      upstream.replace("  alias(libs.plugins.android.library) apply false\n", ""),
    );
    expect(() => runCodemod(path.join(PACKAGE, "codemod.ts"), target, "kotlin")).toThrow(
      /build\.gradle\.kts: in call_expression "plugins \{": expected 1 of "[\s│]*alias\(libs\.plugins\.android\.library\)/,
    );
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}, 60_000);
