// What a page in a web view adds to the Hermes cases. Each case runs in its own process and prints "ok" when it holds.
//
//   bun lifecycle.ts <library> <case>
import { openLibrary } from "./runner.ts";

type Any = any;

const [library, name] = process.argv.slice(2);
let reported: unknown[] = [];
const host = openLibrary(library!, name === "uncaught" ? undefined : (error) => reported.push(error));

function check(ok: unknown, message: string): asserts ok {
  if (!ok) {
    console.error("failed: " + message);
    process.exit(1);
  }
}

function equal(actual: unknown, expected: unknown, message: string) {
  check(Bun.deepEquals(actual, expected, true), `${message}: ${Bun.inspect(actual)} is not ${Bun.inspect(expected)}`);
}

async function until(condition: () => boolean, message: string) {
  const limit = Date.now() + 5000;
  while (!condition()) {
    check(Date.now() < limit, message);
    await Bun.sleep(5);
  }
}

function codeOf(run: () => unknown): unknown {
  try {
    run();
  } catch (error) {
    return (error as { code?: unknown }).code;
  }
  return undefined;
}

const none = { listeners: 0, promises: 0, objects: 0 };

/** Objects, a subscription and a call that never ends, as a page has when it goes away. */
async function hold(Life: Any) {
  const kept = [Life.item(1), Life.shared(), Life.subscribe(() => {}, 0)];
  let pending: Promise<unknown>;
  await new Promise((started) => {
    pending = Life.item(2).wait(started);
  });
  check(Life.live() > 0 && Life.pending() === 1, "the page holds objects and a call");
  equal(host.holds().promises, 1, "open calls");
  check(host.holds().listeners >= 1 && host.holds().objects >= 3, `holds ${Bun.inspect(host.holds())}`);
  return { kept, pending: pending! };
}

