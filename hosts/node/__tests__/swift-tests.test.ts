import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { openSwift } from "../src/test/index.ts";
import { createCatalogueProbe, servesCatalogueProbe } from "./swift-tests-fixture/clients/catalogue-probe-commands.gen.ts";
import { createCounterProbe, servesCounterProbe } from "./swift-tests-fixture/clients/counter-probe-commands.gen.ts";
import { createLampProbe, servesLampProbe } from "./swift-tests-fixture/clients/lamp-probe-commands.gen.ts";
import { createRouteProbe, servesRouteProbe } from "./swift-tests-fixture/clients/route-probe-commands.gen.ts";
import { type Box, createShelfProbe, servesShelfProbe } from "./swift-tests-fixture/clients/shelf-probe-commands.gen.ts";

const fixture = fileURLToPath(new URL("swift-tests-fixture", import.meta.url));
const debug = path.join(fixture, ".build/debug");
const bundle = path.join(debug, "DepotTests.xctest");

async function run(command: string[], env: Record<string, string> = {}) {
  const child = Bun.spawn(command, { cwd: fixture, env: { ...process.env, ...env }, stdout: "pipe", stderr: "pipe" });
  const [out, err, status] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ]);
  return { out, err, status };
}

async function build(...args: string[]) {
  const { out, err, status } = await run(["swift", "build", ...args]);
  if (status !== 0) throw new Error(`swift build ${args.join(" ")} failed:\n${out}${err}`);
}

const generate = (...args: string[]) =>
  run([process.execPath, "../../bin/rexc-bun.ts", "swift-tests", ...args], { REXC_MACROS: path.join(debug, "RexcMacros") });

const openLamp = () => openSwift(createLampProbe, { bundle, serves: servesLampProbe });
const openCatalogue = () => openSwift(createCatalogueProbe, { bundle, serves: servesCatalogueProbe });
const openShelf = () => openSwift(createShelfProbe, { bundle, serves: servesShelfProbe });

const box = (label: string, more: Partial<Box> = {}): Box => ({ label, size: "small", parts: [], ...more });

