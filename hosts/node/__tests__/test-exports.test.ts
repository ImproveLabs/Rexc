import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { lazyRust, openRust } from "../src/test/index.ts";
import { createDepot, servesDepot } from "./test-exports-fixture/src/depot-commands.gen.ts";
import { createDepotProbe, createWeight, DepotProbe, Scale, servesDepotProbe, servesWeight } from "./test-exports-fixture/src/tests/depot-probe-commands.gen.ts";
import { createMainProbe } from "./test-exports-fixture/src/tests/main-thread-commands.gen.ts";
import { createTyping, servesTyping } from "./test-exports-fixture/src/typing-commands.gen.ts";

const fixture = fileURLToPath(new URL("test-exports-fixture", import.meta.url));
const ownMain = fileURLToPath(new URL("test-exports-main-fixture", import.meta.url));
let program = "";
let mainProgram = "";
/** The same tests without Rust's harness. */
let harnessless = "";

beforeAll(async () => {
  const cargo = Bun.spawn(["cargo", "test", "--no-run", "--lib", "--test", "main_thread", "--message-format=json-render-diagnostics"], {
    cwd: fixture,
    stderr: "inherit",
  });
  for (const line of (await new Response(cargo.stdout).text()).split("\n")) {
    if (!line.startsWith("{")) continue;
    const message = JSON.parse(line) as { executable?: string; target?: { name: string }; profile?: { test: boolean } };
    if (!message.executable || !message.profile?.test) continue;
    if (message.target?.name === "main_thread") mainProgram = message.executable;
    else program = message.executable;
  }
  const other = Bun.spawn(["cargo", "test", "--no-run", "--lib", "--message-format=json-render-diagnostics"], { cwd: ownMain, stderr: "inherit" });
  for (const line of (await new Response(other.stdout).text()).split("\n"))
    if (line.includes('"executable":"')) harnessless = (JSON.parse(line) as { executable: string }).executable;
}, 600_000);

const open = () => openRust(createTyping, { program, serves: servesTyping });

test("a private function is called with its own types", async () => {
  await using typing = await open();
  expect(await typing.strokes("aB")).toEqual([
    { usage: 4, withShift: false },
    { usage: 5, withShift: true },
  ]);
  expect(await typing.strokes("é")).toBeNull();
});

test("each test has a program of its own", async () => {
  const keys = [{ usage: 4, withShift: false }];
  {
    await using typing = await open();
    expect(await typing.press(keys)).toBe(1);
    expect(await typing.press(keys)).toBe(2);
  }
  await using typing = await open();
  expect(await typing.press(keys)).toBe(1);
});

test("an error rejects its call alone", async () => {
  await using typing = await open();
  const [refused, pressed] = await Promise.allSettled([
    typing.press([]),
    typing.press([{ usage: 4, withShift: false }]),
  ]);
  expect(refused).toMatchObject({ status: "rejected", reason: { cause: "nothing to press" } });
  expect(pressed).toMatchObject({ value: 1 });
});

test("a panic rejects with what it said", async () => {
  await using typing = await open();
  await expect(typing.shortest(-1)).rejects.toThrow("a length is not negative: -1");
  await expect(typing.shortest(1)).rejects.toThrow("ended");
});

test("a number that JSON can't say is refused, and the next answer is the right one", async () => {
  await using typing = await open();
  await expect(typing.shortest(Number.NaN)).rejects.toThrow("NaN");
  expect(await typing.shortest(3)).toBe(1.5);
});

test("a program without the test says so", async () => {
  await expect(openRust(createTyping, { program, serves: "typing::none" })).rejects.toThrow("running 0 tests");
});

test("nothing is called once it is closed", async () => {
  const typing = await open();
  await typing[Symbol.asyncDispose]();
  await expect(typing.shortest(1)).rejects.toThrow("was closed");
});

test("commands of a value keep its state, and each test has a value of its own", async () => {
  {
    await using depot = await openRust(createDepot, { program, serves: servesDepot });
    expect(await depot.store("a")).toBe(1);
    expect(await depot.store("b")).toBe(2);
    await expect(depot.store("c")).rejects.toThrow("no room for c");
  }
  await using depot = await openRust(createDepot, { program, serves: servesDepot });
  expect(await depot.store("a")).toBe(1);
});

test("a file of tests can serve several, of the default value or of a given one", async () => {
  await using probe = await openRust(createDepotProbe, { program, serves: servesDepotProbe });
  expect(await probe.isFull()).toBe(true);
  await using weight = await openRust(createWeight, { program, serves: servesWeight });
  expect(await weight.of(4)).toBe(12);
});

