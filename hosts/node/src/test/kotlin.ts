import fs from "node:fs";
import type { Opened, RexcCall } from "./index.ts";
import { openSession } from "./session.ts";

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
  readonly stack: string;
  readonly cause: KotlinError | null;
}

interface Launch {
  readonly java: string;
  readonly arguments: readonly string[];
  readonly folder: string;
}

/**
 * Starts the Kotlin that serves `create`'s declarations, in a JVM of its own, so that no test sees another one's state. What
 * Kotlin throws rejects its call alone. What ends the JVM rejects all calls, with what it printed. Nothing is compiled.
 */
export async function openKotlin<Client extends object>(
  create: (call: RexcCall) => Client,
  { launch, serves, env }: KotlinTests,
): Promise<Opened<Client>> {
  if (!fs.existsSync(launch)) throw new Error(`${launch} is missing: run the project's Gradle task rexcTestingPrepare`);
  const jvm = JSON.parse(fs.readFileSync(launch, "utf8")) as Launch;
  const session = await openSession({
    title: `The Kotlin of ${serves}`,
    command: jvm.java,
    args: [...jvm.arguments, serves],
    cwd: jvm.folder,
    env,
    refused,
  });
  // An object's end is a call named `~Till`. With the JVM it is gone too, and `await using` must not fail for that as well.
  const call: RexcCall = (command, args) =>
    command.startsWith("~") && session.hasEnded() ? Promise.resolve(null) : session.call(command, args);
  return Object.assign(create(call), { [Symbol.asyncDispose]: session.close });
}

function refused(error: unknown): Error {
  const { type, message } = error as KotlinError;
  return new Error(message === null ? type : `${type}: ${message}`, { cause: error });
}
