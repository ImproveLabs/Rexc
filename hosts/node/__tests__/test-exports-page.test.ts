/** The same Rust as WebAssembly. It needs the target `wasm32-unknown-unknown` and the `wasm-bindgen` of Rexc's version. */
import { beforeAll, expect, test } from "bun:test";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { openRust } from "../src/test/index.ts";
import { createDepot, servesDepot } from "./test-exports-fixture/src/depot-commands.gen.ts";
import { createDepotProbe, servesDepotProbe } from "./test-exports-fixture/src/tests/depot-probe-commands.gen.ts";
import { createTyping, servesTyping } from "./test-exports-fixture/src/typing-commands.gen.ts";

const fixture = fileURLToPath(new URL("test-exports-fixture", import.meta.url));
const out = path.join(fixture, "target/page");
const program = path.join(out, "page.js");

async function run(command: string[]): Promise<string> {
  const child = Bun.spawn(command, { cwd: fixture, stderr: "inherit" });
  const text = await new Response(child.stdout).text();
  if ((await child.exited) !== 0) throw new Error(`${command.join(" ")} failed`);
  return text;
}

beforeAll(async () => {
  const messages = await run(["cargo", "test", "--no-run", "--lib", "--target", "wasm32-unknown-unknown", "--message-format=json-render-diagnostics"]);
  const built = messages.split("\n").filter((line) => line.includes('"executable":"')).map((line) => (JSON.parse(line) as { executable: string }).executable);
  await run(["wasm-bindgen", built.at(-1)!, "--target", "experimental-nodejs-module", "--out-name", "page", "--out-dir", out]);
}, 600_000);

test("a page keeps the state of a value", async () => {
  await using depot = await openRust(createDepot, { program, serves: servesDepot, page: true });
  expect(await depot.store("a")).toBe(1);
  expect(await depot.store("b")).toBe(2);
  await expect(depot.store("c")).rejects.toThrow("no room for c");
});

test("its exported functions are called too", async () => {
  await using typing = await openRust(createTyping, { program, serves: servesTyping, page: true });
  expect(await typing.strokes("a")).toEqual([{ usage: 4, withShift: false }]);
  await expect(typing.press([])).rejects.toThrow("nothing to press");
});

test("a panic ends it with what it said", async () => {
  await using probe = await openRust(createDepotProbe, { program, serves: servesDepotProbe, page: true });
  await expect(probe.fall()).rejects.toThrow("the depot fell");
});

test("what it doesn't serve says so", async () => {
  await using typing = await openRust(createTyping, { program, serves: "typing_missing::x", page: true });
  await expect(typing.strokes("a")).rejects.toThrow("this page serves no typing_missing::x");
});