test("it starts in the folder and with the variables it is given", async () => {
  const cwd = fs.realpathSync(os.tmpdir());
  await using probe = await openRust(createDepotProbe, { program, serves: servesDepotProbe, cwd, env: { DEPOT: "north" } });
  expect(await probe.folder()).toBe(cwd);
  expect(await probe.variable("DEPOT")).toBe("north");
  expect(await probe.variable("HOME")).toBe(process.env["HOME"]!);
});

test("a program without the harness serves on its main thread", async () => {
  await using probe = await openRust(createMainProbe, { program: mainProgram, serves: "main_thread", args: ["--quiet"] });
  expect(await probe.thread()).toBe("main");
  expect(await probe.arguments()).toEqual(["--quiet"]);
});

describe.each([
  ["with Rust's harness", () => program],
  ["with a main of its own", () => harnessless],
])("%s", (_, built) => {
  const isOwnMain = () => built() === harnessless;
  const openProbe = () => openRust(createDepotProbe, { program: built(), serves: servesDepotProbe });

  test("it lists what it serves", async () => {
    const child = Bun.spawn([built(), "--list", "--ignored", "--format=terse"]);
    expect((await new Response(child.stdout).text()).trim().split("\n").toSorted()).toEqual([
      "depot::__rexc_serve_Depot: test",
      "depot::depot_probe::__rexc_serve_DepotProbe: test",
      "depot::depot_probe::__rexc_serve_Weight: test",
      "depot::depot_probe::serve_by_hand: test",
      "typing::__rexc_serve_press: test",
      "typing::__rexc_serve_shortest: test",
      "typing::__rexc_serve_strokes: test",
    ]);
  });

  test("values and functions are served", async () => {
    await using depot = await openRust(createDepot, { program: built(), serves: servesDepot });
    expect(await depot.store("a")).toBe(1);
    await using typing = await openRust(createTyping, { program: built(), serves: servesTyping });
    expect(await typing.strokes("é")).toBeNull();
    await using scale = await openRust(Scale.create, { program: built(), serves: Scale.serves });
    expect(await scale.of(2)).toBe(10);
  });

  test("only a main of its own runs on the main thread", async () => {
    await using probe = await openProbe();
    expect(await probe.isOnMainThread()).toBe(isOwnMain());
  });

  test("what it holds is dropped when the test ends", async () => {
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), "drop-"));
    const file = path.join(folder, "said");
    const probe = await openProbe();
    await probe.writeWhenDropped(file);
    expect(fs.existsSync(file)).toBe(false);
    await probe[Symbol.asyncDispose]();
    expect(fs.readFileSync(file, "utf8")).toBe("dropped");
    fs.rmSync(folder, { recursive: true });
  });

  test("a panic after the last answer fails the test", async () => {
    const probe = await openProbe();
    await probe.fallWhenDropped();
    await expect(probe[Symbol.asyncDispose]()).rejects.toThrow("fell while it was dropped");
  });

  test("a panic that a call was rejected with isn't said twice", async () => {
    const probe = await openProbe();
    await expect(probe.fall()).rejects.toThrow("the depot fell");
    await probe[Symbol.asyncDispose]();
  });

  test("a program that it starts doesn't get its connection", async () => {
    await using probe = await openProbe();
    const open = (await probe.openDescriptorsOfAChild()).trim().split("\n");
    // Its output is a pipe, and the connection would be a socket.
    expect(open.filter((line) => line.startsWith("p"))).not.toEqual([]);
    expect(open.filter((line) => line.startsWith("s"))).toEqual([]);
  });
});

test("with a main of its own a panic of another thread fails the test, unless it is meant", async () => {
  const open = () => openRust(createDepotProbe, { program: harnessless, serves: servesDepotProbe });
  const probe = await open();
  await probe.fallBeside(false);
  await expect(probe[Symbol.asyncDispose]()).rejects.toThrow("a thread of this test panicked");
  await using meant = await open();
  await meant.fallBeside(true);
});

test("a program with a main of its own says what it doesn't serve", async () => {
  await expect(openRust(createTyping, { program: harnessless, serves: "typing::none" })).rejects.toThrow("serves no");
});

