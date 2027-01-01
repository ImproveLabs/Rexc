/** A test program of Rust on an Android device, as a program of its shell (REXC.md, "Tests in TypeScript"). */
import { randomUUID } from "node:crypto";
import path from "node:path";
import { adb, findDevice, quoted } from "./device.ts";
import type { Program } from "./session.ts";

export interface AndroidShell {
  /** `adb` from `PATH` unless it is given. */
  readonly adb?: string;
  /** The device, as `adb devices` names it. `ANDROID_SERIAL` unless it is given, and never a guess. */
  readonly serial?: string;
}

/** The longest that a program runs there, in seconds: nothing ends one that hangs once its connection is gone. */
const longest = 600;

interface Start {
  /** On the device. */
  readonly program: string;
  readonly args: readonly string[];
  readonly env: Readonly<Record<string, string>>;
  readonly cwd: string;
}

/** What starts `program` there, whose socket is at the other end of adb. */
export async function androidProgram(
  { adb: command = "adb", serial }: AndroidShell,
  { program, args, env, cwd }: Start,
): Promise<Pick<Program, "command" | "args" | "tunnel">> {
  const device = await findDevice(command, serial);
  const name = `rexc-${randomUUID()}`;
  const words = (all: readonly string[]) => all.map(quoted).join(" ");
  const variables = Object.entries({ ...env, REXC_TEST_SOCKET: `@${name}` }).map(([key, value]) => `${key}=${value}`);
  const start = `cd ${quoted(cwd)} && exec env ${words(variables)} timeout -s KILL ${longest} ${words([program, ...args])}`;
  return {
    command: device.adb,
    args: ["-s", device.serial, "shell", "-T", start],
    tunnel: {
      open: async (socketFile) =>
        void (await adb(device, ["reverse", "--no-rebind", `localabstract:${name}`, `localfilesystem:${socketFile}`])),
      // A device that is gone has forgotten it.
      close: async () => void (await adb(device, ["reverse", "--remove", `localabstract:${name}`]).catch(() => {})),
    },
  };
}

/** The folder of a file on the device. */
export const folderOf = (program: string) => path.posix.dirname(program);
