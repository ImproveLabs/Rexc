import { expect, test } from "bun:test";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createTill, servesTill } from "./kotlin-tests-fixture/src/main/kotlin/example/till-commands.gen.ts";

const node = path.resolve(fileURLToPath(import.meta.url), "../..");

async function run(cwd: string, ...command: string[]) {
  const program = Bun.spawn(command, { cwd, stdout: "pipe", stderr: "pipe" });
  const [out, errors, code] = await Promise.all([new Response(program.stdout).text(), new Response(program.stderr).text(), program.exited]);
  if (code !== 0) throw new Error(`${command.join(" ")}\n${out}${errors}`);
  return out;
}

test("a project tests its Kotlin with only the npm package", async () => {
  await run(node, "bun", "run", "build");
  const folder = `${node}/dist-packed`;
  fs.rmSync(folder, { recursive: true, force: true });
  fs.mkdirSync(folder);
  try {
    await run(node, "npm", "pack", "./dist", "--pack-destination", folder);
    const [tarball = ""] = fs.readdirSync(folder);
    await run(folder, "tar", "-xzf", tarball);
    const files = (await run(folder, "tar", "-tzf", tarball)).split("\n");
    expect(files.filter((file) => /android\/testing\/.*(\/build\/|\.gradle\/|\.class$)/.test(file))).toEqual([]);
    const packed = `${folder}/package`;
    // A copy, as other tests build the fixture with this repository's plugin.
    const project = `${folder}/project`;
    const isSource = (file: string) => !["build", ".gradle", ".kotlin"].includes(path.basename(file));
    fs.cpSync(`${node}/__tests__/kotlin-tests-fixture`, project, { recursive: true, filter: isSource });
    const launch = `${project}/build/rexc-testing/launch.json`;
    await run(project, path.resolve(node, "../../gradlew"), `-PrexcTesting=${packed}/android/testing`, "rexcTestingPrepare", "rexcTestingCheck");
    const { openKotlin } = (await import(`${packed}/src/test/index.js`)) as typeof import("../src/test/index.ts");
    await using client = await openKotlin(createTill, { launch, serves: servesTill });
    await using till = await client.Till(10);
    expect(await till.pay({ coins: { Dime: 2 }, note: null, parts: [] })).toBe(2);
    expect(fs.readFileSync(launch, "utf8")).toContain(`${packed}/android/testing/`);
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
}, 600_000);
