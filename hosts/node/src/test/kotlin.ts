import fs from "node:fs";
import type { Opened, RexcCall } from "./index.ts";
import { openSession, type Program, type Running, type Session, startProgram } from "./session.ts";

export interface KotlinTests {
  /** `build/rexc-testing/launch.json` of the project, which the Gradle task `rexcTestingPrepare` writes. */
  readonly launch: string;
  /** The class that serves the declarations: `servesTill` of the generated client. */
  readonly serves: string;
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
 * Starts the Kotlin that serves `create`'s declarations, in a JVM of its own, so that no test sees another one's state. What
 * Kotlin throws rejects its call alone. What ends the JVM rejects all calls, with what it printed. Nothing is compiled.
 */
export async function openKotlin<Client extends object>(
  create: (call: RexcCall) => Client,
  tests: KotlinTests,
): Promise<Opened<Client>> {
  return opened(create, await openSession(program(tests)));
}

/** One JVM for the tests of a file, one after another. */
export interface SharedKotlin<Client> {
  /** The previous client has to be closed. */
  open(): Promise<Opened<Client>>;
  close(): Promise<void>;
}

/**
 * Has tests share a JVM, for a file whose JVM starts slowly, as Robolectric's does. Each `open` gets handles of its own and, with
 * Robolectric, a new application and main looper, but what Kotlin keeps in an `object` or a file stays from the test before. After
 * a crash the next `open` starts another JVM. `close` belongs in `afterAll`.
 */
export function shareKotlin<Client extends object>(
  create: (call: RexcCall) => Client,
  { env, ...tests }: KotlinTests,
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
          running = await startProgram(program({ ...tests, env: { ...env, REXC_TEST_SHARED: "1" } }));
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

function program({ launch, serves, env }: KotlinTests): Program {
  if (!fs.existsSync(launch)) throw new Error(`${launch} is missing: run the project's Gradle task rexcTestingPrepare`);
  const jvm = JSON.parse(fs.readFileSync(launch, "utf8")) as Launch;
  return {
    title: `The Kotlin of ${serves}`,
    command: jvm.java,
    args: [...jvm.arguments, serves],
    cwd: jvm.folder,
    env: { ...jvm.environment, ...env },
    refused,
  };
}

function opened<Client extends object>(create: (call: RexcCall) => Client, session: Session): Opened<Client> {
  // An object's end is a call named `~Till`. With the JVM it is gone too, and `await using` must not fail for that as well.
  const call: RexcCall = (command, args) =>
    command.startsWith("~") && session.hasEnded() ? Promise.resolve(null) : session.call(command, args);
  return Object.assign(create(call), { [Symbol.asyncDispose]: session.close });
}

function refused(error: unknown): Error {
  const { type, message } = error as KotlinError;
  return new Error(message === null ? type : `${type}: ${message}`, { cause: error });
}
