/**
 * Runs the tests of a crate that is WebAssembly, in a process of Node's: `openRust` starts it with what `wasm-bindgen` wrote and the entry that
 * serves the commands. Node runs this file as it is, so it imports nothing but Node's own.
 */
import net from "node:net";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";

/** What `rexc::testing` exports. */
interface Page {
  rexc_test_answer(serves: string, request: string): Promise<string>;
}

const [module = "", serves = ""] = process.argv.slice(2);

/** A panic ends the program, as it ends a native one. Rust has printed what panicked. */
function end(error: unknown): never {
  console.error(error);
  process.exit(101);
}

process.on("uncaughtException", end);
process.on("unhandledRejection", end);

const page = (await import(pathToFileURL(module).href)) as Page;
const socket = new net.Socket({ fd: Number(process.env["REXC_TEST_FD"]), readable: true, writable: true });
socket.on("error", () => {});
socket.on("close", () => process.exit(0));
socket.write('{"ready":true}\n');
let last: Promise<unknown> = Promise.resolve();
createInterface({ input: socket }).on("line", (request) => {
  // One at a time, as a native program answers.
  last = last.then(async () => socket.write(`${await page.rexc_test_answer(serves, request)}\n`)).catch(end);
});
