/** `openKotlin` on a device, against a fake `adb`: what it starts, refuses, says and leaves. Needs no device and no Android SDK. */
import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { explainLog } from "../src/test/device.ts";
import { installKotlin, openKotlin, type RexcCall, shareKotlin } from "../src/test/index.ts";
import { serveAdb } from "./fake-adb/server.ts";

// A socket's path has room for about 100 characters.
const root = fs.mkdtempSync(path.join(os.tmpdir(), "adb-"));
const at = (...names: string[]) => path.join(root, ...names);
const launch = at("device.json");
const serves = "example.Tests";
const create = (call: RexcCall) => ({ call: (command: string, args = {}) => call(command, args) });
const open = () => openKotlin(create, { launch, serves });
const calls = () => fs.readFileSync(at("calls"), "utf8").split("\n").filter(Boolean);
const changed = ["FAKE_ADB", "ANDROID_SERIAL", "ANDROID_ADB_SERVER_PORT", "ANDROID_ADB_SERVER_ADDRESS", "ADB_SERVER_SOCKET"];
const before = changed.map((name) => [name, process.env[name]] as const);
let server: Awaited<ReturnType<typeof serveAdb>>;

beforeAll(async () => {
  server = await serveAdb(root);
  for (const name of changed) delete process.env[name];
  process.env["FAKE_ADB"] = root;
  process.env["ANDROID_ADB_SERVER_PORT"] = `${server.port}`;
});

afterAll(() => {
  server.close();
  for (const [name, value] of before) {
    if (value === undefined) delete process.env[name];
    else process.env[name] = value;
  }
  fs.rmSync(root, { recursive: true });
});

beforeEach(async () => {
  fs.rmSync(root, { recursive: true });
  fs.mkdirSync(at("installed"), { recursive: true });
  fs.mkdirSync(at("built"));
  fs.writeFileSync(at("devices"), "one\tdevice\ntwo\toffline\n");
  fs.writeFileSync(at("built", "example.app.apk"), "app 1");
  fs.writeFileSync(at("built", "example.app.test.apk"), "tests 1");
  fs.writeFileSync(launch, JSON.stringify({
    adb: fileURLToPath(new URL("fake-adb/adb.ts", import.meta.url)),
    apks: ["example.app", "example.app.test"].map((name) => ({ package: name, file: at("built", `${name}.apk`) })),
    target: "example.app",
    instrumentation: "example.app.test/runner",
  }));
  process.env["ANDROID_SERIAL"] = "one";
  await installKotlin({ launch });
  fs.writeFileSync(at("calls"), "");
});

afterEach(() => {
  expect(fs.readdirSync(root).filter((name) => name.startsWith("running-"))).toEqual([]);
  expect(fs.readdirSync(os.tmpdir()).filter((name) => name.startsWith("rexc-one-"))).toEqual([]);
});

test("a value, state across calls, an error and the end", async () => {
  {
    await using client = await open();
    expect(await client.call("echo", { text: "it's ü\n" })).toBe("it's ü\n");
    expect(await client.call("count")).toBe(1);
    expect(await client.call("count")).toBe(2);
    await expect(client.call("other")).rejects.toThrow("java.lang.IllegalStateException: not now");
    expect(await client.call("count")).toBe(3);
  }
  expect(calls().at(-1)).toBe("-s one shell am force-stop 'example.app'; am force-stop 'example.app.test'");
  await using client = await open();
  expect(await client.call("count")).toBe(1);
});

test("the instrumentation gets the class, its builder and the arguments", async () => {
  await using client = await openKotlin(create, { launch, serves, arguments: { url: "http://a?b=c d&e" } });
  expect(await client.call("extras")).toMatchObject({
    url: "http://a?b=c d&e",
    class: serves,
    runnerBuilder: "dev.improve.rexc.testing.RexcDeviceRunnerBuilder",
  });
  await expect(openKotlin(create, { launch, serves, arguments: { class: "a" } })).rejects.toThrow("`class` is taken");
  await expect(openKotlin(create, { launch, serves, env: { A: "1" } })).rejects.toThrow("use `arguments`");
});

test("the device is never a guess", async () => {
  delete process.env["ANDROID_SERIAL"];
  await expect(open()).rejects.toThrow("which device? Set ANDROID_SERIAL or `serial`. Attached: one (device), two (offline)");
  await expect(installKotlin({ launch })).rejects.toThrow("which device?");
  await expect(openKotlin(create, { launch, serves, serial: "two" })).rejects.toThrow("two isn't connected");
  await using client = await openKotlin(create, { launch, serves, serial: "one" });
  expect(await client.call("count")).toBe(1);
});

test("only an APK that differs is installed, and a test refuses one", async () => {
  expect(await installKotlin({ launch })).toEqual([]);
  expect(calls().some((call) => call.includes(" install "))).toBe(false);
  fs.writeFileSync(at("built", "example.app.test.apk"), "tests, second");
  await expect(open()).rejects.toThrow("example.app.test on one isn't what was built last: call installKotlin");
  expect(await installKotlin({ launch })).toEqual(["example.app.test"]);
  await using client = await open();
  // Installed by something else meanwhile.
  fs.writeFileSync(at("installed", "example.app"), "another app");
  await client[Symbol.asyncDispose]();
  await expect(open()).rejects.toThrow("example.app on one isn't");
});

test("a refused installation says what would delete data, and doesn't do it", async () => {
  fs.writeFileSync(at("built", "example.app.apk"), "app, signed by another");
  fs.writeFileSync(at("refuses"), "INSTALL_FAILED_UPDATE_INCOMPATIBLE");
  await expect(installKotlin({ launch })).rejects.toThrow("run `adb -s one uninstall example.app`");
  expect(calls().some((call) => call.startsWith("-s one uninstall"))).toBe(false);
});

