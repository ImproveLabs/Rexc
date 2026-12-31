/** What is built for a device, without one: `bun run test:android`. */
import { beforeAll, expect, test } from "bun:test";
import { openKotlin } from "../src/test/index.ts";
import { createScore, servesScore } from "./device-tests-fixture/src/main/kotlin/example/board/score-commands.gen.ts";
import { board, build, buildTimeout, fixture, gradle, store } from "./device-fixture.ts";

const contents = async (apk: string) => {
  const names = (await Bun.$`unzip -Z1 ${apk}`.text()).split("\n").filter((name) => name.endsWith(".dex"));
  return Buffer.from(await Bun.$`unzip -p ${apk} ${names}`.arrayBuffer()).toString("latin1");
};

beforeAll(async () => {
  await build("rexcTestingCheck", "rexcTestingPrepare", "rexcTestingDevicePrepare");
}, buildTimeout);

test("an application's launch file has its APK before that of its tests", async () => {
  const launch = await Bun.file(board).json();
  expect(launch).toMatchObject({
    target: "dev.improve.rexc.example.board",
    instrumentation: "dev.improve.rexc.example.board.test/androidx.test.runner.AndroidJUnitRunner",
    apks: [{ package: "dev.improve.rexc.example.board" }, { package: "dev.improve.rexc.example.board.test" }],
  });
  for (const path of [launch.adb, ...launch.apks.map((apk: { file: string }) => apk.file)]) expect(await Bun.file(path).exists()).toBe(true);
  // The app itself has nothing of the tests, also as the variant that is tested.
  const app = await contents(launch.apks[0].file);
  expect(app).toContain("Lexample/board/BoardActivity;");
  expect(app).not.toMatch(/Ldev\/improve\/rexc|RexcTest/);
  const tests = await contents(launch.apks[1].file);
  for (const name of ["example/board/BoardTestsRexcTests", "example/board/ScoreRexcTests", "dev/improve/rexc/testing/RexcDeviceRunnerBuilder"]) {
    expect(tests).toContain(`L${name};`);
  }
});

test("a library runs in the APK of its tests, with the application of their manifest", async () => {
  const launch = await Bun.file(store).json();
  expect(launch.target).toBe("dev.improve.rexc.example.store.test");
  expect(launch.apks).toHaveLength(1);
  expect(await contents(launch.apks[0].file)).toContain("Lexample/store/StoreTestsRexcTests;");
});

test("what the app's own code marks is open to the unit tests too", async () => {
  await using score = await openKotlin(createScore, { launch: `${fixture}/build/rexc-testing/launch.json`, serves: servesScore });
  expect(await score.best([{ name: "a", points: 1 }, { name: "b", points: 3 }])).toEqual({ name: "b", points: 3 });
  await expect(openKotlin(createScore, { launch: `${fixture}/build/rexc-testing/launch.json`, serves: servesScore, serial: "one" }))
    .rejects.toThrow("are for a device");
});

test("a release has nothing of the tests", async () => {
  await build("assembleRelease", ":library:bundleReleaseAar");
  const app = await contents(`${fixture}/build/outputs/apk/release/device-tests-fixture-release-unsigned.apk`);
  expect(app).toContain("Lexample/board/BoardActivity;");
  expect(app).not.toMatch(/Ldev\/improve\/rexc|RexcTest/);
  const folder = `${fixture}/build/unpacked`;
  await Bun.$`rm -rf ${folder} && mkdir -p ${folder} && unzip -q ${fixture}/library/build/outputs/aar/library-release.aar -d ${folder}`;
  expect(await Bun.$`unzip -Z1 ${folder}/classes.jar`.text()).not.toMatch(/rexc|Tests/i);
  const output = await build(":dependencies", "--configuration", "releaseRuntimeClasspath");
  expect(output).not.toMatch(/dev\.improve|serialization|androidx\.test/);
}, buildTimeout);

test("a file of device tests can't ask for Robolectric", async () => {
  const { code, output } = await gradle(":rexcTestingDeviceGenerate", "-Pextra=refused");
  expect(code).not.toBe(0);
  expect(output).toMatch(/Refused\.kt:5 .*remove `robolectric = true`/);
}, buildTimeout);
