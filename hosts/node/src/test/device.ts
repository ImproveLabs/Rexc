/** Kotlin on a device: its APKs, the process that `am instrument` starts, and the way to its socket (REXC.md, "Tests in TypeScript"). */
import { execFile } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { promisify } from "node:util";
import type { Program } from "./session.ts";

export interface DeviceOptions {
  /** The device, as `adb devices` names it. `ANDROID_SERIAL` unless it is given, and never a guess. */
  readonly serial?: string;
  /** For a device: what Kotlin reads with `InstrumentationRegistry.getArguments()`. */
  readonly arguments?: Readonly<Record<string, string>>;
}

export interface DeviceTests {
  /** `build/rexc-testing/device.json` of the project, which the Gradle task `rexcTestingDevicePrepare` writes. */
  readonly launch: string;
  /** The device, as `adb devices` names it. `ANDROID_SERIAL` unless it is given, and never a guess. */
  readonly serial?: string;
}

interface Apk {
  readonly package: string;
  readonly file: string;
}

interface DeviceLaunch {
  readonly adb: string;
  /** The app under test before its tests. */
  readonly apks: readonly Apk[];
  /** The package in whose process the tests run. */
  readonly target: string;
  readonly instrumentation: string;
}

export interface Device {
  readonly adb: string;
  readonly serial: string;
}

/** Android's own start of a large debuggable app can take most of it. */
const startTimeout = 60_000;
const commandTimeout = 20_000;
const installTimeout = 600_000;
const run = promisify(execFile);

export const isDeviceLaunch = (launch: object): launch is DeviceLaunch => "instrumentation" in launch;

/**
 * Installs the APKs that differ from those on the device, with all permissions that they ask for, and answers the packages that it
 * installed. It belongs before the tests: they refuse to run against other APKs.
 */
export async function installKotlin({ launch, serial }: DeviceTests): Promise<string[]> {
  if (!fs.existsSync(launch)) throw new Error(`${launch} is missing: run the project's Gradle task rexcTestingDevicePrepare`);
  const parsed = JSON.parse(fs.readFileSync(launch, "utf8")) as object;
  if (!isDeviceLaunch(parsed)) throw new Error(`${launch} is for a JVM, where nothing is installed`);
  const device = await findDevice(parsed.adb, serial);
  const unlock = lock(device, parsed.target);
  try {
    const old = await differing(device, parsed.apks);
    for (const apk of old) {
      try {
        await adb(device, ["install", "-r", "-t", "-g", apk.file], installTimeout);
      } catch (error) {
        // Nothing is uninstalled for it: that would delete an app's data.
        const fix = /UPDATE_INCOMPATIBLE|VERSION_DOWNGRADE/.test(String(error))
          ? `\nThe installed one has another signature or a later version: if its data may go, run \`adb -s ${device.serial} uninstall ${apk.package}\``
          : "";
        throw new Error(`${apk.package} can't be installed on ${device.serial}: ${messageOf(error)}${fix}`);
      }
    }
    const left = await differing(device, old);
    if (left.length > 0) throw new Error(`${namesOf(left)} on ${device.serial} still differs after its installation`);
    return old.map((apk) => apk.package);
  } finally {
    unlock();
  }
}

export async function deviceProgram(
  launch: DeviceLaunch,
  { serves, serial, arguments: given = {} }: DeviceOptions & { readonly serves: string },
  isShared: boolean,
): Promise<Pick<Program, "command" | "args" | "remote">> {
  for (const name in given) {
    if (["class", "runnerBuilder", "rexcSocket", "rexcShared"].includes(name)) throw new Error(`the argument \`${name}\` is taken`);
  }
  const device = await findDevice(launch.adb, serial);
  const unlock = lock(device, launch.target);
  try {
    const old = await differing(device, launch.apks);
    if (old.length > 0) {
      throw new Error(`${namesOf(old)} on ${device.serial} isn't what was built last: call installKotlin, or run \`rexc kotlin-install\`, before the tests`);
    }
    // Only what is logged from now on can be the reason of its end.
    const since = (await adb(device, ["shell", "date +%s"])).trim();
    const name = `rexc-${randomUUID()}`;
    const all = {
      ...given,
      class: serves,
      runnerBuilder: "dev.improve.rexc.testing.RexcDeviceRunnerBuilder",
      rexcSocket: name,
      ...(isShared ? { rexcShared: "1" } : {}),
    };
    const extras = Object.entries(all).map(([key, value]) => `-e ${quoted(key)} ${quoted(value)}`);
    let processId = "";
    /** Ends with this process, whatever ends it, and the app's process ends with it. */
    let first: net.Socket | undefined;
    return {
      command: device.adb,
      args: ["-s", device.serial, "shell", `am instrument -w -r ${extras.join(" ")} ${quoted(launch.instrumentation)}`],
      remote: {
        startTimeout,
        isReady(line) {
          processId ||= /^INSTRUMENTATION_STATUS: rexcServes=(\d+)/.exec(line)?.[1] ?? "";
          return processId !== "";
        },
        async connect() {
          first ??= await connect(device, name);
          return connect(device, name);
        },
        explain: async (output) => [withoutStatus(output), await reason(device, launch.target, processId, since)].filter(Boolean).join("\n"),
        async stop() {
          first?.destroy();
          const packages = [...new Set([launch.target, ...launch.apks.map((apk) => apk.package)])];
          // A device that is gone has ended it by itself.
          await adb(device, ["shell", packages.map((name) => `am force-stop ${quoted(name)}`).join("; ")]).catch(() => {});
          unlock();
        },
      },
    };
  } catch (error) {
    unlock();
    throw error;
  }
}

