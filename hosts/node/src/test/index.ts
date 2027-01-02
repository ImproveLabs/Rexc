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

/** What `rexc generate --tests` writes of each client: what a project needs to find its program, and to start it. */
export interface RustClient<Client extends object> {
  /** The library or program of Rust that has it, as Cargo names the package. */
  readonly crate: string;
  /** `serves` of `openRust`. */
  readonly serves: string;
  readonly create: (call: RexcCall) => Client;
}

/** The client of a generated descriptor: `ClientOf<typeof Typing>`. */
export type ClientOf<Descriptor> = Descriptor extends RustClient<infer Client> ? Client : never;

/**
 * A client that `open` opens at the first call, for a test runner's fixture: a test that calls nothing starts nothing. Its end waits for that of what was
 * opened, and throws if Rust failed after its last answer.
 */
export function lazyRust<Client extends object>(
  { create }: RustClient<Client>,
  open: (create: (call: RexcCall) => { call: RexcCall }) => Promise<Opened<{ call: RexcCall }>>,
): Opened<Client> {
  let opened: Promise<Opened<{ call: RexcCall }>> | undefined;
  let isClosed = false;
  const call: RexcCall = async (command, args) => {
    if (isClosed) throw new Error(`${command} was called after its test`);
    return (await (opened ??= open((call) => ({ call })))).call(command, args);
  };
  const close = async () => {
    isClosed = true;
    // A call has been rejected with what kept it from opening.
    const rust = await opened?.catch(() => undefined);
    await rust?.[Symbol.asyncDispose]();
  };
  return Object.assign(create(call), { [Symbol.asyncDispose]: close });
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
  if (!page) return { command: program, args, env, cwd, inherits: true };
  // Beside this file, in the source as in the package.
  const runner = fileURLToPath(new URL(import.meta.url.endsWith(".ts") ? "./page.ts" : "./page.js", import.meta.url));
  return { command: "node", args: [runner, program, serves], env, cwd, inherits: true };
}

/** What a rejected call throws: Rust's error, whatever its shape, is in `cause`. */
function refused(error: unknown): Error {
  return new Error(typeof error === "string" ? error : JSON.stringify(error), { cause: error });
}