describe.skipIf(process.platform !== "darwin")("Swift", () => {
  beforeAll(() => build("--build-tests"), 900_000);

  describe("calls", () => {
    test("internal members of a type that keeps its state in the process", async () => {
      await using probe = await openLamp();
      expect(await probe.Lamp.held()).toBe(0);
      await probe.Lamp.hold();
      await probe.Lamp.hold();
      expect(await probe.Lamp.held()).toBe(2);
      await probe.Lamp.drop();
      await probe.Lamp.drop();
      await probe.Lamp.drop();
      expect(await probe.Lamp.held()).toBe(0);
    });

    test("two processes share no state", async () => {
      await using one = await openLamp();
      await using other = await openLamp();
      await one.Lamp.hold();
      expect([await one.Lamp.held(), await other.Lamp.held()]).toEqual([1, 0]);
    });

    test("dictionaries, arrays and what is not there", async () => {
      await using probe = await openCatalogue();
      const built = { Lamp: "1", Shelf: "2", core: "59" };
      expect(await probe.Catalogue.differences(built, built)).toEqual([]);
      expect(await probe.Catalogue.differences(built, { Lamp: "9", Door: "3", core: "59" })).toEqual(["Door", "Lamp", "Shelf"]);
      expect(await probe.Catalogue.served("127.0.0.1:1", 1)).toBeNull();
      expect(await probe.Notice.text(["A", "B", "C", "D", "E"])).toBe("Changed: A, B, C and 2 more.");
    });

    test("structs, enums and renamed keys", async () => {
      await using probe = await openShelf();
      await using shelf = await probe.Shelf.make(5);
      const heavy = box("b", { size: "extra-large", "weight-kg": 1.5, parts: [box("c")] });
      expect(await shelf.put(box("a"))).toBe(1);
      expect(await shelf.put(heavy)).toBe(2);
      expect(await shelf.boxes()).toEqual([box("a"), heavy]);
      expect(await shelf.box(1)).toEqual(heavy);
      expect(await shelf.find("none")).toBeNull();
      expect(await probe.sizesByLabel([box("a"), heavy])).toEqual({ a: "small", b: "extra-large" });
      expect(await probe.sizesByLabel([heavy], "small")).toEqual({ b: "small" });
    });

    test("types without a form in JSON of their own, and tuples", async () => {
      await using probe = await openCatalogue();
      const [here, there] = [{ name: "here", at: [1, 0] as [number, number] }, { name: "there", at: [4, 2] as [number, number] }];
      const route = { stops: [here, there], way: "left" as const, isOpen: true };
      expect(await probe.Route.reversed(route)).toEqual({ stops: [there, here], way: "right", isOpen: true });
      expect(await probe.Route.reversed({ stops: [], isOpen: true })).toEqual({ stops: [], isOpen: true });
      expect(await probe.Route.bounds(route)).toEqual({ width: 3, stops: 2, first: "here" });
      expect(await probe.Route.ends(route)).toEqual(["here", there]);
      expect(await probe.Route.ends({ stops: [], isOpen: true })).toEqual([null, null]);
      await using other = await openSwift(createRouteProbe, { bundle, serves: servesRouteProbe });
      expect(await other.stops(route)).toEqual([here, there]);
    });

    test("Apple's types that have a known form in JSON", async () => {
      await using probe = await openShelf();
      expect(await probe.grown([[1, 2], [3, 4]], [10, 20])).toEqual([[1, 2], [13, 24]]);
      const id = crypto.randomUUID().toUpperCase();
      expect(await probe.hashes([id], btoa("four"))).toEqual([id, "4"]);
    });

    test("async, the main actor and an actor", async () => {
      await using probe = await openShelf();
      expect(await probe.ticks(3)).toBe(3);
      expect([await probe.visit(), await probe.visit()]).toEqual([1, 2]);
      await using vault = await probe.Vault.create("1234");
      expect([await vault.open("0"), await vault.open("1234")]).toEqual([false, true]);
      expect([await vault.code(), await vault.opened()]).toEqual(["1234", 1]);

      await using catalogue = await openCatalogue();
      await using notice = await catalogue.Notice.create();
      await notice.show(["Lamp"]);
      expect(await notice.settled()).toEqual(["Lamp"]);
    });
  });

  describe("objects", () => {
    test("keep their state, a struct's too", async () => {
      await using probe = await openShelf();
      await using ledger = await probe.Ledger.create("me");
      await using other = await probe.Ledger.create("you");
      expect([await ledger.add(2), await ledger.add(3), await other.add(1)]).toEqual([2, 5, 1]);
      expect([await ledger.owner(), await ledger.total()]).toEqual(["me", 5]);
    });

    test("are arguments, and may be missing from an answer", async () => {
      await using probe = await openShelf();
      await using shelf = await probe.Shelf.make(3);
      await using other = await probe.Shelf.labelled(["a", "b"]);
      await shelf.take(other!);
      expect((await shelf.boxes()).map(({ label }) => label)).toEqual(["a", "b"]);
      expect(await other!.boxes()).toEqual([]);
      expect(await probe.Shelf.labelled([])).toBeNull();
      await shelf.setNote("full");
      expect(await shelf.note()).toBe("full");
      await shelf.setNote(null);
      expect(await shelf.note()).toBeNull();
    });

    test("are freed when they are disposed", async () => {
      await using probe = await openShelf();
      const kept = await probe.Shelf.make(1);
      {
        await using _gone = await probe.Shelf.make(1);
        expect(await probe.Shelf.living()).toBe(2);
      }
      expect(await probe.Shelf.living()).toBe(1);
      await kept[Symbol.asyncDispose]();
      await kept[Symbol.asyncDispose]();
      expect(await probe.Shelf.living()).toBe(0);
      await expect(kept.boxes()).rejects.toThrow("got a Shelf that was disposed");
    });

    test("of another process are refused", async () => {
      await using one = await openShelf();
      await using two = await openShelf();
      await using shelf = await one.Shelf.make(1);
      await using foreign = await two.Shelf.make(1);
      await expect(shelf.take(foreign)).rejects.toThrow("of another process");
    });
  });

  describe("errors", () => {
    test("reject their call alone", async () => {
      await using probe = await openShelf();
      await using shelf = await probe.Shelf.make(0);
      const [refused, full, echoed] = await Promise.allSettled([probe.refuse(7), shelf.put(box("a")), probe.echo(1)]);
      expect(refused).toMatchObject({ status: "rejected", reason: { cause: { code: 7, reason: "closed" } } });
      expect(full).toMatchObject({ status: "rejected", reason: { cause: 'Overloaded(label: "a")' } });
      expect(echoed).toMatchObject({ value: 1 });
    });

    test("a crash rejects with what it said, and objects are still disposed", async () => {
      await using probe = await openShelf();
      await using _shelf = await probe.Shelf.make(1);
      const crashed = probe.crash("out of shelves");
      await expect(crashed).rejects.toThrow("out of shelves");
      await expect(crashed).rejects.toThrow("before the crash");
      await expect(probe.echo(1)).rejects.toThrow("ended (SIGTRAP)");
    });

    test("a number that the other side doesn't hold exactly is refused both ways", async () => {
      await using probe = await openShelf();
      expect(await probe.echo(Number.MAX_SAFE_INTEGER)).toBe(Number.MAX_SAFE_INTEGER);
      expect(await probe.echo(-Number.MAX_SAFE_INTEGER)).toBe(-Number.MAX_SAFE_INTEGER);
      expect(await probe.power(52)).toBe(2 ** 52);
      await expect(probe.power(53)).rejects.toThrow("9007199254740992, which JavaScript doesn't hold exactly");
      await expect(probe.echo(2 ** 53)).rejects.toThrow("doesn't hold exactly");
      await expect(probe.echo(1.5)).rejects.toThrow("`value` of echo is not Int");
      await expect(probe.fraction(0)).rejects.toThrow("JSON can't say what fraction answers");
      await expect(probe.half(Number.NaN)).rejects.toThrow("NaN");
      expect(await probe.half(3)).toBe(1.5);
    });

    test("a test that isn't in the bundle, and a bundle that isn't built, say so", async () => {
      await expect(openSwift(createLampProbe, { bundle, serves: "None/testServes" })).rejects.toThrow("ended");
      await expect(openSwift(createLampProbe, { bundle: `${bundle}s`, serves: servesLampProbe })).rejects.toThrow("is missing");
    });
  });

  describe("Mac Catalyst", () => {
    const catalyst = path.join(fixture, ".build/out/Products/Debug-maccatalyst/CounterTests.xctest");
    const openCounter = () => openSwift(createCounterProbe, { bundle: catalyst, serves: servesCounterProbe, catalyst: true });

    beforeAll(() => build("--build-tests", "--triple", `${process.arch === "arm64" ? "arm64" : "x86_64"}-apple-ios18.0-macabi`), 900_000);

    test("code that needs UIKit", async () => {
      await using probe = await openCounter();
      await using counter = await probe.Counter.create("apples");
      expect(await counter.text()).toBe("apples");
      const [width, height] = await counter.size([0, 0, 0, 0]);
      expect(width).toBeGreaterThan(20);
      expect(height).toBeGreaterThan(10);
      expect(await counter.size([1, 2, 3, 4])).toEqual([width + 6, height + 4]);
      expect(await probe.Counter.centered([60, 80], [100, 100])).toEqual([10, 20, 10, 20]);
      expect(await probe.Counter.place()).toBe("Catalyst");
    });

    test("a bundle for Catalyst that is opened as one for macOS says so", async () => {
      await expect(openSwift(createCounterProbe, { bundle: catalyst, serves: servesCounterProbe })).rejects.toThrow("ended");
    });
  });

  test("a release build of the library has nothing of the tests", async () => {
    await build("-c", "release", "--product", "Depot");
    const library = fs.readFileSync(path.join(fixture, ".build/release/libDepot.dylib"));
    const tests = fs.readFileSync(path.join(bundle, "Contents/MacOS/DepotTests"));
    expect(library.includes("Shelf")).toBeTrue();
    for (const name of ["Rexc", "REXC_TEST_SOCKET", "Probe", "sizesByLabel"]) {
      expect({ name, inTests: tests.includes(name), inLibrary: library.includes(name) }).toEqual({
        name,
        inTests: true,
        inLibrary: false,
      });
    }
  }, 600_000);
});

