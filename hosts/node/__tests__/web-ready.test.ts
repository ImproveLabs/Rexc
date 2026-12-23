import { afterAll, afterEach, expect, test } from "bun:test";
import { cpSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const dir = mkdtempSync(join(tmpdir(), "rexc-web-ready-"));
// The runtime starts once and keeps its host in module state, which other test files in this process use with a real
// wasm. So these tests have a copy of it to themselves.
cpSync(join(import.meta.dir, "../src/web"), join(dir, "web"), { recursive: true });
const { configureWebHost, rexcWebBind, rexcWebBindAsync, rexcWebInvoke }: typeof import("../src/web/host.ts") = await import(
  join(dir, "web/host.ts")
);
const { rexcWebReady }: typeof import("../src/web/ready.ts") = await import(join(dir, "web/ready.ts"));

const globals = globalThis as { RexcWebHost?: unknown };
const realHost = globals.RexcWebHost;
const realFetch = globalThis.fetch;
afterAll(() => {
  if (realHost === undefined) delete globals.RexcWebHost;
  else globals.RexcWebHost = realHost;
  rmSync(dir, { recursive: true });
});
afterEach(() => {
  globalThis.fetch = realFetch;
});

const glue = (name: string, source: string) => {
  const path = join(dir, name);
  writeFileSync(path, source);
  return pathToFileURL(path).href;
};

function fetching(answer: (signal?: AbortSignal | null) => Promise<Response>) {
  globalThis.fetch = ((_: unknown, init?: RequestInit) => answer(init?.signal)) as typeof fetch;
}

test("a glue that does not load is the error, and the wasm download stops", async () => {
  let stopped = false;
  fetching((signal) => new Promise((_, reject) => {
    signal!.addEventListener("abort", () => {
      stopped = true;
      reject(signal!.reason);
    });
  }));
  await expect(rexcWebReady({ glueUrl: glue("broken.js", "throw new Error('broken glue')") })).rejects.toThrow("broken glue");
  expect(stopped).toBe(true);
});

test("a wasm file that is not there is named with its status", async () => {
  fetching(async () => new Response("", { status: 404 }));
  const glueUrl = glue("fine.js", "export default async () => {}");
  await expect(rexcWebReady({ glueUrl, wasmUrl: "/app_bg.wasm" })).rejects.toThrow("failed to fetch /app_bg.wasm: 404");
});

test("the wasm download starts before the glue has loaded", async () => {
  let started!: () => void;
  // The glue finishes loading only once the wasm file was asked for: one after the other, it would never finish.
  (globalThis as { wasmAskedFor?: Promise<void> }).wasmAskedFor = new Promise((resolve) => (started = resolve));
  fetching(async () => {
    started();
    return new Response("");
  });
  const source = "await globalThis.wasmAskedFor; export default async () => {}; export const rexc_web_invoke = () => 'called';";
  await rexcWebReady({ glueUrl: glue("waits.js", source) });
  expect(rexcWebInvoke("Any", "member")).toBe("called");
});

test("a bound member is looked up once for each wasm module", async () => {
  const add = rexcWebBind("Math", "add");
  const later = rexcWebBindAsync("Math", "later");
  const configure = (id: number) => {
    const looked: string[] = [];
    configureWebHost({
      invoke: () => "by name",
      resolve: (module, member) => (looked.push(`${module}.${member}`), id),
      invokeId: (called) => called,
      invokeId2: (called, a, b) => [called, a, b],
      invokeAsyncId: async (called, args) => [called, args],
    });
    return looked;
  };
  for (const id of [3, 4]) {
    const looked = configure(id);
    expect([add(1, 2), add(3, 4)]).toEqual([[id, 1, 2], [id, 3, 4]]);
    expect([await later(1), await later(2)]).toEqual([[id, [1]], [id, [2]]]);
    expect(looked).toEqual(["Math.add", "Math.later"]);
  }
  // A member this wasm module has no number for is called by name.
  configure(0xffffffff);
  expect(add(1, 2)).toBe("by name");
});
