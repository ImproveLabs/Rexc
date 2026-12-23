import { describe, expect, test } from "bun:test";
import {
  rexcWebReady,
  rexcWebClosureTableSize,
  rexcWebRustSyncClosureTableSize,
} from "../../src/web/index.ts";
import { rexcWebCallClosureAsync, rexcWebReleaseClosure, rexcWebRetainClosure } from "../../src/web/closures.ts";
import { RexcWebHost } from "../../src/web/host.ts";
import { WebFixture } from "./stubs/typescript/WebFixture.gen.web.ts";
import { WorkspaceShell } from "./stubs/typescript/WorkspaceShell.gen.web.ts";
import { WebRust } from "./stubs/typescript/WebRust.gen.web.ts";
import { WEB_FIXTURE_VERSION } from "./stubs/typescript/constants.gen.ts";
import { WebFixturePlatform } from "./platform.ts";

const glueUrl = new URL("./.rexc/web/rexc_link.js", import.meta.url).href;

describe("rexc web wasm", () => {
  test("round-trips through wasm and the web platform half", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    expect(WEB_FIXTURE_VERSION).toBe(7);
    expect(WebFixture.add(2, 3)).toBe(5);
    expect(WebFixture.echo("hi")).toBe("hi");
    expect([...WebFixture.reversed(new Uint8Array([1, 2, 3]))]).toEqual([3, 2, 1]);
    expect(WebFixture.maybeReversed(new Uint8Array([1, 2, 3]))).toEqual(new Uint8Array([3, 2, 1]));
    expect(WebFixture.maybeReversed(null)).toBeNull();
    expect(WebRust.platformBytes(new Uint8Array([1, 2]))).toEqual(new Uint8Array([2, 1]));
    expect(WebFixture.attachment).toEqual(new Uint8Array([2, 1]));
    expect(WebRust.platformBytes(new Uint8Array())).toEqual(new Uint8Array());
    expect(WebRust.platformBytes(null)).toBeNull();
    WebFixture.attachment = new Uint8Array([5]);
    expect(WebFixture.attachment).toEqual(new Uint8Array([5]));
    expect(WebFixture.maybe(null)).toBeNull();
    expect(WebFixture.maybe(7)).toBe(7);
    expect(WebFixture.sorted([3, 1, 2])).toEqual([1, 2, 3]);
    expect(WebFixture.flip(true)).toBe(false);
    expect(WebFixture.label).toBe("web-fixture");
    expect(await WebFixture.delayed(5)).toBe(5);
    await expect(WebFixture.delayed(-1)).rejects.toThrow("delayed rejected");
    expect(WebFixture.runCallback((n) => n * 10)).toBe(20);
    const touch = new Uint8Array([1, 2]);
    expect(WebFixture.touchBuffer(touch)).toBe(9);
    expect(touch[0]).toBe(9);
    const closuresBefore = rexcWebClosureTableSize();
    expect(WebFixture.runCallback((n) => n * 10)).toBe(20);
    expect(rexcWebClosureTableSize()).toBe(closuresBefore);

    const rustSyncBefore = rexcWebRustSyncClosureTableSize();
    const jsBeforeRustClosure = rexcWebClosureTableSize();
    expect(WebRust.passClosureToPlatform()).toBe(3);
    for (const values of [[], [7], [7, 8]]) {
      const total = values.reduce((sum, value) => sum + value, 0);
      expect(WebRust.passWideClosuresToPlatform(values)).toBe(40 + total);
      const sum = (list: number[]) => list.reduce((a, b) => a + b, 0);
      expect(WebFixture.runWideCallbacks(values, (value, by) => value * by, sum)).toBe(40 + total);
      const id = rexcWebRetainClosure((list) => sum(list as number[]));
      expect(WebRust.callListClosure(id, values)).toBe(total);
    }
    expect(WebRust.passBorrowingClosureToPlatform(new Uint8Array([1, 2, 250]), "né")).toBe(256);
    expect(WebFixture.visitBlob(new Uint8Array([7]), "ab", (bytes, name) => bytes[0]! + name.length)).toBe(9);
    expect(rexcWebRustSyncClosureTableSize()).toBe(rustSyncBefore);
    expect(rexcWebClosureTableSize()).toBe(jsBeforeRustClosure);
    WebFixture.caption = "set-on-web";
    expect(WebFixture.caption).toBe("set-on-web");
    await expect(WebFixture.echoDelayed("async-args")).resolves.toBe("async-args");
    try {
      RexcWebHost.rexc_web_platform_invoke("Missing", "nope", []);
      throw new Error("expected throw");
    } catch (error) {
      expect((error as { code?: string }).code).toBe("ERR_REXC_UNSUPPORTED_PLATFORM");
    }

    const jsEvents: number[] = [];
    const sub = WebFixture.addListener("tick", (n) => jsEvents.push(n as number));
    RexcWebHost.rexc_web_deliver_event("WebFixture", "tick", 4);
    WebRust.emitFixtureTick(9);
    expect(jsEvents).toEqual([4, 9]);

    WebRust.beginRustTickListen();
    WebRust.emitFixtureTick(11);
    RexcWebHost.rexc_web_deliver_event("WebFixture", "tick", 12);
    expect(WebRust.drainRustTicks().sort((a, b) => a - b)).toEqual([11, 12]);
    expect(jsEvents.splice(0)).toEqual([4, 9, 11, 12]);

    // The fixture's Rust listener answers 20 with an emit of its own. Rust listeners hear an event before
    // JavaScript's, so JavaScript hears the inner one first.
    WebRust.emitFixtureTick(20);
    expect(WebRust.drainRustTicks()).toEqual([20, 21]);
    WebRust.endRustTickListen();
    expect(jsEvents.splice(0)).toEqual([21, 20]);

    sub.remove();
    RexcWebHost.rexc_web_deliver_event("WebFixture", "tick", 1);
    expect(jsEvents).toEqual([]);

    expect(WebRust.combine(40, 2)).toBe(42);
    expect(WebRust.greet("wasm")).toBe("hello, wasm");
    expect(WebRust.translate({ x: 1, y: 2 }, 3, 4)).toEqual({ x: 4, y: 6 });
    expect(WebRust.axisName("horizontal")).toBe("horizontal");
    expect(WebRust.applyStep(10, { type: "by", delta: 5 })).toBe(15);
    expect(WebRust.applyStep(7, { type: "idle" })).toBe(7);
    const counter = WebRust.makeCounter(3);
    expect(counter.value).toBe(3);
    // A listener's calls arrive after the Rust call returns, as from a native host, and Rust releases it.
    const closuresBeforeMount = rexcWebClosureTableSize();
    const mounted: number[] = [];
    counter.mount(5, (value) => mounted.push(value));
    expect(mounted).toEqual([]);
    await Promise.resolve();
    expect(mounted).toEqual([5]);
    expect(rexcWebClosureTableSize()).toBe(closuresBeforeMount);
    expect(WebFixture.activityLabel(7)).toBe("activity 7");
    expect(WebFixture.sharedKind({ kind: "canvas" })).toBe("canvas");
    expect(counter.placement()).toEqual({ ownerId: 3 });
    expect(await counter.addLater(4)).toBe(7);
    expect(await WorkspaceShell.readCounter(counter)).toBe(3);
    expect(counter.bump()).toBe(4);
    counter.dispose();
  });

  test("Rust keeps a listener past the call, calls its methods in order and frees it", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    const before = rexcWebClosureTableSize();
    const heard: unknown[] = [];
    const listener = (fail?: boolean) => ({
      moved(point: unknown, trail: unknown) {
        heard.push(["moved", point, trail]);
        if (fail) throw new Error("listener threw");
      },
      named: (name: string, note: string | null) => heard.push(["named", name, note]),
      frame: (bytes: Uint8Array, labels: unknown) => heard.push(["frame", bytes, labels]),
      total: (value: bigint, axis: unknown) => heard.push(["total", value, axis]),
      ended: () => heard.push(["ended"]),
    });
    const calls = (name: string) => [
      ["moved", { x: 1, y: 2 }, [{ x: 3, y: 4 }]],
      ["named", name, null],
      ["named", name, "again"],
      ["frame", new Uint8Array([1, 2, 3]), { one: 1 }],
      ["total", 1n << 60n, "vertical"],
      ["ended"],
    ];

    WebRust.watch(listener());
    expect(rexcWebClosureTableSize()).toBe(before + 1);
    WebRust.tellWatcher("first");
    expect(heard).toEqual([]);
    await Promise.resolve();
    expect(heard.splice(0)).toEqual(calls("first"));

    // Calls already on their way arrive even when Rust drops the listener in the same task.
    WebRust.tellWatcher("last");
    WebRust.unwatch();
    await Promise.resolve();
    expect(heard.splice(0)).toEqual(calls("last"));
    expect(rexcWebClosureTableSize()).toBe(before);

    // A method that throws is reported, and the calls after it still arrive.
    const reported: unknown[] = [];
    const { error } = console;
    console.error = (message: unknown) => reported.push(message);
    try {
      WebRust.watch(listener(true));
      WebRust.tellWatcher("throwing");
      await Promise.resolve();
    } finally {
      console.error = error;
    }
    expect(heard.splice(0)).toEqual(calls("throwing"));
    expect(reported).toHaveLength(1);
    expect(reported[0]).toContain("listener moved failed");
    WebRust.unwatch();

    expect(() => WebRust.refuseWatcher(listener())).toThrow("Invalid owner.");
    expect(rexcWebClosureTableSize()).toBe(before);
  });

  test("declared types round-trip through sync and async Rust exports", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    const row = { displayName: "Rexc", axis: "vertical", bytes: new Uint8Array([1, 2]) } as const;
    const output = { ...row, lastSeen: null };
    expect(WorkspaceShell.extensionUsage()).toEqual({ sample: output });
    expect(WorkspaceShell.nested()).toBeNull();
    expect(WorkspaceShell.nested({ rows: [row, null], ["__proto__"]: [] })).toEqual({
      rows: [output, null], ["__proto__"]: [],
    });
    expect(await WorkspaceShell.applyChange({ kind: "clearAll" })).toEqual({ kind: "clearAll" });
    expect(await WorkspaceShell.applyChange({ kind: "setOwner", ...row })).toEqual({ kind: "setOwner", ...output });
    const change = { kind: "moveBy", deltaX: 7, nextAxis: "horizontal" } as const;
    expect(await WorkspaceShell.applyChange(change)).toEqual(change);
    await expect(WorkspaceShell.validateOwner(row)).resolves.toBeUndefined();
    await expect(WorkspaceShell.validateOwner({ ...row, displayName: "" })).rejects.toMatchObject({
      code: "ERR_INVALID_OWNER",
    });
    expect(await WorkspaceShell.delayedOwner(row)).toBe("Rexc");
    await expect(WorkspaceShell.applyChange({ kind: "invalid" } as never)).rejects.toMatchObject({
      code: "ERR_REXC_ARGUMENT",
    });
    await expect(WorkspaceShell.delayedOwner({ ...row, axis: "invalid" as never })).rejects.toMatchObject({
      code: "ERR_REXC_ARGUMENT",
    });
  });

  test("platform unions use literal, scalar and record cases", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    expect(WebRust.platformScale(3)).toBe("3");
    expect(WebRust.platformScale(0)).toBe("idle");
    expect(WebRust.platformScale(1)).toBe("1..5");
    expect(WebRust.platformScale(-1)).toBe("ERR_REXC_ARGUMENT");
    expect(WebRust.platformScale(4)).toBe("4");
  });

  test("malformed integers never truncate, saturate or wrap", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    const invalid = { code: "ERR_REXC_ARGUMENT" };
    for (const x of [NaN, Infinity, 3.75, 2 ** 31, -(2 ** 31) - 1]) {
      expect(() => WebRust.translate({ x, y: 1 }, 0, 0)).toThrow(expect.objectContaining(invalid));
      await expect(WorkspaceShell.applyChange({ kind: "moveBy", deltaX: x, nextAxis: "horizontal" }))
        .rejects.toMatchObject(invalid);
    }
    for (const call of [
      () => WebRust.echoDate(new Date(NaN)),
      () => WebRust.echoDate(0 as never),
      () => WebRust.echoI16(32768),
      () => WebRust.echoI16(-32769),
      () => WebRust.echoU8(1.1),
      () => WebRust.echoU16(-0.1),
      () => WebRust.echoU64(2 ** 64 as never),
      () => WebRust.echoU64(Infinity as never),
      () => WebRust.echoU64(0.5 as never),
    ]) expect(call).toThrow(expect.objectContaining(invalid));
    expect(WebRust.echoDate(new Date(1200)).getTime()).toBe(1200);
    expect(WebRust.echoI16(-32768)).toBe(-32768);
    expect(WebRust.echoU64(2n ** 64n - 1n)).toBe(2n ** 64n - 1n);
  });

  test("only plain dictionaries cross as maps", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    for (const value of [new Map([["x", []]]), new Date(), new Set(), []]) {
      expect(() => WorkspaceShell.nested(value as never))
        .toThrow(expect.objectContaining({ code: "ERR_REXC_ARGUMENT" }));
    }
    const rows = Object.create(null);
    rows.__proto__ = [null];
    expect(WorkspaceShell.nested(rows)).toEqual({ ["__proto__"]: [null] });
  });

  test("nested handles survive wasm in both directions", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    const owned = WorkspaceShell.ownedCounter(6);
    const sync = WorkspaceShell.echoBox({ item: owned, more: [] });
    owned.dispose();
    expect(sync.item.bump()).toBe(7);
    sync.item.dispose();
    const box = await WorkspaceShell.boxedCounter(7);
    expect(box.item.bump()).toBe(8);
    expect(box.more[0]).toBeNull();
    expect(box.more[1]?.value).toBe(8);
    const state = await WorkspaceShell.echoState({ kind: "full", item: box.item });
    if (state.kind !== "full") throw new Error("missing counter");
    expect(state.item.bump()).toBe(8);
    const group = await WorkspaceShell.echoState({ kind: "group", ...box });
    if (group.kind !== "group") throw new Error("missing group");
    expect(group.more[1]?.bump()).toBe(9);
    expect(await WorkspaceShell.echoState({ kind: "empty" })).toEqual({ kind: "empty" });
    for (const counter of [box.item, box.more[1], group.item, group.more[1], state.item]) counter?.dispose();
  });

  for (const nested of [false, true]) {
    test(`handle dictionaries validate the original ${nested ? "record field" : "argument"}`, async () => {
      await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
      const item = WorkspaceShell.ownedCounter(3);
      const box = { item, more: [] };
      const echo = (rows: Record<string, typeof box>) =>
        nested ? WorkspaceShell.echoIndex({ rows }).rows : WorkspaceShell.echoBoxes(rows);
      try {
        for (const invalid of [new Map([["x", box]]), new Date(), [], Object.create({ x: box }), null]) {
          expect(() => echo(invalid as never)).toThrow(expect.objectContaining({ code: "ERR_REXC_ARGUMENT" }));
        }
        for (const prototype of [Object.prototype, null]) {
          const input = Object.assign(Object.create(prototype), { x: box });
          Object.defineProperty(input, "__proto__", { enumerable: true, value: box });
          const result = echo(input);
          expect(Object.hasOwn(result, "__proto__")).toBe(true);
          expect(result["__proto__"]!.item.bump()).toBe(4);
          expect(result.x!.item.bump()).toBe(4);
          for (const row of Object.values(result)) row.item.dispose();
        }
      } finally {
        item.dispose();
      }
    });
  }

  test("handle records validate required lists before conversion", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    const item = WorkspaceShell.ownedCounter(3);
    const invalid = expect.objectContaining({ code: "ERR_REXC_ARGUMENT" });
    try {
      for (const value of [
        { item }, null, { item, more: "x" }, { item, more: { map: () => [] } },
        Object.assign(Object.create({ inherited: true }), { item, more: [] }),
        { item, get more() { throw new Error("unreadable field"); } },
      ]) {
        expect(() => WorkspaceShell.echoBox(value as never)).toThrow(invalid);
      }
      expect(item.bump()).toBe(4);
    } finally {
      item.dispose();
    }
  });

  test("handle lists reject non-arrays at the top level", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    for (const value of [null, "x", new Set(), { map: () => [] }]) {
      expect(() => WorkspaceShell.echoCounters(value as never))
        .toThrow(expect.objectContaining({ code: "ERR_REXC_ARGUMENT" }));
    }
    const item = WorkspaceShell.ownedCounter(3);
    const copies = WorkspaceShell.echoCounters([item]);
    item.dispose();
    expect(copies[0]!.bump()).toBe(4);
    copies[0]!.dispose();
  });

  test("async handle unions reject malformed payloads with a coded error", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    const item = WorkspaceShell.ownedCounter(3);
    try {
      await expect(WorkspaceShell.echoState({ kind: "group", item, more: "x" } as never))
        .rejects.toMatchObject({ code: "ERR_REXC_ARGUMENT" });
      expect(item.bump()).toBe(4);
    } finally {
      item.dispose();
    }
  });

  test("dropping a Rust closure frees it, and a later call says so", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    const dropped = { code: "ERR_REXC_CLOSURE_DROPPED" };
    WebRust.setClosureGate(true);
    for (const isAsync of [false, true]) {
      const start = [rexcWebClosureTableSize(), rexcWebRustSyncClosureTableSize(), WebRust.liveClosures()];
      for (let i = 0; i < 100; ++i) {
        const id = WebRust.keepClosure(isAsync);
        expect(await rexcWebCallClosureAsync(id, [i])).toBe(i + 1);
        await expect(rexcWebCallClosureAsync(id, [-1])).rejects.toMatchObject({ code: "ERR_NEGATIVE" });
        WebRust.letGoOfClosures(false, i % 2 === 0);
        await expect(rexcWebCallClosureAsync(id, [i])).rejects.toMatchObject(dropped);
      }
      expect(WebRust.dropHeldClosures()).toBe(0);
      expect([rexcWebClosureTableSize(), rexcWebRustSyncClosureTableSize(), WebRust.liveClosures()]).toEqual(start);
    }
  });

  test("a call running when Rust drops its async closure settles", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    const start = [rexcWebClosureTableSize(), rexcWebRustSyncClosureTableSize(), WebRust.liveClosures()];
    WebRust.setClosureGate(false);
    const id = WebRust.keepClosure(true);
    const running = rexcWebCallClosureAsync(id, [1]);
    const failing = rexcWebCallClosureAsync(id, [-1]);
    WebRust.letGoOfClosures(false, false);
    WebRust.setClosureGate(true);
    expect(await running).toBe(2);
    await expect(failing).rejects.toMatchObject({ code: "ERR_NEGATIVE" });
    expect([rexcWebClosureTableSize(), rexcWebRustSyncClosureTableSize(), WebRust.liveClosures()]).toEqual(start);
  });

  test("a detached Rust closure lives until JavaScript releases it", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    WebRust.setClosureGate(true);
    for (const isAsync of [false, true]) {
      const start = [rexcWebClosureTableSize(), rexcWebRustSyncClosureTableSize(), WebRust.liveClosures()];
      for (let i = 0; i < 100; ++i) {
        const hold = i % 2 === 0;
        const id = WebRust.keepClosure(isAsync);
        WebRust.letGoOfClosures(true, hold);
        expect(await rexcWebCallClosureAsync(id, [i])).toBe(i + 1);
        rexcWebReleaseClosure(id);
        // A held reference keeps its own hold on the function.
        expect(WebRust.dropHeldClosures()).toBe(hold ? 1 : 0);
      }
      expect([rexcWebClosureTableSize(), rexcWebRustSyncClosureTableSize(), WebRust.liveClosures()]).toEqual(start);
    }
  });

  test("Rust objects nobody disposes are freed with their wrappers", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    const { rexc_web_object_count: objects } = await import(glueUrl);
    const collect = async () => {
      Bun.gc(true);
      await Bun.sleep(5);
    };
    for (let i = 0; i < 10; ++i) await collect();
    const start = objects();
    const kept = WebRust.makeCounter(3).bump;
    for (let i = 0; i < 2000; ++i) WebRust.makeCounter(i).bump();
    for (let i = 0; i < 100 && objects() > start + 10; ++i) await collect();
    // The collector may still see a few on the stack.
    expect(objects()).toBeLessThanOrEqual(start + 10);
    // A method taken off a wrapper keeps the object.
    expect(kept()).toBe(4);
  });

  test("disposing twice leaves other objects alone", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    const disposed = expect.objectContaining({ code: "ERR_REXC_DISPOSED" });
    const first = WebRust.makeCounter(1);
    first.dispose();
    const second = WebRust.makeCounter(2);
    first.dispose();
    expect(second.bump()).toBe(3);
    expect(() => first.bump()).toThrow(disposed);
    expect(() => WorkspaceShell.echoCounters([first])).toThrow(disposed);
    await expect(first.addLater(1)).rejects.toMatchObject({ code: "ERR_REXC_DISPOSED" });
    second.dispose();
  });

  test("the keys of dictionaries are not kept", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    const { rexc_web_field_name_count: names } = await import(glueUrl);
    expect(WorkspaceShell.nested({ first: [] })).toEqual({ first: [] });
    const start = names();
    for (let i = 0; i < 1000; ++i) WorkspaceShell.nested({ [`key-${i}`]: [] });
    expect(names()).toBe(start);
  });

  test("async handle unions validate the record and discriminant", async () => {
    await rexcWebReady({ glueUrl, platform: WebFixturePlatform });
    for (const value of [
      null, undefined, [], {}, { kind: 1 }, { kind: "unknown" },
      { get kind() { throw new Error("unreadable tag"); } },
    ]) {
      await expect(WorkspaceShell.echoState(value as never)).rejects.toMatchObject({ code: "ERR_REXC_ARGUMENT" });
    }
    expect(await WorkspaceShell.echoState({ kind: "empty" })).toEqual({ kind: "empty" });
  });
});
