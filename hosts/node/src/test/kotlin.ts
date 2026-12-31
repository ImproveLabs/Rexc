import fs from "node:fs";
import path from "node:path";
import { deviceProgram, type DeviceOptions, isDeviceLaunch } from "./device.ts";
import type { Opened, RexcCall } from "./index.ts";
import { openSession, type Program, type Running, type Session, startProgram } from "./session.ts";

export interface KotlinTests extends DeviceOptions {
  /**
   * `build/rexc-testing/launch.json` of the project, which the Gradle task `rexcTestingPrepare` writes. For a device it is
   * `device.json`, which `rexcTestingDevicePrepare` writes, and `installKotlin` has to install what that names first.
   */
  readonly launch: string;
  /** The class that serves the declarations: `servesTill` of the generated client. */
  readonly serves: string;
  /** Not for a device, whose processes take `arguments`. */
  readonly env?: Readonly<Record<string, string>>;
}

/** What Kotlin threw: the `cause` of the error that a call rejects with. */
export interface KotlinError {
  /** The name of its class, such as `java.lang.IllegalStateException`. */
  readonly type: string;
  readonly message: string | null;
  /** The `code` of an exception that has one. */
  readonly code: string | null;
  readonly stack: string;
  readonly cause: KotlinError | null;
}

interface Launch {
  readonly java: string;
  readonly arguments: readonly string[];
  readonly environment: Readonly<Record<string, string>>;
  readonly folder: string;
}

/**
 * Starts the Kotlin that serves `create`'s declarations, in a JVM or a device's process of its own, so that no test sees another one's state. What
 * Kotlin throws rejects its call alone. What ends the JVM rejects all calls, with what it printed. Nothing is compiled.
 */
export async function openKotlin<Client extends object>(
  create: (call: RexcCall) => Client,
  tests: KotlinTests,
): Promise<Opened<Client>> {
  return opened(create, await openSession(await program(tests)));
}

/** One process for the tests of a file, one after another. */
export interface SharedKotlin<Client> {
  /** The previous client has to be closed. */
  open(): Promise<Opened<Client>>;
  close(): Promise<void>;
}

/**
 * Has tests share a process, for a file whose process starts slowly, as Robolectric's and a device's do. Each `open` gets handles of its own and, with
 * Robolectric, a new application and main looper, but what Kotlin keeps in an `object` or a file stays from the test before. After
 * a crash the next `open` starts another process. `close` belongs in `afterAll`.
 */
export function shareKotlin<Client extends object>(
  create: (call: RexcCall) => Client,
  tests: KotlinTests,
): SharedKotlin<Client> {
  let running: Running | undefined;
  /** Of the client that is open. */
  let current: symbol | undefined;
  return {
    async open() {
      if (current) throw new Error(`The shared Kotlin of ${tests.serves} is still open in another test`);
      const own = (current = Symbol());
      try {
        if (!running || running.hasEnded()) {
          await running?.end();
          running = await startProgram(await program(tests, true));
        }
        const session = await running.connect();
        const close = async () => {
          await session.close();
          if (current === own) current = undefined;
        };
        return opened(create, { ...session, close });
      } catch (error) {
        current = undefined;
        throw error;
      }
    },
    async close() {
      await running?.end();
    },
  };
}

async function program(tests: KotlinTests, isShared = false): Promise<Program> {
  const { launch, serves, env } = tests;
  if (!fs.existsSync(launch)) {
    const task = path.basename(launch) === "device.json" ? "rexcTestingDevicePrepare" : "rexcTestingPrepare";
    throw new Error(`${launch} is missing: run the project's Gradle task ${task}`);
  }
  const parsed = JSON.parse(fs.readFileSync(launch, "utf8")) as object;
  const title = `The Kotlin of ${serves}`;
  if (isDeviceLaunch(parsed)) {
    if (env) throw new Error(`${title} runs on a device, which has no environment: use \`arguments\``);
    return { title, refused, ...(await deviceProgram(parsed, tests, isShared)) };
  }
  if (tests.serial !== undefined || tests.arguments) throw new Error(`${title} runs in a JVM: \`serial\` and \`arguments\` are for a device`);
  const jvm = parsed as Launch;
  return {
    title,
    command: jvm.java,
    args: [...jvm.arguments, serves],
    cwd: jvm.folder,
    env: { ...jvm.environment, ...env, ...(isShared ? { REXC_TEST_SHARED: "1" } : {}) },
    refused,
  };
}

function opened<Client extends object>(create: (call: RexcCall) => Client, session: Session): Opened<Client> {
  // An object's end is a call named `~Till`. With the process it is gone too, and `await using` must not fail for that as well.
  let unanswered = 0;
  const call: RexcCall = async (command, args) => {
    if (command.startsWith("~") && session.hasEnded()) return null;
    unanswered++;
    try {
      return await session.call(command, args);
    } finally {
      unanswered--;
    }
  };
  const close = async () => {
    try {
      // What the test still holds, as a device keeps a display or a file that nobody closes. A call that hangs would never let it run.
      if (unanswered === 0) await call("~", {});
    } finally {
      await session.close();
    }
  };
  return Object.assign(create(call), { [Symbol.asyncDispose]: close });
}

function refused(error: unknown): Error {
  const { type, message } = error as KotlinError;
  return new Error(message === null ? type : `${type}: ${message}`, { cause: error });
}
