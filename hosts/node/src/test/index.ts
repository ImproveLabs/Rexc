/**
 * Calls the Rust, Swift and Kotlin that a mark opens from a test in TypeScript (REXC.md, "Tests in TypeScript"). It needs no
 * test runner of its own: `bun test`, Vitest and `node:test` all work.
 */
import { openSession } from "./session.ts";

export { type DeviceTests, installKotlin } from "./device.ts";
export { type KotlinError, type KotlinTests, openKotlin, type SharedKotlin, shareKotlin } from "./kotlin.ts";
export { openSwift, type SwiftTests } from "./swift.ts";

/** Has the program run a command, and rejects with what it answers as an error. */
export type RexcCall = (command: string, args: { [name: string]: unknown }) => Promise<unknown>;

export interface RustTests {
  /** The test program that `cargo test --no-run` built. */
  readonly program: string;
  /** The `#[test]` in it that serves the functions: `servesTyping` of the generated client. */
  readonly serves: string;
  readonly env?: Readonly<Record<string, string>>;
}

/** A client whose program ends with the scope it is in: `await using typing = await openRust(…)`. */
export type Opened<Client> = Client & AsyncDisposable;

/**
 * Starts the Rust that serves `create`'s functions, in a process of its own, so that no test sees another one's state and a
 * panic fails only the call that led to it. Nothing is compiled.
 */
export async function openRust<Client extends object>(
  create: (call: RexcCall) => Client,
  { program, serves, env }: RustTests,
): Promise<Opened<Client>> {
  const { call, close } = await openSession({
    title: `The Rust of ${serves}`,
    command: program,
    args: ["--ignored", "--exact", "--nocapture", "--test-threads=1", serves],
    env,
    refused,
  });
  return Object.assign(create(call), { [Symbol.asyncDispose]: close });
}

/** What a rejected call throws: Rust's error, whatever its shape, is in `cause`. */
function refused(error: unknown): Error {
  return new Error(typeof error === "string" ? error : JSON.stringify(error), { cause: error });
}