/** One word for the device's shell. */
export const quoted = (text: string) => `'${text.replaceAll("'", `'\\''`)}'`;

const namesOf = (apks: readonly Apk[]) => apks.map((apk) => apk.package).join(" and ");

function messageOf(error: unknown): string {
  const { stdout, stderr, message } = error as Error & { stdout?: string; stderr?: string };
  return `${stderr ?? ""}${stdout ?? ""}`.trim() || message;
}

export async function adb({ adb, serial }: Device, args: readonly string[], timeout = commandTimeout): Promise<string> {
  const { stdout } = await run(adb, ["-s", serial, ...args], { timeout, killSignal: "SIGKILL", maxBuffer: 64 << 20 });
  return stdout;
}

export async function findDevice(command: string, given: string | undefined): Promise<Device> {
  const serial = given || process.env["ANDROID_SERIAL"];
  const { stdout } = await run(command, ["devices"], { timeout: commandTimeout });
  const states = new Map(stdout.split("\n").slice(1).flatMap((line) => {
    const [name, state] = line.trim().split("\t");
    return name && state ? [[name, state] as const] : [];
  }));
  const attached = [...states].map(([name, state]) => `${name} (${state})`).join(", ") || "none";
  if (!serial) throw new Error(`which device? Set ANDROID_SERIAL or \`serial\`. Attached: ${attached}`);
  if (states.get(serial) !== "device") throw new Error(`${serial} isn't connected. Attached: ${attached}`);
  return { adb: command, serial };
}

/** A process of an app ends the other one, so each app of a device serves one client at a time, also of another test run. */
function lock({ serial }: Device, target: string): () => void {
  const file = path.join(os.tmpdir(), `rexc-${serial.replace(/[^\w.-]/g, "_")}-${target}.lock`);
  for (;;) {
    try {
      fs.writeFileSync(file, `${process.pid}`, { flag: "wx" });
      return () => fs.rmSync(file, { force: true });
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
    }
    const holder = Number(fs.readFileSync(file, "utf8"));
    if (holder === process.pid) throw new Error(`${target} on ${serial} still serves another client, and an app can serve only one at a time`);
    if (isAlive(holder)) throw new Error(`${target} on ${serial} serves the tests of process ${holder}`);
    fs.rmSync(file, { force: true });
  }
}

