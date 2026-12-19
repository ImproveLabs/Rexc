#!/usr/bin/env node
// Runs JavaScript / Wasm / Browser / Hermes floor benchmarks for N independent trials,
// emitting unified per-platform JSON + Markdown summaries via floors/scripts/aggregate.mjs.
//
// Usage:
//   node floors/js/run.mjs [--suite=all|bun|node|wasm-bun|wasm-node|browsers|hermes]
//                          [--trials=3] [--quick] [--filter=regex]
//                          [--browsers=chromium,firefox,webkit] [--out-dir=results/ci]
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(root, "../..");

const args = process.argv.slice(2);
const suiteArg = args.find((a) => a.startsWith("--suite="))?.slice(8) ?? "all";
const suites = suiteArg === "all"
  ? ["bun", "node", "wasm-bun", "wasm-node", "browsers", "hermes"]
  : suiteArg.split(",");
const trials = Number(args.find((a) => a.startsWith("--trials="))?.slice(9) ?? 1);
const quick = args.includes("--quick");
const filter = args.find((a) => a.startsWith("--filter="))?.slice(9) ?? null;
const browsers = args.find((a) => a.startsWith("--browsers="))?.slice(11) ?? "chromium,firefox,webkit";
const outDir = resolve(root, args.find((a) => a.startsWith("--out-dir="))?.slice(10) ?? "results/ci");
mkdirSync(outDir, { recursive: true });

const env = { ...process.env, ...(quick ? { FLOOR_QUICK: "1" } : {}) };

function cmdLine(cmd, argv) {
  const r = spawnSync(cmd, argv, { encoding: "utf8" });
  return r.status === 0 ? r.stdout.trim() : "";
}

function baseRunner() {
  const isMac = process.platform === "darwin";
  const cpu = isMac
    ? cmdLine("sysctl", ["-n", "machdep.cpu.brand_string"])
    : cmdLine("bash", ["-lc", "lscpu | awk -F: '/Model name/ {gsub(/^ +/,\"\",$2); print $2; exit}'"]);
  const cpus = isMac ? Number(cmdLine("sysctl", ["-n", "hw.ncpu"]) || 0) : Number(cmdLine("nproc", []) || 0);
  const os = isMac ? `macOS ${cmdLine("sw_vers", ["-productVersion"])}` : `${process.platform} (${cmdLine("uname", ["-r"])})`;
  return { os, arch: process.arch, cpu, cpus };
}

function runJsonJob(cmd, argv) {
  const r = spawnSync(cmd, argv, { cwd: root, env, encoding: "utf8", maxBuffer: 64 << 20, timeout: 30 * 60e3, stdio: ["ignore", "pipe", "inherit"] });
  const line = (r.stdout ?? "").trim().split("\n").reverse().find((l) => l.startsWith("{"));
  if (r.status !== 0 || !line) {
    throw new Error(`${cmd} ${argv.join(" ")} failed (${r.status}):\n${(r.stdout ?? "").slice(-1000)}`);
  }
  return JSON.parse(line);
}

function mergePlatform(platform, trialFiles) {
  const outJson = join(outDir, `${platform}.json`);
  const outMd = join(outDir, `${platform}.md`);
  const r = spawnSync(
    "node",
    [join(repoRoot, "floors/scripts/aggregate.mjs"), "merge", "--out", outJson, "--md", outMd, ...trialFiles],
    { cwd: repoRoot, encoding: "utf8" },
  );
  if (r.status !== 0) throw new Error(r.stderr);
  console.error(`Merged ${platform} (${trialFiles.length} trials) -> ${outJson}`);
}

const runner = baseRunner();
const bunVer = cmdLine("bun", ["--version"]);
const nodeVer = cmdLine("node", ["--version"]);
const filterFlag = filter ? [`--filter=${filter}`] : [];
const nativeGroups = ["sync", "strings", "bytes", "records", "closures", "objects"];

