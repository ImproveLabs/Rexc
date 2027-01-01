#!/usr/bin/env bun
/**
 * What `openKotlin`, `installKotlin` and `openRust` ask of `adb`, without a device. `FAKE_ADB` is a folder with its state: `installed/<package>`
 * is the installed APK, `log` what logcat says, `state` that of the device, and `calls` has each command.
 */
import fs from "node:fs";
import net from "node:net";
import path from "node:path";

const root = process.env["FAKE_ADB"]!;
const at = (...names: string[]) => path.join(root, ...names);
const text = (file: string) => (fs.existsSync(file) ? fs.readFileSync(file, "utf8") : "");
const args = process.argv.slice(2);
fs.appendFileSync(at("calls"), `${args.join(" ")}\n`);

function fail(message: string): never {
  console.error(message);
  process.exit(1);
}

if (args[0] === "devices") {
  console.log(`List of devices attached\n${text(at("devices"))}`);
  process.exit(0);
}
const [, serial, verb, ...rest] = args;
if (args[0] !== "-s" || !text(at("devices")).includes(`${serial}\tdevice`)) fail(`adb: device '${serial}' not found`);

if (verb === "get-state") {
  const state = text(at("state")) || "device";
  if (state !== "device") fail(`error: ${state}`);
  console.log(state);
} else if (verb === "logcat") {
  process.stdout.write(text(at("log")));
} else if (verb === "install") {
  const file = rest.at(-1)!;
  if (fs.existsSync(at("refuses"))) fail(`adb: failed to install ${file}: Failure [${text(at("refuses"))}]`);
  fs.copyFileSync(file, at("installed", path.basename(file, ".apk")));
} else if (verb === "reverse") {
  const name = /^localabstract:(.+)$/.exec(rest[1]!)![1]!;
  if (rest[0] === "--remove") fs.rmSync(at(`reverse-${name}`));
  else fs.writeFileSync(at(`reverse-${name}`), /^localfilesystem:(.+)$/.exec(rest[2]!)![1]!);
} else if (verb === "shell" && rest[0] === "-T") {
  // This machine runs it, where a socket is a file and nothing is called `timeout`.
  const script = rest[1]!
    .replace(/REXC_TEST_SOCKET=@([\w-]+)/, (_, name: string) => `REXC_TEST_SOCKET=${text(at(`reverse-${name}`))}`)
    .replace(/ timeout -s KILL \d+ /, " ");
  process.exit(Bun.spawnSync(["sh", "-c", script], { stdio: ["ignore", "inherit", "inherit"] }).exitCode);
} else if (verb === "shell") {
  await shell(rest.join(" "));
}

async function shell(command: string) {
  if (command.startsWith("am instrument")) return instrument(command);
  if (command.startsWith("am force-stop")) {
    for (const [, name] of command.matchAll(/force-stop '([^']+)'/g)) {
      const pid = Number(text(at(`running-${name}`)));
      if (!pid) continue;
      fs.rmSync(at(`running-${name}`));
      process.kill(pid, "SIGKILL");
    }
    return;
  }
  if (command === "date +%s") return console.log("1700000000");
  if (command.startsWith("sha256sum")) {
    const file = /'(.+)'/.exec(command)![1]!;
    return console.log(`${new Bun.CryptoHasher("sha256").update(fs.readFileSync(file)).digest("hex")}  ${file}`);
  }
  for (const [, name] of command.matchAll(/pm path '([^']+)'/g)) {
    const file = at("installed", name!);
    console.log(fs.existsSync(file) ? `${fs.statSync(file).mtimeMs} ${file}` : "");
  }
}

/** An app that knows a few commands, and ends as Android's do. */
async function instrument(command: string) {
  const extras = Object.fromEntries([...command.matchAll(/-e '([^']+)' '([^']*)'/g)].map(([, name, value]) => [name!, value!]));
  if (extras["class"] === "example.Missing") {
    console.log("INSTRUMENTATION_FAILED: example.app.test/runner");
    return;
  }
  fs.writeFileSync(at("running-example.app"), `${process.pid}`);
  let count = 0;
  let connections = 0;
  const end = (message: string) => {
    fs.rmSync(at("running-example.app"), { force: true });
    try {
      fs.writeSync(1, `INSTRUMENTATION_RESULT: shortMsg=${message}\nINSTRUMENTATION_CODE: 0\n`);
    } catch {
      // Whoever read it is gone too.
    }
    process.exit(0);
  };
  const server = net.createServer((socket) => {
    if (connections++ === 0) return void socket.on("close", () => end("The computer is gone.")).resume();
    let rest = "";
    socket.on("error", () => {});
    socket.on("data", (chunk) => {
      const lines = (rest + String(chunk)).split("\n");
      rest = lines.pop()!;
      for (const line of lines) {
        const { command, arguments: given } = JSON.parse(line);
        const say = (answer: object) => socket.write(`${JSON.stringify(answer)}\n`);
        if (command === "count") say({ answer: ++count });
        else if (command === "extras") say({ answer: extras });
        else if (command === "processId") say({ answer: process.pid });
        else if (command === "crash") end("Process crashed.");
        else if (command === "vanish") {
          fs.writeFileSync(at("state"), "device not found");
          process.exit(1);
        } else if (command === "echo") say({ answer: given.text });
        else if (command === "~") say({ answer: null });
        else say({ error: { type: "java.lang.IllegalStateException", message: "not now", stack: "", cause: null } });
      }
    });
  });
  server.listen(at(extras["rexcSocket"]!), () => {
    console.log("INSTRUMENTATION_STATUS: class=example.Tests\nINSTRUMENTATION_STATUS_CODE: 1");
    console.log("INSTRUMENTATION_STATUS: rexcServes=4242\nINSTRUMENTATION_STATUS_CODE: 0");
  });
  await new Promise(() => {});
}
