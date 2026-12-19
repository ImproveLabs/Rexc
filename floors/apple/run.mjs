#!/usr/bin/env node
// Runs the Apple Divan floor benchmarks (and optionally rexc-today) for N independent trials,
// merges libmalloc allocation audit counts, and emits unified JSON + Markdown summary.
//
// Usage:
//   node floors/apple/run.mjs [--trials=3] [--filter=regex] [--rexc-today] [--out-dir=results]
import { spawnSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, "../..");

const args = process.argv.slice(2);
const trials = Number(args.find((a) => a.startsWith("--trials="))?.slice(9) ?? 1);
const filter = args.find((a) => a.startsWith("--filter="))?.slice(9) ?? null;
const includeRexcToday = args.includes("--rexc-today");
const outDir = resolve(here, args.find((a) => a.startsWith("--out-dir="))?.slice(10) ?? "results/ci");
mkdirSync(outDir, { recursive: true });

function sh(cmd, argv, cwd = here) {
  const r = spawnSync(cmd, argv, { cwd, encoding: "utf8", maxBuffer: 64 << 20 });
  if (r.status !== 0) {
    throw new Error(`${cmd} ${argv.join(" ")} failed (${r.status}):\n${r.stderr}\n${r.stdout}`);
  }
  return r.stdout;
}

function cmdLine(cmd, argv) {
  const r = spawnSync(cmd, argv, { encoding: "utf8" });
  return r.status === 0 ? r.stdout.trim() : "";
}

function runnerMeta() {
  const cpu = cmdLine("sysctl", ["-n", "machdep.cpu.brand_string"]);
  const cpus = Number(cmdLine("sysctl", ["-n", "hw.ncpu"]) || 0);
  const memBytes = Number(cmdLine("sysctl", ["-n", "hw.memsize"]) || 0);
  const macos = cmdLine("sw_vers", ["-productVersion"]);
  const swift = cmdLine("swiftc", ["--version"]).split("\n")[0];
  const rustc = cmdLine("rustc", ["--version"]);
  return {
    os: `macOS ${macos}`,
    arch: process.arch,
    cpu,
    cpus,
    memory_gb: Math.round(memBytes / (1024 ** 3)),
    runtime: `${rustc}; ${swift}`,
  };
}

function parseDurationNs(str) {
  const m = str.trim().match(/^([0-9]+(?:\.[0-9]+)?)\s*(ps|ns|µs|us|ms|s)$/);
  if (!m) return null;
  const val = Number(m[1]);
  switch (m[2]) {
    case "ps": return val / 1000;
    case "ns": return val;
    case "µs":
    case "us": return val * 1e3;
    case "ms": return val * 1e6;
    case "s": return val * 1e9;
    default: return null;
  }
}

function parseCaseId(id) {
  const at = id.indexOf("@");
  const left = id.slice(0, at);
  const right = id.slice(at + 1);
  const dot = left.indexOf(".");
  const slash = right.indexOf("/");
  return {
    area: left.slice(0, dot),
    operation: left.slice(dot + 1),
    platform: slash >= 0 ? right.slice(0, slash) : right,
    mechanism: slash >= 0 ? right.slice(slash + 1) : "",
  };
}

/**
 * Parses Divan's stdout table into case entries.
 * Handles both top-level benches and benches nested inside modules or with threads=[N].
 * Example lines:
 *   ├─ call.sync-add@apple/direct-bl   0.92 ns │ 1.15 ns │ 0.94 ns │ 0.95 ns │ 100 │ 1000000
 *   ╰─ object.clone-drop-contended-4t@apple/swift-retain-release
 *      ╰─ 4                            45.2 ns │ 60.1 ns │ 48.0 ns │ 49.1 ns │ 100 │ 100000
 */