describe.skipIf(process.platform !== "darwin")("the generator", () => {
  const folder = path.join(fixture, ".build/generator");
  const tests = path.join(folder, "Tests");
  const sources = path.join(folder, "Sources");
  const args = ["--tests", tests, "--sources", sources];

  beforeAll(() => build("--target", "RexcTesting"), 900_000);
  afterAll(() => fs.rmSync(folder, { recursive: true, force: true }));

  function write(probe: string, tested = "") {
    fs.rmSync(folder, { recursive: true, force: true });
    for (const it of [tests, sources]) fs.mkdirSync(it, { recursive: true });
    fs.writeFileSync(path.join(tests, "PartProbe.swift"), probe);
    fs.writeFileSync(path.join(sources, "Part.swift"), tested);
  }

  const swift = () => fs.readFileSync(path.join(tests, "PartProbe.gen.swift"), "utf8");

  test("the committed files are what it writes", async () => {
    const committed = ["--tests", "Tests/DepotTests", "--sources", "Sources/Depot", "--typescript", "clients", "--check"];
    expect(await generate(...committed)).toMatchObject({ status: 0, err: "" });
    const counter = ["--tests", "Tests/CounterTests", "--sources", "Sources/Counter", "--typescript", "clients", "--check"];
    expect(await generate(...counter, "--catalyst")).toMatchObject({ status: 0, err: "" });
    // On macOS nothing of it is there.
    expect((await generate(...counter)).status).toBe(1);
  });

  test("--check finds what is out of date, and what is marked no more is removed", async () => {
    write("@RexcTest func part() -> Int { 1 }");
    expect((await generate(...args, "--check")).err).toContain("PartProbe.gen.swift");
    expect(fs.readdirSync(tests)).toEqual(["PartProbe.swift"]);
    expect((await generate(...args)).status).toBe(0);
    expect(fs.readdirSync(tests).sort()).toEqual(["PartProbe.gen.swift", "PartProbe.swift", "part-probe-commands.gen.ts"]);
    expect((await generate(...args, "--check")).status).toBe(0);

    fs.writeFileSync(path.join(tests, "PartProbe.swift"), "@RexcTest func part() -> String { \"\" }");
    const stale = await generate(...args, "--check");
    expect(stale.status).toBe(1);
    expect(stale.err).toContain("part-probe-commands.gen.ts");
    expect(stale.err).not.toContain("PartProbe.gen.swift");

    fs.writeFileSync(path.join(tests, "PartProbe.swift"), "func part() -> Int { 1 }");
    expect((await generate(...args)).status).toBe(0);
    expect(fs.readdirSync(tests)).toEqual(["PartProbe.swift"]);
  });

  test("it replaces no file that it didn't write", async () => {
    write("@RexcTest func part() {}");
    fs.writeFileSync(path.join(tests, "PartProbe.gen.swift"), "// mine");
    expect((await generate(...args)).err).toContain("would replace this one");
    expect(swift()).toBe("// mine");
  });

  test("the files can have other names", async () => {
    write("@RexcTest func part() {}");
    const named = [...args, "--swift-file", "-{name}.swift", "--typescript-file", "-{name}.ts"];
    expect(await generate(...named)).toMatchObject({ status: 0, err: "" });
    const written = ["-PartProbe.swift", "-part-probe-commands.ts", "PartProbe.swift"];
    expect(fs.readdirSync(tests).sort()).toEqual(written);
    expect((await generate(...named, "--check")).status).toBe(0);
    // Under another name the old ones are gone.
    expect((await generate(...args)).status).toBe(0);
    expect(fs.readdirSync(tests).sort()).toEqual(["PartProbe.gen.swift", "PartProbe.swift", "part-probe-commands.gen.ts"]);
    expect((await generate(...args, "--swift-file", "{name}.swift")).err).toContain("`--swift-file` is a file's name");
  });

  test("a type is given its JSON in one file, and only what is asked of it", async () => {
    write("@RexcTest func a() -> P { P() }\n@RexcTest func b(_ e: E) {}", "struct P { let c = 1 }\nenum E: String { case a }");
    fs.writeFileSync(path.join(tests, "QartProbe.swift"), "@RexcTest func c() -> P { P() }\n@RexcTest func d() -> E { .a }");
    expect(await generate(...args)).toMatchObject({ status: 0, err: "" });
    const conformances = (text: string) => text.match(/^extension .*/gm);
    expect(conformances(swift())).toEqual(["extension P: Encodable {", "extension E: Decodable {}"]);
    expect(conformances(fs.readFileSync(path.join(tests, "QartProbe.gen.swift"), "utf8"))).toEqual(["extension E: Encodable {}"]);
  });

  test("what is under `#if` stays under it", async () => {
    write("#if canImport(AppKit) && DEBUG\n@RexcTest func part() {}\n#endif\n#if os(iOS)\n@RexcTest func other(_: () -> Void) {}\n#endif");
    expect(await generate(...args)).toMatchObject({ status: 0, err: "" });
    expect(swift()).toMatch(/\n#if canImport\(AppKit\) && DEBUG\nimport Foundation\n[^]*\n#endif\n$/);
  });

  test.each([
    ["a closure", "@RexcTest func a(_ body: () -> Void) {}", "", "1:26: error: a test can't pass or get a closure"],
    ["a tuple as an argument", "@RexcTest func a(_ b: (Int, Int)) {}", "", "a tuple is an answer by itself"],
    ["a tuple in an array", "@RexcTest func a() -> [(Int, Int)] { [] }", "", "a tuple is an answer by itself"],
    ["a tuple that may be missing", "@RexcTest func a() -> (Int, Int)? { nil }", "", "a tuple is an answer by itself"],
    ["a tuple with one name", "@RexcTest func a() -> (b: Int, Int) { (1, 2) }", "", "name all of them, or none"],
    ["inout", "@RexcTest func a(_ b: inout Int) {}", "", "`inout`"],
    ["a generic function", "@RexcTest func a<T>(_ b: T) {}", "", "a generic function"],
    ["many arguments", "@RexcTest func a(_ b: Int...) {}", "", "variable number"],
    ["an optional optional", "@RexcTest func a() -> Int?? { 1 }", "", "one null"],
    ["a date", "import Foundation\n@RexcTest func a() -> Date { Date() }", "", "2:23: error: a `Date`"],
    ["an unknown type", "@RexcTest func a() -> Elsewhere { fatalError() }", "", "`Elsewhere` is not in the sources"],
    ["a private function", "@RexcTest private func a() {}", "", "private to its file"],
    ["a private type", "private struct P: Codable {}\n@RexcTest func a(_ p: P) {}", "", "`P` is private"],
    ["a struct that hides something", "@RexcTest func a() -> P { P() }", "struct P { private var b = 1 }", "its `b` is private"],
    ["a struct that is made of something else", "@RexcTest func a(_ p: P) {}", "struct P { var b: Int\ninit(c: Int) { b = c } }", "no initializer takes just its properties"],
    ["a field that can't be passed", "@RexcTest func a() -> P { P() }", "struct P: Codable {\n  var d: D\n}\nclass D {}", "Part.swift:2:10: error: `D` is no value"],
    ["a struct that writes itself", "@RexcTest func a() -> P { P() }", "struct P: Codable { func encode(to e: Encoder) {} }", "writes its own JSON"],
    ["an enum with values", "@RexcTest func a() -> E { .a(1) }", "enum E: Codable { case a(Int) }", "without `String` raw values"],
    ["a class that isn't opened", "@RexcTest func a() -> C { C() }", "class C {}", "open it in this file with `@RexcTest extension C {}`"],
    ["handles inside a value", "@RexcTest func a() -> [C] { [] }\n@RexcTest extension C {}", "class C { var a = 1 }", "not inside another value"],
    ["dictionaries by other keys", "@RexcTest func a() -> [Bool: Int] { [:] }", "", "`String` or `Int` keys"],
    ["one name twice", "@RexcTest func a() {}\n@RexcTest func a(_ b: Int) {}", "", "two members that TypeScript calls `a`"],
    ["a promise's name", "@RexcTest func then() {}", "", "takes what has one for a promise"],
    ["a member that isn't there", "@RexcTest(only: \"b\") extension C {}", "enum C { static func a() {} }", "has no `b`"],
    ["a type that nothing makes", "@RexcTest extension C {}", "class C { private init() {}\nfunc a() {} }", "nothing gives a test a `C`"],
    ["a type of another module", "@RexcTest extension String {}", "", "`String` is not in the sources"],
    ["an unknown property type", "@RexcTest extension C {}", "enum C { static let a = make() }", "write it: `a: Type`"],
    ["two conditions", "#if DEBUG\n@RexcTest func a() {}\n#endif\n@RexcTest func b() {}", "", "different `#if`s"],
  ])("refuses %s", async (_name, probe, tested, message) => {
    write(probe, tested);
    const { err, status } = await generate(...args);
    expect(err).toContain(message);
    expect(err).toContain("fix: ");
    expect(status).toBe(1);
    expect(fs.readdirSync(tests)).toEqual(["PartProbe.swift"]);
  });
});
