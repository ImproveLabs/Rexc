import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const manifest = JSON.parse(readFileSync(new URL("./generated/rexc.json", import.meta.url), "utf8"));
const { fingerprint } = manifest.modules.find(module => module.name === "Jobs");
const source = new URL("./generated/typescript/Jobs.gen.ts", import.meta.url);

const current = {
  __rexcFingerprint: fingerprint,
  enqueue: () => 4,
  status: () => ({ state: "pending" }),
};
let lookups = 0;
globalThis.expo = { modules: { get JobQueue() { lookups++; return current; } } };
const { Jobs } = await import(`${source.href}?current`);
assert.deepEqual(Object.keys(Jobs), ["status", "enqueue", "echoStates"]);
assert.equal(lookups, 0, "importing the module looked it up");
assert.equal(Jobs.enqueue({ displayName: "index" }), 4);
assert.equal(Jobs.status(1n).state, "pending");
assert.equal(Jobs.enqueue, current.enqueue, "a call goes through nothing but the app's function");
assert.equal(lookups, 1, "the first use looks it up for all of them");

const previous = { __rexcFingerprint: "old", count: 2, enqueue() { return this.count; } };
globalThis.expo = { modules: { JobQueue: previous } };
const { Jobs: compatible } = await import(`${source.href}?previous`);
assert.equal(compatible.enqueue({ displayName: "index" }), 2);
assert.throws(() => compatible.status(1n), { code: "ERR_REXC_DRIFT", message: /JobQueue\.status.*Rebuild the app/ });

delete globalThis.expo;
const { Jobs: late } = await import(`${source.href}?late`);
assert.throws(() => late.enqueue({ displayName: "index" }), /JobQueue\.enqueue.*Rebuild the app/);
globalThis.expo = { modules: { JobQueue: current } };
assert.equal(late.enqueue({ displayName: "index" }), 4, "a module installed after a failed use is found");
