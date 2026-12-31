/**
 * Runs Kotlin on the device that ANDROID_SERIAL names: `ANDROID_SERIAL=emulator-5554 bun run test:device`. It installs three
 * packages, `dev.improve.rexc.example.*`, and removes them again. Without ANDROID_SERIAL it does nothing.
 */
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { installKotlin, openKotlin, shareKotlin } from "../src/test/index.ts";
import { board, build, buildTimeout, store } from "./device-fixture.ts";
import { createStoreTests, servesStoreTests } from "./device-tests-fixture/library/src/androidTest/kotlin/example/store/store-tests-commands.gen.ts";
import { createBoardTests, servesBoardTests } from "./device-tests-fixture/src/androidTest/kotlin/example/board/board-tests-commands.gen.ts";
import { createScore, servesScore } from "./device-tests-fixture/src/main/kotlin/example/board/score-commands.gen.ts";

const serial = process.env["ANDROID_SERIAL"];
/** Each client starts an app. */
const slow = 60_000;
const open = () => openKotlin(createBoardTests, { launch: board, serves: servesBoardTests });

async function adb(...args: string[]): Promise<string> {
  const { adb } = await Bun.file(board).json();
  return Bun.$`${adb} -s ${serial} ${args}`.nothrow().text();
}

describe.skipIf(!serial)("on a device", () => {
  beforeAll(async () => {
    await build("rexcTestingCheck", "rexcTestingDevicePrepare");
    for (const launch of [board, store]) await installKotlin({ launch });
  }, buildTimeout);

  afterAll(async () => {
    for (const name of ["board.test", "board", "store.test"]) await adb("uninstall", `dev.improve.rexc.example.${name}`);
  }, slow);

  test("an APK that is there isn't installed again", async () => {
    expect(await installKotlin({ launch: board })).toEqual([]);
  }, slow);

  test("a value, of the app's own code", async () => {
    await using score = await openKotlin(createScore, { launch: board, serves: servesScore });
    expect(await score.best([{ name: "ü", points: 1 }, { name: "😀", points: 3 }])).toEqual({ name: "😀", points: 3 });
    expect(await score.best([])).toBeNull();
  }, slow);

  test("it runs in the app's process, on the instrumentation's thread", async () => {
    await using client = await openKotlin(createBoardTests, { launch: board, serves: servesBoardTests, arguments: { url: "http://a?b=c d&e='" } });
    expect(await client.appPackage()).toBe("dev.improve.rexc.example.board");
    expect(await client.isMain()).toBe(false);
    expect(await client.isMainInOnMain()).toBe(true);
    expect(await client.canUseCamera()).toBe(true);
    expect(await client.argument("url")).toBe("http://a?b=c d&e='");
    expect(await client.argument("other")).toBeNull();
  }, slow);

  test("an activity's view is laid out and drawn, and tells of taps", async () => {
    await using client = await open();
    {
      await using shown = await client.ShownBoard();
      expect(await shown.size()).toEqual([200, 100]);
      expect(await shown.colors(4, 1)).toEqual([["#ff0000", "#ff0000", "#0000ff", "#0000ff"]]);
      expect(Buffer.from(await shown.picture(), "base64").subarray(1, 4).toString()).toBe("PNG");
      await shown.tapSoon(200);
      expect(await shown.nextTap()).toBe(1);
      await shown.tapSoon(200);
      await shown.waitForTaps(2);
      expect(await shown.nextTap()).toBe(2);
    }
    expect(await client.Closed.count()).toBe(1);
  }, slow);

  test("each client has a process of its own, which ends with it", async () => {
    let first;
    {
      await using client = await open();
      first = await client.processId();
      await client.Closed.setCount(5);
      expect(await client.Closed.count()).toBe(5);
    }
    expect((await adb("shell", "pidof dev.improve.rexc.example.board")).trim()).toBe("");
    await using client = await open();
    expect(await client.processId()).not.toBe(first);
    expect(await client.Closed.count()).toBe(0);
  }, slow);

  test("an exception rejects its call alone, also from the main thread", async () => {
    await using client = await open();
    await expect(client.refuse()).rejects.toThrow("java.lang.IllegalStateException: not now");
    await expect(client.refuseOnMain()).rejects.toThrow("java.lang.IllegalStateException: not on main");
    await expect(client.waitForNothing()).rejects.toThrow("nothing: not within 100 ms");
    expect(await client.isMain()).toBe(false);
  }, slow);

  test("a crash rejects with what the log says of it", async () => {
    for (const [crash, reason] of [["failOnMain", "a task failed"], ["failElsewhere", "nobody catches this"], ["abort", "SIGABRT"]] as const) {
      await using client = await open();
      await expect(client[crash]()).rejects.toThrow(reason);
    }
    await using client = await open();
    expect(await client.isMain()).toBe(false);
  }, slow * 2);

  test("a library's application and keystore", async () => {
    await using client = await openKotlin(createStoreTests, { launch: store, serves: servesStoreTests });
    expect(await client.starts()).toBe(1);
    await using vault = await client.Vault();
    const sealed = await vault.seal("a letter");
    expect(sealed).not.toEqual([...Buffer.from("a letter")]);
    expect(await vault.open(sealed)).toBe("a letter");
  }, slow);

  test("a shared process ends the activities of the client before", async () => {
    const shared = shareKotlin(createBoardTests, { launch: board, serves: servesBoardTests });
    try {
      let first;
      {
        await using client = await shared.open();
        first = await client.processId();
        await client.ShownBoard();
      }
      const start = performance.now();
      await using client = await shared.open();
      console.log(`the second client of a shared process: ${Math.round(performance.now() - start)} ms`);
      expect(await client.processId()).toBe(first);
      // The first client left its board open.
      expect(await client.Closed.count()).toBe(1);
      expect(await (await client.ShownBoard()).size()).toEqual([200, 100]);
    } finally {
      await shared.close();
    }
    const start = performance.now();
    await using client = await open();
    console.log(`a client with a process of its own: ${Math.round(performance.now() - start)} ms`);
    expect(await client.isMain()).toBe(false);
  }, slow);
});