function isAlive(process_: number): boolean {
  if (!process_) return false;
  try {
    process.kill(process_, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === "EPERM";
  }
}

/** By their path and time, which are others after each installation. */
const installedHashes = new Map<string, string>();
const builtHashes = new Map<string, string>();

/** Those that the device has not, or not in this version. */
async function differing(device: Device, apks: readonly Apk[]): Promise<Apk[]> {
  if (apks.length === 0) return [];
  // `pm path` names the base APK first.
  const find = (name: string) => `f=$(pm path ${quoted(name)} | head -n 1); f=\${f#package:}; [ -n "$f" ] && stat -c '%Y %n' "$f" || echo`;
  const places = (await adb(device, ["shell", apks.map((apk) => find(apk.package)).join("; ")])).split("\n").map((line) => line.trim());
  const result: Apk[] = [];
  for (const [index, apk] of apks.entries()) {
    const place = places[index];
    if (!place || (await installedHash(device, place)) !== builtHash(apk.file)) result.push(apk);
  }
  return result;
}

async function installedHash(device: Device, place: string): Promise<string> {
  const key = `${device.serial} ${place}`;
  let hash = installedHashes.get(key);
  if (hash === undefined) {
    const file = place.slice(place.indexOf(" ") + 1);
    hash = (await adb(device, ["shell", `sha256sum ${quoted(file)}`])).split(/\s/)[0]!;
    installedHashes.set(key, hash);
  }
  return hash;
}

function builtHash(file: string): string {
  if (!fs.existsSync(file)) throw new Error(`${file} is missing: run the project's Gradle task rexcTestingDevicePrepare`);
  const { mtimeMs, size } = fs.statSync(file);
  const key = `${file} ${mtimeMs} ${size}`;
  let hash = builtHashes.get(key);
  if (hash === undefined) {
    hash = createHash("sha256").update(fs.readFileSync(file)).digest("hex");
    builtHashes.set(key, hash);
  }
  return hash;
}

/**
 * Connects to an abstract socket of the device through the server of `adb`, by its own protocol. `adb forward` does the same, but
 * leaves its port open when this process is killed.
 */
async function connect({ serial }: Device, name: string): Promise<net.Socket> {
  const socket = net.connect(adbServer());
  try {
    for (const service of [`host:transport:${serial}`, `localabstract:${name}`]) {
      socket.write(Buffer.byteLength(service).toString(16).padStart(4, "0") + service);
      const status = await take(socket, 4);
      if (status === "OKAY") continue;
      const length = status === "FAIL" ? Number.parseInt(await take(socket, 4), 16) : 0;
      throw new Error(`adb can't connect to ${service}: ${length ? await take(socket, length) : status}`);
    }
    return socket;
  } catch (error) {
    socket.destroy();
    throw error;
  }
}

/** Where `adb` itself looks for its server. */
function adbServer(): { host: string; port: number } {
  const { ADB_SERVER_SOCKET, ANDROID_ADB_SERVER_ADDRESS, ANDROID_ADB_SERVER_PORT } = process.env;
  const named = /^tcp:(?:(.+):)?(\d+)$/.exec(ADB_SERVER_SOCKET ?? "");
  if (named) return { host: named[1] ?? "127.0.0.1", port: Number(named[2]) };
  return { host: ANDROID_ADB_SERVER_ADDRESS || "127.0.0.1", port: Number(ANDROID_ADB_SERVER_PORT) || 5037 };
}

/** The next `length` characters, and nothing that comes after them. */
function take(socket: net.Socket, length: number): Promise<string> {
  return new Promise((resolve, reject) => {
    const done = (finish: () => void) => {
      socket.off("readable", read).off("error", failed).off("end", ended);
      finish();
    };
    const read = () => {
      const bytes = socket.read(length) as Buffer | null;
      if (bytes) done(() => resolve(String(bytes)));
    };
    const failed = (error: Error) => done(() => reject(error));
    const ended = () => done(() => reject(new Error("the server of adb closed the connection")));
    socket.on("readable", read).on("error", failed).on("end", ended);
    read();
  });
}

/** What `am instrument -r` prints without what it says of each test, which nobody asked about. */
function withoutStatus(output: string): string {
  let isStatus = false;
  return output.split("\n").filter((line) => {
    if (line.startsWith("INSTRUMENTATION_")) isStatus = line.startsWith("INSTRUMENTATION_STATUS");
    return !isStatus;
  }).join("\n").trim();
}

interface LogLine {
  /** Its time, process and thread, which the lines of one entry have in common. */
  readonly entry: string;
  readonly processId: string;
  readonly tag: string;
  readonly text: string;
}

const keptReason = 80;
const keptLog = 40;

/** What the device's log says of the end of a process. */
async function reason(device: Device, target: string, processId: string, since: string): Promise<string> {
  // `adb logcat` would wait for a device that is gone.
  const state = await adb(device, ["get-state"]).catch(messageOf);
  if (state.trim() !== "device") return `${device.serial} is no longer connected (${state.trim()})`;
  const log = await adb(device, ["logcat", "-d", "-v", "threadtime", "-b", "main", "-b", "system", "-b", "crash", "-T", `${since}.000`]);
  return explainLog(log, target, processId);
}

export function explainLog(log: string, target: string, processId: string): string {
  const lines = log.split("\n").flatMap((line): LogLine[] => {
    const [, time, process, thread, tag, text] = /^(\S+ \S+)\s+(\d+)\s+(\d+) [A-Z] (.*?)\s*: ?(.*)$/.exec(line) ?? [];
    return time && process && tag !== undefined && text !== undefined ? [{ entry: `${time} ${process} ${thread} ${tag}`, processId: process, tag, text }] : [];
  });
  const isTarget = (name: string | undefined) => name === target || name?.startsWith(`${target}:`);
  // An ANR is an entry of many lines, and a crash of native code is written by a process of its own.
  const entries = new Set(lines.filter((line) => line.tag === "ActivityManager" && isTarget(/^ANR in (\S+)/.exec(line.text)?.[1])).map((line) => line.entry));
  const crashes = new Set(lines.filter((line) => line.tag === "DEBUG" && processId !== "" && line.text.includes(`pid: ${processId},`)).map((line) => line.processId));
  const isReason = (line: LogLine) =>
    entries.has(line.entry) ||
    (line.tag === "DEBUG" && crashes.has(line.processId)) ||
    (line.processId === processId && line.tag === "AndroidRuntime") ||
    (line.tag === "ActivityManager" && processId !== "" && line.text.startsWith(`Killing ${processId}:`));
  const why = lines.filter(isReason).slice(0, keptReason).map((line) => line.text);
  const own = lines.filter((line) => line.processId === processId && !isReason(line)).slice(-keptLog).map((line) => `${line.tag}: ${line.text}`);
  return [...why, ...(own.length > 0 ? ["What it logged last:", ...own] : [])].join("\n");
}
