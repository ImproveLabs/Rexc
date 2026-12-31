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
  /** The bundle was built for Mac Catalyst: `swift build --build-tests --triple arm64-apple-ios18.0-macabi`. */
  readonly catalyst?: boolean;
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
  { bundle, serves, catalyst = false, env }: SwiftTests,
): Promise<Opened<Client>> {
  if (!fs.existsSync(bundle)) throw new Error(`${bundle} is missing: run \`swift build --build-tests\``);
  const session = await openSession({
    title: `The Swift of ${serves}`,
    command: await findXctest(),
    args: ["-XCTest", serves, bundle],
    // `xctest` is a macOS program, and would refuse a bundle for Catalyst. 6 is dyld's number for that platform.
    env: catalyst ? { DYLD_FORCE_PLATFORM: "6", ...env } : env,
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