for (const suite of suites) {
  if (suite === "bun" || suite === "node") {
    const pre = suite === "node" ? ["--no-warnings", "--expose-gc"] : [];
    const trialFiles = [];
    for (let t = 1; t <= trials; t++) {
      console.error(`=== ${suite} native trial ${t}/${trials} ===`);
      const cases = [];
      for (const g of nativeGroups) {
        const d = runJsonJob(suite, [...pre, "bench/native.mjs", g, ...filterFlag]);
        cases.push(...d.cases);
      }
      if (suite === "node") {
        const d = runJsonJob(suite, [...pre, "bench/native.mjs", "objects", "--exp", ...filterFlag]);
        cases.push(...d.cases);
      }
      for (const p of ["async", "events"]) {
        const d = runJsonJob(suite, [...pre, "bench/async.mjs", p, ...filterFlag]);
        cases.push(...d.cases);
      }
      if (!filter || /load/.test(filter)) {
        const d = runJsonJob("node", ["bench/load.mjs", `--runs=${quick ? 3 : 21}`, `--hosts=${suite}`]);
        cases.push(...d.cases);
      }
      const tf = join(outDir, `${suite}-trial-${t}.json`);
      writeFileSync(
        tf,
        JSON.stringify(
          {
            schema: 1,
            suite,
            platform: suite,
            library: "mitata 1.0.34",
            runner: { ...runner, runtime: suite === "bun" ? `bun ${bunVer}` : `node ${nodeVer}` },
            timestamp: new Date().toISOString(),
            cases,
          },
          null,
          2,
        ) + "\n",
      );
      trialFiles.push(tf);
    }
    mergePlatform(suite, trialFiles);
  } else if (suite === "wasm-bun" || suite === "wasm-node") {
    const host = suite === "wasm-bun" ? "bun" : "node";
    const pre = host === "node" ? ["--no-warnings", "--expose-gc"] : [];
    const trialFiles = [];
    for (let t = 1; t <= trials; t++) {
      console.error(`=== ${suite} trial ${t}/${trials} ===`);
      const d = runJsonJob(host, [...pre, "bench/wasm-host.mjs", ...filterFlag]);
      const tf = join(outDir, `${suite}-trial-${t}.json`);
      writeFileSync(
        tf,
        JSON.stringify(
          {
            schema: 1,
            suite,
            platform: suite,
            library: "mitata 1.0.34",
            runner: {
              ...runner,
              runtime: `${host} ${host === "bun" ? bunVer : nodeVer} (js-string builtins: ${d.builtins ?? "?"})`,
            },
            timestamp: new Date().toISOString(),
            cases: d.cases,
          },
          null,
          2,
        ) + "\n",
      );
      trialFiles.push(tf);
    }
    mergePlatform(suite, trialFiles);
  } else if (suite === "browsers") {
    const perBrowserTrials = new Map();
    for (let t = 1; t <= trials; t++) {
      console.error(`=== browsers (${browsers}) trial ${t}/${trials} ===`);
      const argv = ["bench/browser.mjs", `--browsers=${browsers}`, ...(quick ? ["--quick"] : []), ...filterFlag];
      const d = runJsonJob("node", argv);
      for (const b of d.browsers) {
        const tf = join(outDir, `${b.platform}-trial-${t}.json`);
        writeFileSync(
          tf,
          JSON.stringify(
            {
              schema: 1,
              suite: b.platform,
              platform: b.platform,
              library: "mitata 1.0.34 (via Playwright headless)",
              runner: {
                ...runner,
                runtime: `${b.browser} ${b.browserVersion} (js-string builtins: ${b.builtins ?? "?"}, COI=${b.crossOriginIsolated}, timerStep=${b.timerStepMs?.toFixed(3)}ms)`,
              },
              timestamp: new Date().toISOString(),
              cases: b.cases,
            },
            null,
            2,
          ) + "\n",
        );
        if (!perBrowserTrials.has(b.platform)) perBrowserTrials.set(b.platform, []);
        perBrowserTrials.get(b.platform).push(tf);
      }
    }
    for (const [plat, tfiles] of perBrowserTrials) {
      mergePlatform(plat, tfiles);
    }
  } else if (suite === "hermes") {
    const bin = join(root, "hermes/target/floors");
    const hbc = join(root, quick ? "hermes/target/bench-quick.hbc" : "hermes/target/bench.hbc");
    if (!existsSync(bin) || !existsSync(hbc)) {
      console.error(`hermes binary not built (${bin}); skipping`);
      continue;
    }
    const trialFiles = [];
    for (let t = 1; t <= trials; t++) {
      console.error(`=== hermes trial ${t}/${trials} ===`);
      const d = runJsonJob(bin, [hbc]);
      const tf = join(outDir, `hermes-trial-${t}.json`);
      writeFileSync(
        tf,
        JSON.stringify(
          {
            schema: 1,
            suite: "hermes",
            platform: "hermes",
            library: "Hermes C++ JSI runner (uniform warmup/trim/spread + Instrumentation heap bytes)",
            runner: { ...runner, runtime: "Hermes 260318099.0.9 (desktop JSI)" },
            timestamp: new Date().toISOString(),
            cases: d.cases,
          },
          null,
          2,
        ) + "\n",
      );
      trialFiles.push(tf);
    }
    mergePlatform("hermes", trialFiles);
  } else {
    throw new Error(`Unknown suite: ${suite}`);
  }
}
