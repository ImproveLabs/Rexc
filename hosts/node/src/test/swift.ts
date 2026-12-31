import { execFile } from "node:child_process";
import fs from "node:fs";
import { promisify } from "node:util";
import type { Opened, RexcCall } from "./index.ts";
import { openSession } from "./session.ts";

export interface SwiftTests {
  /** The `.xctest` bundle that `swift build --build-tests` built. */
  readonly bundle: string;
  /** The test in it that serves the declarations: `servesCartProbe` of the generated client. */
  readonly serves: string;
  readonly env?: Readonly<Record<string, string>>;
}

let xctest: Promise<string> | undefined;
/** `xctest` of the selected Xcode. Only the first test of a run waits for `xcrun`. */
const findXctest = () =>
  (xctest ??= promisify(execFile)("xcrun", ["--find", "xctest"]).then(({ stdout }) => stdout.trim()));

/**
 * Starts the Swift that serves `create`'s declarations, in a macOS process of its own, so that no test sees another one's
 * state. What Swift throws rejects its call alone, and is in `cause`. A crash rejects all calls, with what the process printed.
 * Nothing is compiled.
 */
export async function openSwift<Client extends object>(
  create: (call: RexcCall) => Client,
  { bundle, serves, env }: SwiftTests,
): Promise<Opened<Client>> {
  if (!fs.existsSync(bundle)) throw new Error(`${bundle} is missing: run \`swift build --build-tests\``);
  const session = await openSession({
    title: `The Swift of ${serves}`,
    command: await findXctest(),
    args: ["-XCTest", serves, bundle],
    env,
    refused,
  });
  // With the process its objects are gone too, and `await using` must not fail for that as well.
  const call: RexcCall = (command, args) =>
    command === "$dispose" && session.hasEnded() ? Promise.resolve(null) : session.call(command, args);
  return Object.assign(create(call), { [Symbol.asyncDispose]: session.close });
}

function refused(error: unknown): Error {
  return new Error(typeof error === "string" ? error : JSON.stringify(error), { cause: error });
}
