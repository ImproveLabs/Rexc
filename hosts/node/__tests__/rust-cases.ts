// Rust modules on Bun and Node, shared by `bun test` (rust.test.ts) and Node's test runner (rust.node-test.ts):
// `rexc rust build --platform node` links the fixture app's module crates (rexc-counter) into a Node add-on, and
// `loadRexcRustLibrary` installs its modules where the generated `<Module>.gen.ts` finds them.
// The Node-API host itself (every value kind, objects, listeners, cancellation, teardown) is covered by
// crates/rexc-node-tests, which runs rexc-js-tests' Hermes scripts unchanged under both runtimes.
import assert from "node:assert/strict";
import { join } from "node:path";
import { buildNode, resolveModules } from "../src/autolinking/index.ts";
import { loadRexcRustLibrary, requireRexcModule } from "../src/index.ts";

const app = join(import.meta.dirname, "node-fixture");
let built: string | undefined;

/** One cargo build per process. */
function library(): string {
  built ??= buildNode(resolveModules(app), { profile: "debug", out: join(app, ".rexc", "node") });
  return built;
}

// biome-ignore lint: the generated declarations type the module; here, loosely.
type Any = any;

export const cases: Record<string, () => Promise<void> | void> = {
  "the generated binding finds the Rust module": async () => {
    const loaded = loadRexcRustLibrary(library());
    const { RustCounter } = (await import("../../../crates/rexc-counter/generated/typescript/RustCounter.gen.ts")) as Any;
    const { nextValue }: Any = loaded.module("RustCounter");
    assert.equal(RustCounter.nextValue, nextValue, "the fingerprint must match the built library");
    assert.equal(requireRexcModule<Any>("RustCounter").nextValue, nextValue);
    assert.equal(RustCounter.nextValue(1), 2);
    assert.equal(RustCounter.nextValue(4, 3), 7);
  },

  "a declared error keeps its code and fields": () => {
    const counter: Any = loadRexcRustLibrary(library()).module("RustCounter");
    let error: Any;
    try {
      counter.nextValue(2147483647);
    } catch (thrown) {
      error = thrown;
    }
    assert.ok(error instanceof Error);
    assert.equal(error.code, "ERR_COUNTER_OVERFLOW");
    assert.equal(error.current, 2147483647);
    assert.equal(error.step, 1);
  },

  "loading twice returns the same library": () => {
    const first = loadRexcRustLibrary(library());
    assert.equal(loadRexcRustLibrary(library()), first);
    assert.deepEqual(first.stats(), { pending: 0, listeners: 0, objects: 0, reports: 0 });
    assert.equal((globalThis as Any).expo.modules.RustCounter, first.module("RustCounter"));
  },

  "a missing library names the build command": () => {
    assert.throws(() => loadRexcRustLibrary(join(app, "missing.node")), (error: Any) => {
      return error.code === "ERR_REXC_NO_LIBRARY" && error.message.includes("--platform node");
    });
  },
};
