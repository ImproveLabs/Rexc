import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const moduleFile = new URL("./generated/typescript/Downloads.gen.ts", import.meta.url);
const manifest = JSON.parse(readFileSync(new URL("./generated/rexc.json", import.meta.url)));
const download = { cancel() {} };
const native = {
  __rexcFingerprint: manifest.modules[0].fingerprint,
  start() { return download; },
  __rexcExpect() { assert.fail("matching fingerprint registered expectations"); },
};

globalThis.expo = { modules: { Downloads: native } };
const { Downloads: current } = await import(`${moduleFile.href}?matching`);
assert.equal(current.start, native.start);

let expected;
globalThis.expo.modules.Downloads = {
  ...native,
  __rexcFingerprint: "old",
  __rexcExpect(value) { expected = value; },
};
const { Downloads } = await import(`${moduleFile.href}?old`);
assert.equal(expected, undefined, "importing the module looked it up");
assert.equal(Downloads.start("file", () => {}), download);
assert.deepEqual(expected, { Download: ["received", "cancel", "finished"] });
