import { beforeAll, expect, test } from "bun:test";
import { fileURLToPath } from "node:url";
import { openRust } from "../src/test/index.ts";
import { createTyping, servesTyping } from "./test-exports-fixture/src/typing-commands.gen.ts";

const fixture = fileURLToPath(new URL("test-exports-fixture", import.meta.url));
let program = "";

beforeAll(async () => {
  const cargo = Bun.spawn(["cargo", "test", "--no-run", "--lib", "--message-format=json"], {
    cwd: fixture,
    stderr: "inherit",
  });
  for (const line of (await new Response(cargo.stdout).text()).split("\n")) {
    if (!line.startsWith("{")) continue;
    const message = JSON.parse(line) as { executable?: string; profile?: { test: boolean } };
    if (message.executable && message.profile?.test) program = message.executable;
  }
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
