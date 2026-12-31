import { beforeAll, expect, test } from "bun:test";
import { fileURLToPath } from "node:url";
import { type KotlinError, openKotlin, shareKotlin } from "../src/test/index.ts";
import { createQueue, servesQueue } from "./kotlin-tests-fixture/src/test/kotlin/example/queue-commands.gen.ts";
import { createTicketNumbers, servesTicketNumbers } from "./kotlin-tests-fixture/src/main/kotlin/example/ticket-numbers-commands.gen.ts";
import { createTill, servesTill } from "./kotlin-tests-fixture/src/main/kotlin/example/till-commands.gen.ts";
import { createHelpers, servesHelpers } from "./kotlin-tests-fixture/src/test/kotlin/example/helpers-commands.gen.ts";

const fixture = fileURLToPath(new URL("kotlin-tests-fixture", import.meta.url));
const launch = `${fixture}/build/rexc-testing/launch.json`;
const buildTimeout = 600_000;

async function gradle(...args: string[]) {
  const build = Bun.spawn([fileURLToPath(new URL("../../../gradlew", import.meta.url)), "--console=plain", ...args], {
    cwd: fixture,
    stdout: "pipe",
    stderr: "pipe",
  });
  const [out, errors, code] = await Promise.all([
    new Response(build.stdout).text(),
    new Response(build.stderr).text(),
    build.exited,
  ]);
  return { code, output: out + errors };
}

beforeAll(async () => {
  // `test` finds none, and must not take what serves the calls for one.
  const { code, output } = await gradle("jar", "test", "rexcTestingPrepare", "rexcTestingCheck");
  if (code !== 0) throw new Error(output);
}, buildTimeout);

const openTill = () => openKotlin(createTill, { launch, serves: servesTill });
const openHelpers = () => openKotlin(createHelpers, { launch, serves: servesHelpers });

test("internal functions of a file", async () => {
  await using tickets = await openKotlin(createTicketNumbers, { launch, serves: servesTicketNumbers });
  const numbers = [4, 0x7fffffff, 0xefffffff, 0xf0000000, 0xf0000001];
  const ids = [4, 0x7fffffff, -0x10000001, -0x10000000, -0x0fffffff];
  expect(await Promise.all(ids.map(tickets.ticketNumber))).toEqual(numbers);
  expect(await Promise.all(numbers.map(tickets.ticketId))).toEqual(ids);
});

test("an object keeps its state between calls", async () => {
  await using client = await openTill();
  await using till = await client.Till(10);
  expect(await till.pay({ coins: { Dime: 2 }, note: null, parts: [] })).toBe(2);
  expect(await till.pay({ coins: { Penny: 1 }, note: "two", parts: [{ coins: { Dollar: 3 }, note: null, parts: [] }] })).toBe(6);
  expect(await till.paid()).toBe(6);
  expect(await till.label()).toBeNull();
  await till.setLabel("first");
  expect(await till.label()).toBe("first");
});

test("objects are answers and arguments", async () => {
  await using client = await openTill();
  const [a, b] = await client.ShopCompanion.open(["b", "a"]);
  expect(await a!.label()).toBe("a");
  expect(await a!.same(a!)).toBe(true);
  expect(await a!.same(b!)).toBe(false);
  expect(await (await a!.next()).paid()).toBe(0);
});

test("an exception rejects its call alone, with its cause", async () => {
  await using client = await openTill();
  const till = await client.Till(1);
  const [refund, refused, paid] = await Promise.allSettled([
    till.refund(),
    till.pay({ coins: {}, note: null, parts: [] }),
    till.pay({ coins: { Penny: 1 }, note: null, parts: [] }),
  ]);
  expect(refund).toMatchObject({ status: "rejected", reason: { message: "example.EmptyTill: can't refund" } });
  const error = (refund as PromiseRejectedResult).reason.cause as KotlinError;
  expect(error).toMatchObject({ type: "example.EmptyTill", cause: { type: "java.lang.IllegalStateException", message: "no coins" } });
  expect(error.stack).toContain("Till.kt:");
  expect(refused).toMatchObject({ reason: { cause: { type: "java.lang.IllegalArgumentException", message: "nothing to pay" } } });
  expect(paid).toMatchObject({ value: 1 });
});