const cases: Record<string, () => unknown> = {
  // Names the app does not have, and text that is no call.
  unknown() {
    const { page, modules } = host.load();
    equal(codeOf(() => page.invoke("Nothing", "add", [])), "ERR_REXC_NO_MODULE", "a module");
    equal(codeOf(() => page.invoke("Manual", "nothing", [])), "ERR_REXC_NO_MEMBER", "a member");
    equal(codeOf(() => page.invoke("Manual", "ready", [1])), "ERR_REXC_ASYNC", "an async member without a promise");
    equal(codeOf(() => page.invoke("Item", "value", [1])), "ERR_REXC_NO_MODULE", "a type nobody gave the page");
    for (const text of [" ", "{}", '{"op":"nothing"}', '{"op":"call","module":"Manual","member":"add","args":[{"$rexc":"nothing"}]}']) {
      equal(JSON.parse(host.ask(text)).error?.code, "ERR_REXC_JS", `the text ${text}`);
    }
    equal((modules.Manual as Any).add(1, 2), 3, "the next call");
  },

  // Values JSON has no form for, or that look like the ones the host writes.
  values() {
    const { modules } = host.load();
    const { RustCounter: _, ...rest } = modules as Any;
    const echo = Object.values(rest).find((module: Any) => "numbers" in module && "map" in module) as Any;
    check(echo, "the module with the echoes");
    for (const value of [NaN, Infinity, -Infinity, -0, 0.1, 5e-324, 1.7976931348623157e308, 2 ** 53]) {
      check(Object.is(rest.Manual.add(value, -0), value), `the number ${value}`);
    }
    const map = JSON.parse('{"$rexc":[1],"__proto__":[2],"":[3],"ordinary":null}');
    equal(Object.entries(echo.map(map)).sort(), Object.entries(map).sort(), "keys");
    check(Object.getPrototypeOf(echo.map(map)) === Object.prototype, "a key changed the prototype");
    equal(echo.text("a\u2028\u0000\"\\🙂"), "a\u2028\u0000\"\\🙂", "text");
    equal(echo.text("\ud800"), "\ufffd", "a lone surrogate");
    const bytes = Uint8Array.from({ length: 100_000 }, (_, index) => index % 251);
    equal(echo.bytes(bytes), bytes, "bytes");
    equal(echo.bytes(new Uint8Array()), new Uint8Array(), "no bytes");
    equal(echo.date(new Date(12_750)), new Date(12_750), "a date");
  },

  // The page of generated web bindings: objects are numbers, and a member of an object takes it first.
  async numbered() {
    const page = host.loadNumbered();
    const item = page.invoke("Life", "item", [20]) as number;
    check(Number.isInteger(item), `an object is ${Bun.inspect(item)}`);
    equal(page.invoke("Item", "value", [item]), 20, "a getter");
    equal(page.invoke("Item", "add", [item, 2]), 22, "a method");
    equal(await page.invokeAsync("Item", "later", [item, "n"]), "n20", "an async method");
    equal(page.invoke("Life", "read", [item]), 20, "an argument");
    equal(page.invoke("Life", "echo", [item]), item, "the same object");
    page.returnObjects([item]);
    equal(page.invoke("Life", "read", [item]), 20, "it was given twice");
    page.returnObjects([item]);
    equal(codeOf(() => page.invoke("Life", "read", [item])), "ERR_REXC_DISPOSED", "after its last reference");
    page.returnObjects([item, 9999]);
    equal(page.invoke("Life", "live", []), 0, "objects");
    equal(host.holds(), none, "holds");
  },

  // A generated web binding passes a listener as the number it was retained under, and hears each member by its name.
  async retained() {
    const page = host.loadNumbered();
    const heard: unknown[] = [];
    const observe = page.retainClosure((call) => heard.push(call));
    const events = page.retainClosure((call) => heard.push(call));
    page.invoke("Life", "emit", [observe, events]);
    page.releaseClosure(observe);
    page.releaseClosure(events);
    await until(() => heard.length === 4, "the listeners are not called after the page let go of them");
    equal(
      heard,
      [
        ["changed", [1]],
        ["started", ["start", { done: 1, total: 2 }, Uint8Array.of(5, 6)]],
        ["changed", [2]],
        ["stopped", [3]],
      ],
      "calls",
    );
    await until(() => page.held === 0, "Rust dropped the listeners");
    equal(host.holds(), none, "holds");

    // Two of Rust's listeners may share one of the page's.
    let changed = 0;
    const both = page.retainClosure(() => changed++);
    const item = page.invoke("Life", "item", [4]) as number;
    equal(await page.invokeAsync("Life", "answer", [item, both]), 5, "an async member");
    const subscription = page.invoke("Life", "subscribe", [both, 0]) as number;
    page.releaseClosure(both);
    const before = changed;
    await until(() => changed > before, "the subscription is silent");
    page.returnObjects([subscription, item]);
    await until(() => page.held === 0, "the subscription still holds the listener");
    equal(codeOf(() => page.invoke("Life", "subscribe", [0, 0])), "ERR_REXC_ARGUMENT", "a number that is no listener");
    equal(reported, [], "errors");
  },

  // An abort rejects at once and cancels the Rust future.
  async signal() {
    const Life = host.load().modules.Life as Any;
    const timeout = await Life.item(1).wait(() => {}, { signal: AbortSignal.timeout(100) }).catch((error: unknown) => error);
    equal(timeout?.name, "TimeoutError", "timeout reason");
    const controller = new AbortController();
    let pending: Promise<unknown>;
    await new Promise((started) => {
      pending = Life.item(2).wait(started, { signal: controller.signal });
    });
    equal(Life.pending(), 1, "future started");
    controller.abort("stop");
    equal(await pending!.catch((error) => error), "stop", "abort reason");
    await until(() => Life.pending() === 0, "aborting did not drop the Rust future");
    let started = false;
    const never = await Life.item(3).wait(() => (started = true), { signal: AbortSignal.abort() }).catch((error: unknown) => error);
    check(never?.name === "AbortError" && !started, "an aborted signal must not start the call");
  },

  // Without a reporter, a listener's exception is an uncaught error of the page.
  async uncaught() {
    const caught = new Promise((resolve) => {
      globalThis.reportError = resolve;
    });
    const events = { started() { throw Error("listener sentinel"); }, stopped() {} };
    (host.load().modules.Life as Any).emit(() => {}, events);
    equal(((await caught) as Error).message, "listener sentinel", "reported");
  },

  // The web view goes away with a call and a subscription open.
  async gone() {
    const { page, modules } = host.load();
    const { pending } = await hold(modules.Life);
    let settled = false;
    pending.then(() => (settled = true), () => (settled = true));
    host.close();
    equal(host.holds(), none, "holds");
    equal(codeOf(() => page.invoke("Life", "live", [])), "ERR_REXC_CLOSED", "a call after it");
    const Life = host.load().modules.Life as Any;
    await until(() => Life.live() === 0 && Life.pending() === 0, `left ${Life.live()} objects, ${Life.pending()} futures`);
    check(!settled, "a call of the page that is gone was answered");
  },

  // A reload is the same without a word from the app, and nothing of the old page reaches the new one.
  async reload() {
    await hold(host.load().modules.Life);
    const Life = host.load().modules.Life as Any;
    equal(host.holds(), none, "holds");
    await until(() => Life.live() === 0 && Life.pending() === 0, `left ${Life.live()} objects, ${Life.pending()} futures`);
    await hold(Life);
    equal(reported, [], "errors");
  },
};

await cases[name!]!();
console.log("ok");
process.exit(0);
