/** What the languages have in common: a process per test, that takes lines of JSON over a Unix socket (REXC.md, "Tests in TypeScript"). */
import { spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { createInterface } from "node:readline";

export interface Program {
  /** For its errors: "The Rust of typing::serve". */
  readonly title: string;
  readonly command: string;
  readonly args: readonly string[];
  readonly env?: Readonly<Record<string, string>> | undefined;
  readonly cwd?: string | undefined;
  /** What a rejected call throws for the answer `error`. */
  readonly refused: (error: unknown) => Error;
  readonly remote?: Remote | undefined;
  readonly tunnel?: Tunnel | undefined;
}

/** For a program that starts the one that serves on another machine, which connects to this one through it. */
export interface Tunnel {
  /** Makes the socket of this machine reachable there, before the program starts. */
  open(socketFile: string): Promise<void>;
  /** Once the program has ended. */
  close(): Promise<void>;
}

/** For a program that only starts and watches the one that serves, which runs on another machine and can't connect to this one. */
export interface Remote {
  readonly startTimeout: number;
  /** Whether this line of what it printed says that the other one can be connected to. */
  isReady(line: string): boolean;
  connect(): Promise<net.Socket>;
  /** Why it ended, from what it printed and what the other machine knows. */
  explain(output: string): Promise<string>;
  /** Ends the other one, also if it never started or is gone. */
  stop(): Promise<void>;
}

export interface Session {
  /** Has the program run a command, and rejects with what it answers as an error. */
  call(command: string, args: { [name: string]: unknown }): Promise<unknown>;
  /** Whether the program has ended or this is closed, so that every call rejects. */
  hasEnded(): boolean;
  close(): Promise<void>;
}

interface Pending {
  resolve(answer: unknown): void;
  reject(error: Error): void;
}

const startTimeout = 30_000;
/** What a program on another machine has left to say once its connection is gone. */
const endTimeout = 10_000;
/** What a program at the other end of a tunnel has to end by itself, once its connection is gone. Nothing here can kill it. */
const leaveTimeout = 3_000;
/** Enough to see a panic and what led to it. */
const keptOutput = 20_000;

/** A program that serves one test, or one after another. */
export interface Running {
  /** Waits until the program connects, for the first or the next test. */
  connect(): Promise<Session>;
  hasEnded(): boolean;
  end(): Promise<void>;
}

/** Starts a program of its own for one test, and waits until it connects. */
export async function openSession(program: Program): Promise<Session> {
  const running = await startProgram(program);
  const session = await running.connect();
  const close = async () => {
    await session.close();
    await running.end();
  };
  return { ...session, close };
}

export async function startProgram({ title, command, args, env, cwd, refused, remote, tunnel }: Program): Promise<Running> {
  // A socket's path has room for about 100 characters.
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "rexc-"));
  const socketFile = path.join(folder, "s");
  const sockets: net.Socket[] = [];
  let connected = () => {};
  const server = net.createServer((socket) => {
    // What the program printed says more than a lost connection does, and its end brings that.
    socket.on("error", () => {});
    sockets.push(socket);
    connected();
  });
  await new Promise<void>((resolve) => server.listen(socketFile, resolve));
  try {
    await tunnel?.open(socketFile);
  } catch (error) {
    server.close();
    fs.rmSync(folder, { recursive: true, force: true });
    throw error;
  }
  const child = spawn(command, args, {
    cwd,
    env: { ...process.env, ...env, REXC_TEST_SOCKET: socketFile },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let output = "";
  const keep = (chunk: Buffer) => void (output = (output + String(chunk)).slice(-keptOutput));
  child.stdout.on("data", keep);
  const ready = new Promise<void>((resolve) => {
    if (remote) createInterface({ input: child.stdout }).on("line", (line) => remote.isReady(line) && resolve());
  });
  child.stderr.on("data", keep);

  let ended: Error | undefined;
  /** Rejects the calls of the test that is connected. */
  let fail = (_: Error) => {};
  const stop = (error: Error) => {
    ended ??= error;
    fail(ended);
  };
  const closed = new Promise<void>((resolve) => {
    child.once("close", async (code, signal) => {
      const reason = remote && !ended ? await remote.explain(output).catch((error) => `${output}\n${error}`) : output;
      stop(new Error(`${title} ended (${signal ?? code}):\n${reason}`));
      resolve();
    });
    child.once("error", (error) => {
      stop(error);
      resolve();
    });
  });
  let ending: Promise<void> | undefined;
  const end = () =>
    (ending ??= (async () => {
      stop(new Error(`${title} was closed`));
      for (const socket of sockets) socket.destroy();
      server.close();
      await remote?.stop();
      if (tunnel) {
        let timer: ReturnType<typeof setTimeout> | undefined;
        await Promise.race([closed, new Promise((resolve) => (timer = setTimeout(resolve, leaveTimeout)))]);
        clearTimeout(timer);
      }
      child.kill("SIGKILL");
      await closed;
      await tunnel?.close();
      fs.rmSync(folder, { recursive: true, force: true });
    })());

  async function nextSocket(): Promise<net.Socket> {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([
        remote
          ? ready.then(() => remote.connect()).then((socket) => void (ended ? socket.destroy() : sockets.push(socket)))
          : new Promise<void>((resolve) => {
              connected = resolve;
              if (sockets.length > 0) resolve();
            }),
        closed.then(() => {
          throw ended;
        }),
        new Promise<never>((_, reject) => {
          const late = () => reject(new Error(`${title} didn't connect:\n${output}`));
          timer = setTimeout(late, remote?.startTimeout ?? startTimeout);
        }),
      ]);
      return sockets.shift()!;
    } catch (error) {
      await end();
      throw error;
    } finally {
      clearTimeout(timer);
    }
  }

  async function connect(): Promise<Session> {
    const socket = await nextSocket();
    let over: Error | undefined;
    const pending: Pending[] = [];
    fail = (error) => {
      over ??= error;
      for (const { reject } of pending.splice(0)) reject(over);
    };
    if (ended) fail(ended);
    if (remote) {
      socket.on("error", () => {});
      // Its end says more, if it comes.
      socket.once("close", () => {
        if (over) return;
        const late = setTimeout(() => stop(new Error(`${title} has lost its connection:\n${output}`)), endTimeout);
        void closed.then(() => clearTimeout(late));
      });
    }
    let rest = "";
    socket.setEncoding("utf8");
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
    return {
      call: (command, args) =>
        new Promise((resolve, reject) => {
          if (over) return reject(over);
          // Before it waits for an answer: what this refuses gets none, and the next one would be taken for it.
          const request = JSON.stringify({ command, arguments: args }, exactly);
          // It answers in the order it was asked.
          pending.push({ resolve, reject });
          socket.write(`${request}\n`);
        }),
      hasEnded: () => over !== undefined,
      close: async () => {
        fail(new Error(`${title} was closed`));
        socket.destroy();
      },
    };
  }

  return { connect, hasEnded: () => ended !== undefined, end };
}

/** JSON has no NaN and no infinity, and `JSON.stringify` writes null for them, which a program would take for no value. */
function exactly(name: string, value: unknown): unknown {
  if (typeof value !== "number") return value;
  if (!Number.isFinite(value)) throw new Error(`\`${name}\` is ${value}, which JSON can't say`);
  if (Number.isInteger(value) && !Number.isSafeInteger(value))
    throw new Error(`\`${name}\` is ${value}, which JavaScript doesn't hold exactly`);
  return value;
}