test("posted tasks run when the test says so, and an exception's code arrives", async () => {
  await using client = await openKotlin(createQueue, { launch, serves: servesQueue });
  await using queue = await client.Queue();
  await queue.add(1);
  await queue.addTwice(2);
  expect([await queue.waiting(), await queue.ran()]).toEqual([2, []]);
  await queue.run();
  expect([await queue.waiting(), await queue.ran()]).toEqual([1, [1, 2]]);
  await queue.run();
  expect(await queue.ran()).toEqual([1, 2, 3]);
  await expect(client.closed()).rejects.toMatchObject({ cause: { code: "ERR_CLOSED", message: "the shop is closed" } });
});

test("a missing class is an answer too", async () => {
  await using helpers = await openHelpers();
  await expect(helpers.missingClass()).rejects.toThrow("java.lang.NoClassDefFoundError: Lens");
  expect(await helpers.later(1)).toBe(2);
});

test("disposal closes an object, once", async () => {
  await using client = await openTill();
  const till = await client.Till(1);
  {
    await using scoped = till;
    await scoped.setLabel("closed");
  }
  expect(await client.Tills.labels()).toEqual(["closed"]);
  await till[Symbol.asyncDispose]();
  expect(await client.Tills.labels()).toEqual(["closed"]);
  await expect(till.paid()).rejects.toThrow("was disposed or is of another process");
});

test("the end of a client closes what is left, the newest first", async () => {
  const shared = shareKotlin(createTill, { launch, serves: servesTill });
  try {
    {
      await using client = await shared.open();
      for (const label of ["first", "second", "third"]) await (await client.Till(1)).setLabel(label);
      await using scoped = await client.Till(1);
      await scoped.setLabel("scoped");
    }
    await using client = await shared.open();
    expect(await client.Tills.labels()).toEqual(["scoped", "third", "second", "first"]);
  } finally {
    await shared.close();
  }
});

test("each test has a JVM of its own", async () => {
  await using first = await openTill();
  await using second = await openTill();
  const till = await first.Till(1);
  await till[Symbol.asyncDispose]();
  expect(await first.Tills.labels()).toEqual([null]);
  expect(await second.Tills.labels()).toEqual([]);
  // The first object of each, so that only the process tells them apart.
  const other = await second.Till(1);
  await expect(other.same(await first.Till(1))).rejects.toThrow("of another process");
});

test("values arrive as they were", async () => {
  await using helpers = await openHelpers();
  const value = {
    byte: -128,
    short: 32767,
    int: -2147483648,
    long: Number.MAX_SAFE_INTEGER,
    uInt: 4294967295,
    float: 0.04,
    double: 1e-300,
    flag: true,
    char: "é",
    text: 'a "b"\n\\ \u2028 😀',
    ints: [1, 2],
    nothing: null,
  };
  expect(await helpers.echo([value, { ...value, nothing: "Dime" }])).toEqual([value, { ...value, nothing: "Dime" }]);
  // Halves of a surrogate pair, which UTF-8 can't say.
  expect(await helpers.halves("😀")).toEqual(["\ud83d", "\ude00"]);
});

test("a number that one side can't hold is refused", async () => {
  await using helpers = await openHelpers();
  await using tickets = await openKotlin(createTicketNumbers, { launch, serves: servesTicketNumbers });
  await expect(helpers.long("9007199254740992")).rejects.toThrow("the answer is 9007199254740992, which JavaScript doesn't hold exactly");
  expect(await helpers.long("-9007199254740991")).toBe(-Number.MAX_SAFE_INTEGER);
  await expect(tickets.ticketId(2 ** 53)).rejects.toThrow("doesn't hold exactly");
  await expect(tickets.ticketId(Number.NaN)).rejects.toThrow("NaN");
  await expect(tickets.ticketNumber(2 ** 31)).rejects.toThrow("id is 2147483648, which is no Int");
  await expect(tickets.ticketNumber(1.5)).rejects.toThrow("id is 1.5, which is no Int");
  expect(await tickets.ticketNumber(-1)).toBe(0xffffffff);
});