test("a lazy client starts at the first call, once", async () => {
  let starts = 0;
  const lazy = () =>
    lazyRust(DepotProbe, (create) => {
      starts++;
      return openRust(create, { program, serves: DepotProbe.serves });
    });
  {
    await using _unused = lazy();
  }
  expect(starts).toBe(0);
  const probe = lazy();
  expect(await Promise.all([probe.isFull(), probe.variable("NONE")])).toEqual([true, null]);
  expect(starts).toBe(1);
  await probe.fallWhenDropped();
  await expect(probe[Symbol.asyncDispose]()).rejects.toThrow("fell while it was dropped");
  await expect(probe.isFull()).rejects.toThrow("after its test");
});

describe("on a device", () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "adb-"));
  const adb = fileURLToPath(new URL("fake-adb/adb.ts", import.meta.url));
  const android = { adb, serial: "one" };
  const calls = () => fs.readFileSync(path.join(root, "calls"), "utf8").split("\n").filter(Boolean);
  const before = process.env["FAKE_ADB"];

  beforeAll(() => {
    process.env["FAKE_ADB"] = root;
    fs.writeFileSync(path.join(root, "devices"), "one\tdevice\ntwo\toffline\n");
  });

  afterAll(() => {
    if (before === undefined) delete process.env["FAKE_ADB"];
    else process.env["FAKE_ADB"] = before;
    fs.rmSync(root, { recursive: true });
  });

  test("it runs from its own folder, and nothing is left there", async () => {
    {
      const env = { NOTE: "it's $HOME" };
      await using probe = await openRust(createDepotProbe, { program, serves: servesDepotProbe, android, env });
      expect(await probe.folder()).toBe(fs.realpathSync(path.dirname(program)));
      expect(await probe.variable("NOTE")).toBe("it's $HOME");
    }
    const [, reverse, start, remove] = calls();
    const name = /localabstract:(\S+)/.exec(reverse!)![1]!;
    expect(start).toContain(`REXC_TEST_SOCKET=@${name}`);
    expect(start).toContain(" timeout -s KILL ");
    expect(remove).toBe(`-s one reverse --remove localabstract:${name}`);
    expect(fs.readdirSync(root).filter((file) => file.startsWith("reverse-"))).toEqual([]);
  });

  test("a panic there rejects with what it said", async () => {
    await using probe = await openRust(createDepotProbe, { program, serves: servesDepotProbe, android });
    await expect(probe.fall()).rejects.toThrow("the depot fell");
  });

  test("a device that isn't connected is refused before anything starts", async () => {
    const open = openRust(createDepotProbe, { program, serves: servesDepotProbe, android: { adb, serial: "two" } });
    await expect(open).rejects.toThrow("two isn't connected. Attached: one (device), two (offline)");
  });
});

test("an app is built without anything of the tests", async () => {
  // `Depot::small` and `rexc::testing` exist only for the tests, so this fails if the library has what serves them.
  const cargo = Bun.spawn(["cargo", "rustc", "--lib", "--crate-type", "rlib", "--", "--emit=metadata,link"], { cwd: fixture, stderr: "pipe" });
  expect(await cargo.exited, await new Response(cargo.stderr).text()).toBe(0);
  const files = [...new Bun.Glob("target/debug/libtest_exports_fixture*.rlib").scanSync({ cwd: fixture, absolute: true })];
  expect(files).not.toEqual([]);
  for (const file of files) expect(fs.readFileSync(file).includes("__rexc_serve_")).toBe(false);
}, 600_000);

test("the command writes and compares only the clients of tests", async () => {
  const client = path.join(fixture, "src/tests/depot-probe-commands.gen.ts");
  const before = fs.readFileSync(client, "utf8");
  const rexc = async (command: string) => {
    const bin = fileURLToPath(new URL("../bin/rexc.ts", import.meta.url));
    const child = Bun.spawn(["bun", bin, command, fixture, "--tests"], { stdout: "pipe", stderr: "pipe" });
    const text = (await new Response(child.stdout).text()) + (await new Response(child.stderr).text());
    return { code: await child.exited, text };
  };
  expect(await rexc("check")).toMatchObject({ code: 0 });
  try {
    fs.rmSync(client);
    const stale = await rexc("check");
    expect(stale.code).not.toBe(0);
    expect(stale.text).toContain("src/tests/depot-probe-commands.gen.ts");
    expect(await rexc("generate")).toMatchObject({ code: 0 });
    expect(fs.readFileSync(client, "utf8")).toBe(before);
  } finally {
    fs.writeFileSync(client, before);
  }
  expect(fs.existsSync(path.join(fixture, "generated"))).toBe(false);
}, 600_000);
