/**
 * Calls the Rust that `#[rexc::test_export]` opens from a test in TypeScript (REXC.md, "Tests in TypeScript"). It needs no
 * test runner of its own: `bun test`, Vitest and `node:test` all work.
 */
import { spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";

/** Has Rust run a command, and rejects with what it answers as an error. */
export type RexcCall = (command: string, args: { [name: string]: unknown }) => Promise<unknown>;

export interface RustTests {
  /** The test program that `cargo test --no-run` built. */
  readonly program: string;
  /** The `#[test]` in it that serves the functions: `servesTyping` of the generated client. */
  readonly serves: string;
  readonly env?: Readonly<Record<string, string>>;
}

/** A client whose Rust ends with the scope it is in: `await using typing = await openRust(…)`. */
export type Opened<Client> = Client & AsyncDisposable;

interface Pending {
  resolve(answer: unknown): void;
  reject(error: Error): void;
}

const startTimeout = 30_000;
/** Enough to see a panic and what led to it. */
const keptOutput = 20_000;

/**
 * Starts the Rust that serves `create`'s functions, in a process of its own, so that no test sees another one's state and a
 * panic fails only the call that led to it. Nothing is compiled.
 */
export async function openRust<Client extends object>(
  create: (call: RexcCall) => Client,
  { program, serves, env }: RustTests,
): Promise<Opened<Client>> {
  // A socket's path has room for about 100 characters.
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "rexc-"));
  const socketFile = path.join(folder, "s");
  const server = net.createServer();
  await new Promise<void>((resolve) => server.listen(socketFile, resolve));
  const flags = ["--ignored", "--exact", "--nocapture", "--test-threads=1", serves];
  const child = spawn(program, flags, {
    env: { ...process.env, ...env, REXC_TEST_SOCKET: socketFile },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let output = "";
  const keep = (chunk: Buffer) => void (output = (output + String(chunk)).slice(-keptOutput));
  child.stdout.on("data", keep);
  child.stderr.on("data", keep);

  let ended: Error | undefined;
  const pending: Pending[] = [];
  const fail = (error: Error) => {
    ended ??= error;
    for (const { reject } of pending.splice(0)) reject(ended);
  };
  const closed = new Promise<void>((resolve) => {
    child.once("close", (code, signal) => {
      fail(new Error(`The Rust of ${serves} ended (${signal ?? code}):\n${output}`));
      resolve();
    });
    child.once("error", (error) => {
      fail(error);
      resolve();
    });
  });
  let socket: net.Socket | undefined;
  let closing: Promise<void> | undefined;
  const close = () =>
    (closing ??= (async () => {
      fail(new Error(`The Rust of ${serves} was closed`));
      socket?.destroy();
      server.close();
      child.kill("SIGKILL");
      await closed;
      fs.rmSync(folder, { recursive: true, force: true });
    })());

  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    socket = await Promise.race([
      new Promise<net.Socket>((resolve) => server.once("connection", resolve)),
      closed.then(() => {
        throw ended;
      }),
      new Promise<never>((_, reject) => {
        const late = () => reject(new Error(`The Rust of ${serves} didn't connect:\n${output}`));
        timer = setTimeout(late, startTimeout);
      }),
    ]);
  } catch (error) {
    await close();
    throw error;
  } finally {
    clearTimeout(timer);
  }

  let rest = "";
  socket.setEncoding("utf8");
  // What the program printed says more than a lost connection does, and `close` brings that.
  socket.on("error", () => {});
  socket.on("data", (chunk: string) => {
    const lines = (rest + chunk).split("\n");
    rest = lines.pop() ?? "";
    for (const line of lines) {
      const answer = JSON.parse(line) as { answer?: unknown; error?: unknown };
      const call = pending.shift();
      if ("error" in answer) call?.reject(refused(answer.error));
      else call?.resolve(answer.answer);
    }
  });
  const connected = socket;
  const client = create(
    (command, args) =>
      new Promise((resolve, reject) => {
        if (ended) return reject(ended);
        // Before it waits for an answer: what this refuses gets none, and the next one would be taken for it.
        const request = JSON.stringify({ command, arguments: args }, exactly);
        // Rust answers in the order it was asked.
        pending.push({ resolve, reject });
        connected.write(`${request}\n`);
      }),
  );
  return Object.assign(client, { [Symbol.asyncDispose]: close });
}

/** What a rejected call throws: Rust's error, whatever its shape, is in `cause`. */
function refused(error: unknown): Error {
  return new Error(typeof error === "string" ? error : JSON.stringify(error), { cause: error });
}

/** JSON has no NaN and no infinity, and `JSON.stringify` writes null for them: Rust would take that for `None`. */
function exactly(name: string, value: unknown): unknown {
  if (typeof value !== "number") return value;
  if (!Number.isFinite(value)) throw new Error(`\`${name}\` is ${value}, which JSON can't say`);
  if (Number.isInteger(value) && !Number.isSafeInteger(value))
    throw new Error(`\`${name}\` is ${value}, which JavaScript doesn't hold exactly`);
  return value;
}