test("a class of the tests stands in for a listener", async () => {
  await using helpers = await openHelpers();
  await using heard = await helpers.Heard();
  await heard.price({ coins: { Dime: 1 }, note: null, parts: [] });
  expect(await heard.all()).toEqual(["price {Dime=1}"]);
});

test("the project's JVM arguments reach the process", async () => {
  await using helpers = await openHelpers();
  expect(await helpers.edition()).toBe("fixture");
});

test("what ends the JVM rejects with what it printed", async () => {
  {
    await using helpers = await openHelpers();
    // Its disposal finds no JVM, and isn't an error of its own.
    await using heard = await helpers.Heard();
    await expect(helpers.failElsewhere()).rejects.toThrow('Exception in thread "worker" java.lang.IllegalStateException: nobody catches this');
    await expect(heard.all()).rejects.toThrow("ended");
  }
  {
    await using helpers = await openHelpers();
    await expect(helpers.overflow(0)).rejects.toThrow("java.lang.StackOverflowError");
  }
  await using helpers = await openHelpers();
  await expect(helpers.quit()).rejects.toThrow("ended (3)");
});

test("a class or a project that isn't built says so", async () => {
  await expect(openKotlin(createTill, { launch, serves: "example.None" })).rejects.toThrow("example.None");
  await expect(openKotlin(createTill, { launch: "none.json", serves: servesTill })).rejects.toThrow("rexcTestingPrepare");
});

test("nothing is called once it is closed", async () => {
  const client = await openTill();
  await client[Symbol.asyncDispose]();
  await expect(client.Till(1)).rejects.toThrow("was closed");
});

test("the project's jar and what it depends on have nothing of the tests", async () => {
  const jar = `${fixture}/build/libs/kotlin-tests-fixture.jar`;
  const names = await Bun.$`unzip -Z1 ${jar}`.text();
  expect(names).toContain("example/Till.class");
  expect(names).not.toMatch(/rexc|\.ts$/im);
  const bytes = Buffer.from(await Bun.$`unzip -p ${jar}`.arrayBuffer()).toString("latin1");
  expect(bytes).toContain("example/Till");
  expect(bytes).not.toMatch(/rexc/i);
  const { code, output } = await gradle("dependencies", "--configuration", "runtimeClasspath");
  expect(code).toBe(0);
  expect(output).toContain("org.jetbrains.kotlin:kotlin-stdlib");
  expect(output).not.toMatch(/dev\.improve|serialization/);
}, buildTimeout);

test("clients that differ from the Kotlin fail the check", async () => {
  const { code, output } = await gradle("rexcTestingCheck", "-Pextra=stale");
  expect(code).not.toBe(0);
  expect(output).toContain("src/stale/kotlin/example/added-commands.gen.ts");
  expect(output).toContain("src/stale/kotlin/example/removed-commands.gen.ts");
  expect(output).toContain("run `gradlew :rexcTestingTypes`");
  expect(output).not.toContain("till-commands.gen.ts");
}, buildTimeout);

test("what can't be opened is refused where it is declared", async () => {
  const { code, output } = await gradle("rexcTestingGenerate", "-Pextra=refused");
  expect(code).not.toBe(0);
  const lines = (await Bun.file(`${fixture}/src/refused/kotlin/example/Refused.kt`).text()).split("\n");
  const at = (text: string) => `Refused.kt:${lines.findIndex((line) => line.includes(text)) + 1} `;
  for (const [declaration, message] of [
    ["hidden()", "`hidden` is private"],
    ["generic(", "`generic` has type parameters"],
    ["extension()", "`extension` is an extension"],
    ["callback(", "`listen` is a `"],
    ["many(", "`values` is a vararg"],
    ["platform(", "`thread` is a `Thread`, which is no plain value"],
    ["keyed(", "`values` is a map whose keys aren't strings or an enum"],
    ["twice(value: String)", "`twice` is opened 2 times"],
    ["member()", "`Unmarked` has no @RexcTest"],
    ["class Secretive", "`Secretive.secret` is private"],
  ] as const)
    expect(output).toContain(`${at(declaration)}${message}`);
}, buildTimeout);
