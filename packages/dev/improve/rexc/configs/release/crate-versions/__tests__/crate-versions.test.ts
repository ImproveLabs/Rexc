/** Runs the check and the raise on small repositories with the five crates, one commit and tag per release. */
import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { checkCrateVersions } from "#check-crate-versions";
import { CRATES, type CrateName, readCrate } from "#crates";
import { raiseCrateVersions } from "#raise-crate-versions";

const DEPENDENCIES: Record<CrateName, CrateName[]> = {
  "rexc-decl": [],
  "rexc-buffer": [],
  "rexc-macros": ["rexc-decl"],
  "rexc-codegen": ["rexc-buffer", "rexc-decl"],
  rexc: ["rexc-buffer", "rexc-macros"],
};

let root: string;

beforeEach(() => {
  root = mkdtempSync(path.join(tmpdir(), "rexc-crate-versions-"));
  git("init", "--quiet", "--initial-branch=main");
  // A release from before the crates.
  commit("v0.9.0");
  for (const crate of CRATES) {
    writeManifest(crate, "0.1.0");
    write(`crates/${crate}/src/lib.rs`, "one");
  }
  const entry = (name: string) => `[[package]]\nname = "${name}"\nversion = "0.1.0"\n`;
  write("crates/Cargo.lock", CRATES.map(entry).join("\n"));
  write("crates/rexc-js-tests/Cargo.lock", ["rexc", "syn"].map(entry).join("\n"));
  commit("v1.0.0");
});

afterEach(() => rmSync(root, { recursive: true, force: true }));

function git(...args: string[]): void {
  const identity = [
    "-c",
    "user.name=test",
    "-c",
    "user.email=test@example.com",
    "-c",
    "commit.gpgsign=false",
  ];
  const result = Bun.spawnSync(["git", ...identity, ...args], { cwd: root, stderr: "pipe" });
  if (result.exitCode !== 0) throw new Error(result.stderr.toString());
}

function write(file: string, text: string): void {
  mkdirSync(path.dirname(path.join(root, file)), { recursive: true });
  writeFileSync(path.join(root, file), text);
}

function writeManifest(crate: CrateName, version: string, asksFor = version, extra = ""): void {
  const dependencies = DEPENDENCIES[crate].map(
    (other) => `${other} = { version = "${asksFor}", path = "../${other}" }\n`,
  );
  write(
    `crates/${crate}/Cargo.toml`,
    `[package]\nname = "${crate}"\nversion = "${version}"\n\n[dependencies]\n${dependencies.join("")}${extra}`,
  );
}

function commit(tag?: string): void {
  git("add", "--all");
  git("commit", "--quiet", "--allow-empty", "--message", tag ?? "change");
  if (tag !== undefined) git("tag", tag);
}

const check = async (published = false) =>
  (await checkCrateVersions({ ref: "HEAD", root, isPublished: () => Promise.resolve(published) }))
    .problems;
const raise = (level: "patch" | "minor" = "patch") => raiseCrateVersions({ level, root });
const names = (raised: { name: string }[]) => raised.map(({ name }) => name);
const read = (file: string) => readFileSync(path.join(root, file), "utf8");

test("raises nothing for a release that changes no crate", async () => {
  write("hosts/node/package.json", "{}");
  write("crates/rexc/tests/module.rs", "changed");
  writeManifest("rexc", "0.1.0", "0.1.0", '\n[dev-dependencies]\nproptest = "1"\n');
  expect(raise()).toEqual([]);
  commit();
  expect(await check()).toEqual([]);
});

test("raises the changed crate alone, in every lock file", async () => {
  write("crates/rexc/src/lib.rs", "two");
  expect(raise()).toEqual([{ name: "rexc", from: "0.1.0", to: "0.1.1" }]);
  expect(read("crates/Cargo.lock")).toContain('name = "rexc"\nversion = "0.1.1"');
  expect(read("crates/Cargo.lock")).toContain('name = "rexc-decl"\nversion = "0.1.0"');
  expect(read("crates/rexc-js-tests/Cargo.lock")).toBe(
    '[[package]]\nname = "rexc"\nversion = "0.1.1"\n\n[[package]]\nname = "syn"\nversion = "0.1.0"\n',
  );
  commit();
  expect(await check()).toEqual([]);
});

test("leaves a crate alone that still accepts what it depends on", async () => {
  write("crates/rexc-decl/src/lib.rs", "two");
  expect(names(raise())).toEqual(["rexc-decl"]);
  commit();
  expect(await check()).toEqual([]);
});

test("raises the crates that no longer accept what they depend on", async () => {
  write("crates/rexc-decl/src/lib.rs", "two");
  expect(names(raise("minor"))).toEqual(["rexc-decl", "rexc-macros", "rexc-codegen", "rexc"]);
  expect(readCrate(root, "rexc").requirements).toEqual(
    new Map([
      ["rexc-buffer", "0.1.0"],
      ["rexc-macros", "0.2.0"],
    ]),
  );
  commit();
  expect(await check()).toEqual([]);
});

test("has a changed crate ask for the versions it was built with, also in a second run", async () => {
  write("crates/rexc-macros/src/lib.rs", "two");
  raise();
  write("crates/rexc-decl/src/lib.rs", "two");
  expect(names(raise())).toEqual(["rexc-decl"]);
  expect(readCrate(root, "rexc-macros")).toMatchObject({
    version: "0.1.1",
    requirements: new Map([["rexc-decl", "0.1.1"]]),
  });
  expect(raise()).toEqual([]);
  commit();
  expect(await check()).toEqual([]);
});

test("the check fails for a change under a published version", async () => {
  write("crates/rexc/src/lib.rs", "two");
  commit("v1.1.0");
  const problems = await check();
  expect(problems).toHaveLength(1);
  expect(problems[0]).toContain("Changed since v1.0.0:\n  crates/rexc/src/lib.rs");
});

test("the check fails for each unchanged crate when all are raised together", async () => {
  for (const crate of CRATES) writeManifest(crate, "0.1.1");
  write("crates/rexc/src/lib.rs", "two");
  commit();
  const problems = await check();
  expect(problems.map((problem) => problem.split(" ")[0]!)).toEqual([
    "rexc-decl",
    "rexc-buffer",
    "rexc-macros",
    "rexc-codegen",
  ]);
  expect(problems[0]).toContain("Set it back to 0.1.0");
});

test("the check fails for a new crate that asks for an older version than it was built with", async () => {
  write("crates/rexc-decl/src/lib.rs", "two");
  writeManifest("rexc-decl", "0.1.1");
  write("crates/rexc-macros/src/lib.rs", "two");
  writeManifest("rexc-macros", "0.1.1", "0.1.0");
  commit();
  expect(await check()).toEqual([
    expect.stringContaining("built with rexc-decl 0.1.1, but asks for 0.1.0"),
  ]);
});

test("the check fails when crates.io has a version that no release does", async () => {
  write("crates/rexc/src/lib.rs", "two");
  raise();
  commit();
  expect(await check(true)).toEqual([expect.stringContaining("no release tag has that version")]);
});