function parseDivan(stdout, allocAudit) {
  const lines = stdout.split("\n");
  const cases = [];
  let pendingId = null;
  const idRe = /([a-z0-9-]+\.[a-z0-9-]+@[a-z0-9-]+(?:\/[a-z0-9-]+)?)/;

  for (const raw of lines) {
    const line = raw.replace(/\x1b\[[0-9;]*m/g, "").replace(/^[\s│]+/, "");
    const parts = line.split("│").map((p) => p.trim());
    const idMatch = parts[0]?.match(idRe);

    if (parts.length >= 4) {
      const fastest = parseDurationNs(parts[0].replace(/^.*?([0-9]+(?:\.[0-9]+)?\s*(?:ps|ns|µs|us|ms|s))$/, "$1"));
      const slowest = parseDurationNs(parts[1]);
      const median = parseDurationNs(parts[2]);
      const mean = parseDurationNs(parts[3]);
      if (fastest == null || median == null) {
        if (idMatch) pendingId = idMatch[1];
        continue;
      }
      let id = idMatch ? idMatch[1] : null;
      if (!id && pendingId && /[├╰]─\s*\d+\b/.test(parts[0])) {
        id = pendingId;
        pendingId = null;
      }
      if (!id) continue;
      const audit = allocAudit[id] ?? { ops_per_iter: 1, allocs_per_op: null, alloc_bytes_per_op: null };
      const div = audit.ops_per_iter || 1;
      const meta = parseCaseId(id);
      cases.push({
        id,
        ...meta,
        unit: "ns/op",
        min: fastest / div,
        median: median / div,
        mean: mean != null ? mean / div : null,
        max: slowest != null ? slowest / div : null,
        spread: slowest != null ? (slowest - fastest) / div : null,
        allocs_per_op: audit.allocs_per_op,
        alloc_bytes_per_op: audit.alloc_bytes_per_op,
      });
    } else if (idMatch) {
      pendingId = idMatch[1];
    }
  }
  return cases;
}

function buildAll() {
  console.error("Building Apple floors (Divan + alloc-audit)...");
  sh("cargo", ["build", "--release", "-p", "floors", "--benches", "--bin", "alloc-audit"]);
  if (includeRexcToday) {
    console.error("Building rexc-today (Divan + alloc-audit)...");
    sh("cargo", ["build", "--release", "-p", "rexc-today", "--benches", "--bin", "rexc-today-allocs"]);
  }
}

buildAll();

console.error("Running libmalloc allocation audit...");
const allocAudit = JSON.parse(sh("cargo", ["run", "--release", "-p", "floors", "--bin", "alloc-audit"]));
if (includeRexcToday) {
  const rtAudit = JSON.parse(sh("cargo", ["run", "--release", "-p", "rexc-today", "--bin", "rexc-today-allocs"]));
  Object.assign(allocAudit, rtAudit);
}

const runner = runnerMeta();
const trialFiles = [];

for (let t = 1; t <= trials; t++) {
  console.error(`=== Apple trial ${t}/${trials} ===`);
  const extra = filter ? [filter] : [];
  const outFloors = sh("cargo", ["bench", "-p", "floors", "--bench", "floors", "--", "--color=never", ...extra]);
  const outMain = sh("cargo", ["bench", "-p", "floors", "--bench", "main_actor", "--", "--color=never", ...extra]);
  let cases = [
    ...parseDivan(outFloors, allocAudit),
    ...parseDivan(outMain, allocAudit),
  ];
  if (includeRexcToday) {
    const outRt = sh("cargo", ["bench", "-p", "rexc-today", "--bench", "rexc_today", "--", "--color=never", ...extra]);
    const outRtMain = sh("cargo", ["bench", "-p", "rexc-today", "--bench", "rexc_today_main_actor", "--", "--color=never", ...extra]);
    cases = cases.concat(parseDivan(outRt, allocAudit), parseDivan(outRtMain, allocAudit));
  }
  const trialObj = {
    schema: 1,
    suite: includeRexcToday ? "apple+rexc-today" : "apple",
    platform: "apple",
    library: "divan 0.1.21 (AllocProfiler + libmalloc malloc_logger)",
    runner,
    timestamp: new Date().toISOString(),
    cases,
  };
  const trialFile = join(outDir, `apple-trial-${t}.json`);
  writeFileSync(trialFile, JSON.stringify(trialObj, null, 2) + "\n");
  trialFiles.push(trialFile);
  console.error(`  wrote ${trialFile} (${cases.length} cases)`);
}

const mergedJson = join(outDir, "apple.json");
const mergedMd = join(outDir, "apple.md");
sh("node", [join(repoRoot, "floors/scripts/aggregate.mjs"), "merge", "--out", mergedJson, "--md", mergedMd, ...trialFiles], repoRoot);
console.error(`Merged ${trials} trials -> ${mergedJson} and ${mergedMd}`);
