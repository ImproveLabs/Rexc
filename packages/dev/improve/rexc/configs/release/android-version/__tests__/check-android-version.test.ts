/** Runs the check on small repositories with the files it reads, one commit and tag per release. */
import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { checkAndroidVersion } from "#check-android-version";

const CODEMODS = "packages/dev/improve/rexc/configs/patching/codemods/expo-modules-v2-android";
const ANDROID = "packages/dev/improve/rexc/android";
const PLUGIN =
  "hosts/node/android/autolinking/src/main/groovy/dev/improve/rexc/autolinking/RexcAutolinkingSettingsPlugin.groovy";
const KOTLIN = `${ANDROID}/api/kotlin/dev/improve/rexc/RexcNatives.kt`;

let root: string;

beforeEach(() => {
  root = mkdtempSync(path.join(tmpdir(), "rexc-android-version-"));
  git("init", "--quiet", "--initial-branch=main");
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

function setVersion(version: string): void {
  write(
    `${CODEMODS}/build-edits.ts`,
    `from: 'expo-modules-v2 = "0.3.2"', to: 'expo-modules-v2 = "${version}"'\n` +
      `from: 'compiler-plugin = "0.3.2"', to: 'compiler-plugin = "${version}"'\n`,
  );
  write(PLUGIN, `DEFAULT_MAVEN_VERSION = "${version}"\n`);
  write(
    `${ANDROID}/rexc-expo-app/expo-modules-core-59.patch`,
    `+def expoModulesV2Version = "${version}"\n`,
  );
}

function commit(tag?: string): void {
  git("add", "--all");
  git("commit", "--quiet", "--allow-empty", "--message", tag ?? "change");
  if (tag !== undefined) git("tag", tag);
}

const check = (published = true) =>
  checkAndroidVersion({ ref: "HEAD", root, isPublished: () => Promise.resolve(published) });

test("passes when the sources are the published ones", async () => {
  setVersion("0.3.2-rexc.1");
  write(KOTLIN, "one");
  commit("v0.1.0");
  write("crates/rexc/src/lib.rs", "changed");
  write(`${ANDROID}/rexc-test/src/Test.kt`, "changed");
  write(`${ANDROID}/compiler-plugin/testData/box/module.kt`, "changed");
  write(`${CODEMODS}/__tests__/expected.patch`, "changed");
  commit();
  expect(await check()).toEqual({ version: "0.3.2-rexc.1", comparedWith: "v0.1.0", problems: [] });
});

test.each([
  KOTLIN,
  "rexc-apple/Sources/rexc-jsi/Modules.cpp",
  `${ANDROID}/react/consumer-rules.pro`,
  `${ANDROID}/compiler-plugin/src/Surface.kt`,
  `${CODEMODS}/api-edits.ts`,
  "repos/expo-modules-v2-android",
])("fails when %s changed under the published version", async (file) => {
  setVersion("0.3.2-rexc.1");
  commit("v0.1.0");
  write(file, "changed");
  commit();
  const { problems } = await check();
  expect(problems).toHaveLength(1);
  expect(problems[0]).toContain(`Changed since v0.1.0:\n  ${file}`);
  expect(problems[0]).toContain("Raise 0.3.2-rexc.1");
});

test("compares with the first release of a version, which is the one Maven Central kept", async () => {
  setVersion("0.3.2-rexc.1");
  write(KOTLIN, "one");
  commit("v0.9.0");
  setVersion("0.3.2-rexc.2");
  write(KOTLIN, "two");
  commit("v0.10.0");
  write(KOTLIN, "three");
  commit("v0.11.0");
  const { comparedWith, problems } = await check();
  expect(comparedWith).toBe("v0.10.0");
  expect(problems[0]).toContain(KOTLIN);
});

test("passes when the version is new, whatever changed", async () => {
  setVersion("0.3.2-rexc.1");
  commit("v0.1.0");
  setVersion("0.3.2-rexc.2");
  write(KOTLIN, "changed");
  commit();
  expect(await check(false)).toEqual({ version: "0.3.2-rexc.2", problems: [] });
});

test("fails when Maven Central has a version that no release does", async () => {
  setVersion("0.3.2-rexc.1");
  commit("v0.1.0");
  setVersion("0.3.2-rexc.2");
  commit();
  expect((await check()).problems[0]).toContain("no release tag has that version");
});

test("fails when a file names another version", async () => {
  setVersion("0.3.2-rexc.2");
  write(PLUGIN, 'DEFAULT_MAVEN_VERSION = "0.3.2-rexc.1"\n');
  commit("v0.1.0");
  const { problems } = await check(false);
  expect(problems).toEqual([
    `${PLUGIN} names the Android library 0.3.2-rexc.1, but this commit publishes 0.3.2-rexc.2.`,
  ]);
});

test("does not pass a checkout without release tags", async () => {
  setVersion("0.3.2-rexc.1");
  commit();
  expect(check()).rejects.toThrow("git fetch --tags");
});
