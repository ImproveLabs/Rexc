/**
 * Calls the Rust, Swift and Kotlin that a mark opens from a test in TypeScript (REXC.md, "Tests in TypeScript"). It needs no
 * test runner of its own: `bun test`, Vitest and `node:test` all work.
 */
import { fileURLToPath } from "node:url";
import { type AndroidShell, androidProgram, folderOf } from "./android.ts";
import { openSession, type Program } from "./session.ts";

export type { AndroidShell } from "./android.ts";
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
  /** Besides those of this process. On a device, all that it gets. */
  readonly env?: Readonly<Record<string, string>>;
  /** The folder it starts in: that of this process, and on a device the program's. */
  readonly cwd?: string;
  /** Takes the place of what has Rust's test harness run `serves`: for a test with `harness = false`, whose `main` serves. */
  readonly args?: readonly string[];
  /** Runs it on a device or an emulator, as a program of its shell. `program` is its path there. */
  readonly android?: AndroidShell;
  /**
   * Runs it as WebAssembly in a process of Node. `program` is then the module that `wasm-bindgen --target experimental-nodejs-module`
   * wrote for the test program that Cargo built for `wasm32-unknown-unknown`.
   */
  readonly page?: boolean;
}

/** A client whose program ends with the scope it is in: `await using typing = await openRust(…)`. */
export type Opened<Client> = Client & AsyncDisposable;

/**
 * Starts the Rust that serves `create`'s functions, in a process of its own, so that no test sees another one's state and a
 * panic fails only the call that led to it. Nothing is compiled.
 */
export async function openRust<Client extends object>(
  create: (call: RexcCall) => Client,
  tests: RustTests,
): Promise<Opened<Client>> {
  const { call, close } = await openSession({ title: `The Rust of ${tests.serves}`, refused, ...(await startOf(tests)) });
  return Object.assign(create(call), { [Symbol.asyncDispose]: close });
}

async function startOf({
  program,
  serves,
  env,
  cwd,
  args = ["--ignored", "--exact", "--nocapture", "--test-threads=1", serves],
  android,
  page,
}: RustTests): Promise<Omit<Program, "title" | "refused">> {
  if (android && page) throw new Error("`page` runs in Node, and not on a device");
  if (android) return androidProgram(android, { program, args, env: env ?? {}, cwd: cwd ?? folderOf(program) });
  if (!page) return { command: program, args, env, cwd };
  // Beside this file, in the source as in the package.
  const runner = fileURLToPath(new URL(import.meta.url.endsWith(".ts") ? "./page.ts" : "./page.js", import.meta.url));
  return { command: "node", args: [runner, program, serves], env, cwd };
}

/** What a rejected call throws: Rust's error, whatever its shape, is in `cause`. */
function refused(error: unknown): Error {
  return new Error(typeof error === "string" ? error : JSON.stringify(error), { cause: error });
}
