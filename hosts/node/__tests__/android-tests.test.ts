/** Needs an Android SDK with platform 36 in ANDROID_HOME, and no device: `bun run test:android`. */
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { fileURLToPath } from "node:url";
import { openKotlin, shareKotlin } from "../src/test/index.ts";
import { createShop, servesShop } from "./android-tests-fixture/app/src/main/kotlin/example/app/shop-commands.gen.ts";
import { createPrices, servesPrices } from "./android-tests-fixture/app/src/test/kotlin/example/app/prices-commands.gen.ts";
import { createDiagnostics, servesDiagnostics } from "./android-tests-fixture/src/debug/kotlin/example/diagnostics-commands.gen.ts";
import { createSizes, servesSizes } from "./android-tests-fixture/src/main/kotlin/example/sizes-commands.gen.ts";
import { createMeterTests, servesMeterTests } from "./android-tests-fixture/src/test/kotlin/example/meter-tests-commands.gen.ts";
import { createPictures, servesPictures } from "./android-tests-fixture/src/test/kotlin/example/pictures-commands.gen.ts";

const fixture = fileURLToPath(new URL("android-tests-fixture", import.meta.url));
const launch = `${fixture}/build/rexc-testing/launch.json`;
const buildTimeout = 600_000;
/** Robolectric starts for each. */
const slow = 30_000;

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

async function build(...args: string[]) {
  const { code, output } = await gradle(...args);
  if (code !== 0) throw new Error(output);
  return output;
}

const openPictures = () => openKotlin(createPictures, { launch, serves: servesPictures });

beforeAll(async () => {
  await build("rexcTestingPrepare", "rexcTestingPrepareFreeDebug", "rexcTestingCheck");
  // Robolectric downloads Android's own classes when they are first needed.
  await using _ = await openPictures();
}, buildTimeout);

test("an internal function, and one whose type is generated", async () => {
  await using sizes = await openKotlin(createSizes, { launch, serves: servesSizes });
  expect(await sizes.pixels(10.5, 2)).toBe(21);
  expect(await sizes.level()).toBe("debug".length);
});

test("the variant's own sources", async () => {
  await using diagnostics = await openKotlin(createDiagnostics, { launch, serves: servesDiagnostics });
  expect(await diagnostics.diagnostics()).toBe("debug");
});

test("a flavor of an application", async () => {
  await using shop = await openKotlin(createShop, { launch: `${fixture}/app/build/rexc-testing/launch.json`, serves: servesShop });
  expect(await shop.same({ cents: 5 })).toEqual({ cents: 5 });
});

test("each of otherVariants has a launch file", async () => {
  const answers = [];
  for (const variant of ["", "freeDebug/"]) {
    await using prices = await openKotlin(createPrices, { launch: `${fixture}/app/build/rexc-testing/${variant}launch.json`, serves: servesPrices });
    answers.push([await prices.hasClass("Price"), await prices.hasClass("Receipt")]);
  }
  expect(answers).toEqual([[true, true], [true, false]]);
});

test("without Robolectric it runs as the project's unit tests do", async () => {
  await using client = await openKotlin(createMeterTests, { launch, serves: servesMeterTests });
  await using meter = await client.HeardMeter(10);
  await meter.feed(9);
  expect(await meter.heard()).toEqual([]);
  await meter.feed(12);
  expect(await meter.heard()).toEqual([1, 2]);
  expect(await client.edition()).toBe("fixture");
  // isReturnDefaultValues
  expect(await client.elapsed()).toBe(0);
  expect(await client.canRunRobolectric()).toBe(false);
});

test("Android's classes and a view under Robolectric, on its main thread", async () => {
  await using client = await openPictures();
  expect(await client.isMain()).toBe(true);
  expect(await client.partOf({ left: 10, top: 20, right: 110, bottom: 220 }, 0.5)).toEqual({ left: 35, top: 70, right: 85, bottom: 170 });
  expect(await client.bundled({ a: 1, b: 2 })).toEqual({ a: 1, b: 2 });
  await using picture = await client.PlacedPicture(0.5);
  expect(await picture.layOut(300, 700)).toEqual({ left: 75, top: 175, right: 225, bottom: 525 });
  expect(await picture.layOut(600, 700)).toEqual({ left: 150, top: 175, right: 450, bottom: 525 });
  // isIncludeAndroidResources
  expect(await client.greeting()).toBe("Hello");
  // robolectric.properties: SDK, qualifiers, native graphics
  const [sdk, qualifiers, drawn] = await client.setup();
  expect(sdk).toBe("35");
  expect(qualifiers).toContain("w400dp-h800dp");
  expect(qualifiers).toContain("xhdpi");
  expect(drawn).toBe("true");
}, slow);

