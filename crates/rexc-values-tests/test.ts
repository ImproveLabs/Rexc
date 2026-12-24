#!/usr/bin/env bun
// Builds the fixture and runs rexc-js-tests' scripts and the page's own cases on the values host.
//   bun test.ts
import { join } from "node:path";

const here = import.meta.dir;
async function run(command: string[]) {
  const child = Bun.spawn(command, { cwd: here, stdout: "pipe", stderr: "pipe", timeout: 120_000 });
  const [stdout, stderr, status] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { stdout, stderr, status };
}

const build = Bun.spawnSync(["cargo", "build", "--release", "--locked"], { cwd: here, stderr: "inherit" });
if (!build.success) process.exit(1);
const extension = process.platform === "darwin" ? "dylib" : "so";
const library = join(here, "target/release", `librexc_values_tests.${extension}`);

const cases = [
  ["runner.ts", library, "../rexc-js-tests/test.js"],
  ["runner.ts", library, "../rexc-js-tests/drift.js"],
  ["runner.ts", library, "../rexc-js-tests/gate.js", "--async"],
  ["runner.ts", library, "../rexc-js-tests/lifetimes.js", "--async"],
  ...["unknown", "values", "numbered", "retained", "signal", "uncaught", "gone", "reload"].map((name) => ["lifecycle.ts", library, name]),
];
const results = await Promise.all(cases.map((args) => run(["bun", ...args])));
let failures = 0;
for (const [index, { stdout, stderr, status }] of results.entries()) {
  const [script, , ...rest] = cases[index]!;
  const label = `${script} ${rest.join(" ")}`;
  if (status === 0) {
    console.log(`ok   ${label}  ${stdout.trim().split("\n").at(-1)}`);
  } else {
    failures++;
    console.log(`FAIL ${label} (exit ${status})\n${stdout}\n${stderr}`);
  }
}
process.exit(failures ? 1 : 0);
