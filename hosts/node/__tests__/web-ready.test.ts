import { expect, test } from "bun:test";
import { configureWebHost, rexcWebBind, rexcWebBindAsync } from "../src/web/host.ts";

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