test("a crash rejects with the log's reason, and nothing is left", async () => {
  fs.writeFileSync(at("log"), [
    "12-31 10:00:00.000  4242  4242 I Board   : about to fail",
    "12-31 10:00:00.100  4242  4250 E AndroidRuntime: FATAL EXCEPTION: main",
    "12-31 10:00:00.100  4242  4250 E AndroidRuntime: java.lang.IllegalStateException: a task failed",
    "12-31 10:00:00.100   999   999 E AndroidRuntime: another app",
  ].join("\n"));
  await using client = await open();
  const error = await client.call("crash").then(() => undefined, (error: Error) => error);
  expect(error?.message).toContain("shortMsg=Process crashed.");
  expect(error?.message).toContain("java.lang.IllegalStateException: a task failed");
  expect(error?.message).toContain("Board: about to fail");
  expect(error?.message).not.toContain("another app");
  expect(error?.message).not.toContain("INSTRUMENTATION_STATUS");
  await expect(client.call("count")).rejects.toThrow("a task failed");
});

test("a lost device is named", async () => {
  await using client = await open();
  await expect(client.call("vanish")).rejects.toThrow("one is no longer connected (error: device not found)");
});

test("an instrumentation that doesn't start", async () => {
  await expect(openKotlin(create, { launch, serves: "example.Missing" })).rejects.toThrow("INSTRUMENTATION_FAILED");
});

test("an app serves one client at a time", async () => {
  await using _ = await open();
  await expect(open()).rejects.toThrow("still serves another client");
  await expect(installKotlin({ launch })).rejects.toThrow("still serves another client");
});

test("another test run's app isn't taken, unless that run is over", async () => {
  const file = path.join(os.tmpdir(), "rexc-one-example.app.lock");
  fs.writeFileSync(file, `${process.ppid}`);
  await expect(open()).rejects.toThrow(`serves the tests of process ${process.ppid}`);
  const over = Bun.spawnSync(["true"]);
  fs.writeFileSync(file, `${over.pid}`);
  await using client = await open();
  expect(await client.call("count")).toBe(1);
});

test("the app ends with a test run that is killed", async () => {
  const module = JSON.stringify(fileURLToPath(new URL("../src/test/index.ts", import.meta.url)));
  const run = Bun.spawn(["bun", "-e", `
    const { openKotlin } = await import(${module});
    const client = await openKotlin((call) => ({ call }), { launch: ${JSON.stringify(launch)}, serves: "${serves}" });
    console.log(await client.call("processId", {}));
    setInterval(() => {}, 1000);
  `], { env: process.env, stdout: "pipe", stderr: "inherit" });
  const reader = run.stdout.getReader();
  const app = Number(new TextDecoder().decode((await reader.read()).value));
  expect(app).toBeGreaterThan(0);
  run.kill("SIGKILL");
  await run.exited;
  const isRunning = () => {
    try {
      return process.kill(app, 0);
    } catch {
      return false;
    }
  };
  while (isRunning()) await Bun.sleep(10);
  fs.rmSync(path.join(os.tmpdir(), "rexc-one-example.app.lock"));
});

test("a shared process keeps what Kotlin has, and starts again after a crash", async () => {
  const shared = shareKotlin(create, { launch, serves });
  const next = async () => {
    await using client = await shared.open();
    return await client.call("count");
  };
  try {
    expect(await next()).toBe(1);
    expect(await next()).toBe(2);
    {
      await using client = await shared.open();
      await expect(client.call("crash")).rejects.toThrow("Process crashed");
    }
    expect(await next()).toBe(1);
    expect(calls().filter((call) => call.includes("am instrument"))).toHaveLength(2);
  } finally {
    await shared.close();
  }
});

test("the log's reasons: an ANR, native code and Android itself", () => {
  const log = [
    "12-31 10:00:00.000  500  510 E ActivityManager: ANR in example.app (example.app/.Main)",
    "12-31 10:00:00.000  500  510 E ActivityManager: Reason: Input dispatching timed out",
    "12-31 10:00:00.001  500  510 E ActivityManager: ANR in example.application",
    "12-31 10:00:00.200  700  700 F DEBUG   : pid: 4242, tid: 4250, name: main  >>> example.app <<<",
    "12-31 10:00:00.200  700  700 F DEBUG   : signal 6 (SIGABRT)",
    "12-31 10:00:00.200  701  701 F DEBUG   : pid: 42421, tid: 1, name: main  >>> other <<<",
    "12-31 10:00:00.300  500  520 I ActivityManager: Killing 4242:example.app/u0a1 (adj 0): user request after error",
  ].join("\n");
  expect(explainLog(log, "example.app", "4242")).toBe([
    "ANR in example.app (example.app/.Main)",
    "Reason: Input dispatching timed out",
    "pid: 4242, tid: 4250, name: main  >>> example.app <<<",
    "signal 6 (SIGABRT)",
    "Killing 4242:example.app/u0a1 (adj 0): user request after error",
  ].join("\n"));
});

test("a server of adb that isn't there", async () => {
  const taken = net.createServer();
  await new Promise<void>((resolve) => taken.listen(0, "127.0.0.1", resolve));
  const { port } = taken.address() as net.AddressInfo;
  await new Promise((resolve) => taken.close(resolve));
  process.env["ADB_SERVER_SOCKET"] = `tcp:127.0.0.1:${port}`;
  try {
    await expect(open()).rejects.toThrow("ECONNREFUSED");
  } finally {
    delete process.env["ADB_SERVER_SOCKET"];
  }
});