test("the main thread's tasks run before the next call, and while a suspend function is waited for", async () => {
  await using client = await openPictures();
  await client.post();
  expect(await client.Counted.posted()).toBe(1);
  const start = performance.now();
  expect(await client.afterMain(200)).toBe(true);
  expect(performance.now() - start).toBeGreaterThan(190);
}, slow);

test("Robolectric's exception, crash and disposal", async () => {
  {
    await using client = await openPictures();
    await expect(client.refuse()).rejects.toThrow("java.lang.IllegalStateException: not now");
    {
      await using _ = await client.PlacedPicture(1);
    }
    expect(await client.Counted.closed()).toBe(1);
    await client.postFailure();
    await expect(client.isMain()).rejects.toThrow('Exception in thread "main" java.lang.IllegalStateException: a task failed');
  }
  await using client = await openPictures();
  expect(await client.Counted.closed()).toBe(0);
  await expect(client.failElsewhere()).rejects.toThrow("nobody catches this");
}, slow);

describe("a shared JVM", () => {
  const pictures = shareKotlin(createPictures, { launch, serves: servesPictures });
  afterAll(() => pictures.close());

  test("gives each test handles of its own, but keeps what Kotlin's objects have", async () => {
    let left;
    {
      await using client = await pictures.open();
      await expect(pictures.open()).rejects.toThrow("still open");
      left = await client.PlacedPicture(1);
      await client.Counted.setPosted(5);
    }
    await expect(left.layOut(1, 1)).rejects.toThrow("was closed");
    const start = performance.now();
    await using client = await pictures.open();
    expect(performance.now() - start).toBeLessThan(1000);
    expect(await client.Counted.posted()).toBe(5);
    expect(await client.isMain()).toBe(true);
    expect(await (await client.PlacedPicture(1)).layOut(8, 8)).toEqual({ left: 0, top: 0, right: 8, bottom: 8 });
  }, slow);

  test("starts again after a crash", async () => {
    {
      await using client = await pictures.open();
      await expect(client.quit()).rejects.toThrow("ended (3)");
    }
    await using client = await pictures.open();
    expect(await client.Counted.posted()).toBe(0);
  }, slow);
});

test("the project's own unit tests don't run what serves the calls", async () => {
  expect(await build("testDebugUnitTest")).toMatch(/BUILD SUCCESSFUL/);
}, buildTimeout);

test("a release and what it depends on have nothing of the tests", async () => {
  await build("assembleRelease", "bundleReleaseAar");
  const aar = `${fixture}/build/outputs/aar/android-tests-fixture-release.aar`;
  expect(await Bun.$`unzip -Z1 ${aar}`.text()).not.toMatch(/rexc|\.ts$/im);
  const folder = `${fixture}/build/unpacked`;
  await Bun.$`rm -rf ${folder} && mkdir -p ${folder} && unzip -q ${aar} -d ${folder}`;
  expect(await Bun.$`unzip -Z1 ${folder}/classes.jar`.text()).not.toMatch(/rexc|\.ts$/im);
  const apk = `${fixture}/app/build/outputs/apk/paid/release/app-paid-release-unsigned.apk`;
  for (const archive of [`${folder}/classes.jar`, apk]) {
    const bytes = Buffer.from(await Bun.$`unzip -p ${archive}`.arrayBuffer()).toString("latin1");
    expect(bytes).toContain("example/Placed");
    // Not "rexc" alone, which is in "UnexpectedCharacterException".
    expect(bytes).not.toMatch(/improve[./]rexc|RexcTest/);
  }
  const output = await build(":dependencies", "--configuration", "releaseRuntimeClasspath");
  expect(output).toContain("org.jetbrains.kotlin:kotlin-stdlib");
  expect(output).not.toMatch(/dev\.improve|serialization|robolectric/);
}, buildTimeout);

test("the clients are those of any variant, and of Kotlin's own plugin", async () => {
  await build(":rexcTestingCheck", "-Pvariant=release", "-Pandroid.onlyEnableUnitTestForTheTestedBuildType=false");
  await build(":rexcTestingCheck", ":compileDebugUnitTestKotlin", "-PoldKotlin", "-Pandroid.builtInKotlin=false", "-Pandroid.newDsl=false");
  const { code, output } = await gradle(":rexcTestingCheck", "-Pvariant=none");
  expect(code).not.toBe(0);
  expect(output).toContain("set rexcTesting { variant } to one of debug, release");
}, buildTimeout);

test("clients that differ from the Kotlin fail the check", async () => {
  const { code, output } = await gradle(":rexcTestingCheck", "-Pextra=stale");
  expect(code).not.toBe(0);
  expect(output).toContain("src/stale/kotlin/example/added-commands.gen.ts");
  expect(output).toContain("src/stale/kotlin/example/removed-commands.gen.ts");
  expect(output).not.toContain("sizes-commands.gen.ts");
}, buildTimeout);
