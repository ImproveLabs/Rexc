#!/usr/bin/env node
// Runs Android ART benchmarks via `androidx.benchmark` (`connectedAndroidTest`) for N trials,
// parses `*-benchmarkData.json`, scales batched C loops to per-op ns/op & allocs/op, maps to
// shared Case IDs (`@art-emulator` or `@quest`), and merges via floors/scripts/aggregate.mjs.
//
// Usage:
//   node floors/android/benchmark/run.mjs [--platform=art-emulator|quest] [--trials=3] [--out-dir=results] [--parse-only=<json...>]
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, "../../..");

const args = process.argv.slice(2);
const platform = args.find((a) => a.startsWith("--platform="))?.slice(11) ?? "art-emulator";
const trials = Math.max(1, Number(args.find((a) => a.startsWith("--trials="))?.slice(9) || 1));
const outDir = resolve(here, args.find((a) => a.startsWith("--out-dir="))?.slice(10) ?? "results");
const parseOnly = args.filter((a) => a.startsWith("--parse-only=")).map((a) => a.slice(13));
mkdirSync(outDir, { recursive: true });

function sh(cmd, argv, cwd = here, inherit = false) {
  const r = spawnSync(cmd, argv, { cwd, encoding: "utf8", maxBuffer: 64 << 20, stdio: inherit ? "inherit" : "pipe" });
  if (r.status !== 0) {
    throw new Error(`${cmd} ${argv.join(" ")} failed (${r.status}):\n${r.stderr ?? ""}\n${r.stdout ?? ""}`);
  }
  return r.stdout ?? "";
}

function findBenchmarkJsons(dir) {
  const out = [];
  if (!existsSync(dir)) return out;
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    const st = statSync(full);
    if (st.isDirectory()) out.push(...findBenchmarkJsons(full));
    else if (name.endsWith("benchmarkData.json")) out.push(full);
  }
  return out;
}

// Map Kotlin @Test method name -> [area.operation, mechanism, batchSize]
const TEST_MAP = {
  g01_call_r2k_static_a: ["call.sync-add", "static-a", 200],
  g01_call_r2k_static_varargs: ["call.sync-add", "static-varargs", 200],
  g01_call_r2k_virtual_final: ["call.sync-add", "virtual-final", 200],
  g01_call_r2k_nonvirtual: ["call.sync-add", "nonvirtual", 200],
  g01_call_r2k_interface: ["call.sync-add", "interface", 200],
  g01_call_r2k_static_getenv: ["call.sync-add", "static-getenv", 200],
  g01_call_r2k_static_attach_daemon: ["call.sync-add", "static-attach-daemon", 200],
  g01_call_r2k_static_attach: ["call.sync-add", "static-attach", 200],
  g01_call_r2k_static_tls_env: ["call.sync-add", "static-tls-env", 200],
  g01_env_lookup_getenv: ["load.module-lookup", "getenv", 200],
  g01_env_lookup_attach_daemon: ["load.module-lookup", "attach-daemon", 200],
  g01_env_lookup_attach: ["load.module-lookup", "attach", 200],
  g01_env_lookup_tls_env: ["load.module-lookup", "tls-env", 200],

  g02_call_k2r_external: ["call.platform-to-rust-add", "external", 1],
  g02_call_k2r_fast_native: ["call.platform-to-rust-add", "fast-native", 1],
  g02_call_k2r_critical_native: ["call.platform-to-rust-add", "critical-native", 1],

  g04_bytes_r2k_1k_byte_array_region: ["bytes.r-to-k-1k", "byte-array-region", 20],
  g04_bytes_r2k_1k_new_direct_byte_buffer: ["bytes.r-to-k-1k", "new-direct-byte-buffer", 20],
  g04_bytes_r2k_1k_shared_direct_buf: ["bytes.r-to-k-1k", "shared-direct-buf", 20],
  g04_bytes_k2r_1k_get_byte_array_region: ["bytes.k-to-r-1k", "get-byte-array-region", 1],
  g04_bytes_k2r_1k_get_primitive_array_critical: ["bytes.k-to-r-1k", "get-primitive-array-critical", 1],
  g04_bytes_k2r_1k_get_byte_array_elements: ["bytes.k-to-r-1k", "get-byte-array-elements", 1],
  g04_bytes_k2r_1k_direct_buf_addr_cap: ["bytes.k-to-r-1k", "direct-buf-addr-cap", 1],
  g04_bytes_k2r_1k_shared_direct_buf_critical: ["bytes.k-to-r-1k", "shared-direct-buf-critical", 1],
  g04_bytes_k2r_1k_array_put_direct_buf_critical: ["bytes.k-to-r-1k", "array-put-direct-buf-critical", 1],

  g04_bytes_r2k_64k_byte_array_region: ["bytes.r-to-k-64k", "byte-array-region", 20],
  g04_bytes_r2k_64k_new_direct_byte_buffer: ["bytes.r-to-k-64k", "new-direct-byte-buffer", 20],
  g04_bytes_r2k_64k_shared_direct_buf: ["bytes.r-to-k-64k", "shared-direct-buf", 20],
  g04_bytes_k2r_64k_get_byte_array_region: ["bytes.k-to-r-64k", "get-byte-array-region", 1],
  g04_bytes_k2r_64k_get_primitive_array_critical: ["bytes.k-to-r-64k", "get-primitive-array-critical", 1],
  g04_bytes_k2r_64k_get_byte_array_elements: ["bytes.k-to-r-64k", "get-byte-array-elements", 1],
  g04_bytes_k2r_64k_direct_buf_addr_cap: ["bytes.k-to-r-64k", "direct-buf-addr-cap", 1],
  g04_bytes_k2r_64k_shared_direct_buf_critical: ["bytes.k-to-r-64k", "shared-direct-buf-critical", 1],
  g04_bytes_k2r_64k_array_put_direct_buf_critical: ["bytes.k-to-r-64k", "array-put-direct-buf-critical", 1],

  g05_scalar_r2k_new_object: ["record.scalar-r-to-k", "new-object", 100],
  g05_scalar_r2k_flattened_args: ["record.scalar-r-to-k", "flattened-args", 100],
  g05_scalar_r2k_flattened_args_build: ["record.scalar-r-to-k", "flattened-args-build", 100],
  g05_scalar_r2k_direct_buf: ["record.scalar-r-to-k", "direct-buf", 100],
  g05_scalar_r2k_direct_buf_build: ["record.scalar-r-to-k", "direct-buf-build", 100],
  g05_scalar_k2r_object_get_fields: ["record.scalar-k-to-r", "object-get-fields", 1],
  g05_scalar_k2r_flattened_external: ["record.scalar-k-to-r", "flattened-external", 1],
  g05_scalar_k2r_flattened_fast_native: ["record.scalar-k-to-r", "flattened-fast-native", 1],
  g05_scalar_k2r_flattened_critical_native: ["record.scalar-k-to-r", "flattened-critical-native", 1],
  g05_scalar_k2r_direct_buf_critical: ["record.scalar-k-to-r", "direct-buf-critical", 1],
  g05_scalar_k2r_pinned_int_array_critical: ["record.scalar-k-to-r", "pinned-int-array-critical", 1],
  g05_mixed_r2k_objects: ["record.mixed-r-to-k", "objects", 50],
  g05_mixed_r2k_flattened_args: ["record.mixed-r-to-k", "flattened-args", 50],
  g05_mixed_r2k_direct_buf: ["record.mixed-r-to-k", "direct-buf", 50],
  g05_mixed_r2k_pinned_byte_array: ["record.mixed-r-to-k", "pinned-byte-array", 50],
  g05_mixed_k2r_object_get_fields: ["record.mixed-k-to-r", "object-get-fields", 1],
  g05_mixed_k2r_flattened_args: ["record.mixed-k-to-r", "flattened-args", 1],
  g05_mixed_k2r_direct_buf_critical: ["record.mixed-k-to-r", "direct-buf-critical", 1],
  g05_list100_r2k_object_array: ["record.list-100", "r-to-k-object-array", 10],
  g05_list100_r2k_array_list: ["record.list-100", "r-to-k-array-list", 10],
  g05_list100_r2k_direct_buf_build: ["record.list-100", "r-to-k-direct-buf-build", 10],
  g05_list100_r2k_direct_buf_no_obj: ["record.list-100", "r-to-k-direct-buf-no-obj", 10],
  g05_list100_k2r_list_get_fields: ["record.list-100", "k-to-r-list-get-fields", 1],
  g05_list100_k2r_array_get_fields: ["record.list-100", "k-to-r-array-get-fields", 1],
  g05_list100_k2r_direct_buf_critical: ["record.list-100", "k-to-r-direct-buf-critical", 1],

  g06_closure_int_static_external: ["closure.int-to-int", "static-external", 1],
  g06_closure_int_static_fast_native: ["closure.int-to-int", "static-fast-native", 1],
  g06_closure_int_static_critical_native: ["closure.int-to-int", "static-critical-native", 1],
  g06_closure_int_fun_interface_critical: ["closure.int-to-int", "fun-interface-critical", 1],
  g06_closure_int_fun_interface_external: ["closure.int-to-int", "fun-interface-external", 1],
  g06_closure_int_instance_external: ["closure.int-to-int", "instance-external", 1],
  g06_closure_int_instance_fast_native: ["closure.int-to-int", "instance-fast-native", 1],
  g06_closure_int_boxed_lambda_critical: ["closure.int-to-int", "boxed-lambda-critical", 1],
  g06_closure_rec_fun_interface_critical_prims: ["closure.record-arg", "fun-interface-critical-prims", 1],
  g06_closure_rec_fun_interface_fast_object: ["closure.record-arg", "fun-interface-fast-object", 1],
  g06_closure_rec_fun_interface_direct_buf_critical: ["closure.record-arg", "fun-interface-direct-buf-critical", 1],

  g07_async_no_suspend_plain_callback: ["async.no-suspend", "plain-callback", 100],
  g07_async_no_suspend_stdlib_start_coroutine: ["async.no-suspend", "stdlib-start-coroutine", 100],
  g07_async_no_suspend_kotlinx_unconfined: ["async.no-suspend", "kotlinx-unconfined", 100],
  g07_async_suspend_stdlib_parked_futex: ["async.suspend", "stdlib-parked-futex", 20],
  g07_async_suspend_kotlinx_default_futex: ["async.suspend", "kotlinx-default-futex", 20],
  g07_async_suspend_worker_park_futex: ["async.suspend", "worker-park-futex", 20],
  g07_async_suspend_worker_park_spin: ["async.suspend", "worker-park-spin", 50],
  g07_async_wake_native_pingpong_futex: ["async.wake", "native-pingpong-futex", 100],
  g07_async_wake_native_pingpong_spin: ["async.wake", "native-pingpong-spin", 500],

  g08_event_small_external: ["event.scalar", "external", 1],
  g08_event_small_fast_native: ["event.scalar", "fast-native", 1],
  g08_event_small_critical_native: ["event.scalar", "critical-native", 1],
  g08_event_small_direct_buf_critical: ["event.scalar", "direct-buf-critical", 1],
  g08_event_string16_fast_native_utf_region: ["event.string", "fast-native-utf-region", 1],
  g08_event_string16_direct_buf_critical: ["event.string", "direct-buf-critical", 1],

  g09_ref_1t_global: ["object.clone-drop", "global-ref", 200],
  g09_ref_1t_local: ["object.clone-drop", "local-ref", 200],
  g09_ref_1t_weak_global: ["object.clone-drop", "weak-global-ref", 200],
  g09_ref_1t_weak_upgrade_local: ["object.clone-drop", "weak-upgrade-local", 200],
  g09_ref_4t_global: ["object.clone-drop-4t", "global-ref", 2000],
  g09_ref_4t_local: ["object.clone-drop-4t", "local-ref", 2000],
  g09_ref_4t_weak_global: ["object.clone-drop-4t", "weak-global-ref", 2000],
  g09_ref_4t_weak_upgrade_local: ["object.clone-drop-4t", "weak-upgrade-local", 2000],

  g10_buf_platform_put_get: ["buffer.field-platform", "byte-buffer-put-get", 1],
  g10_buf_platform_get: ["buffer.field-platform", "byte-buffer-get", 1],
  g10_buf_platform_put: ["buffer.field-platform", "byte-buffer-put", 1],
  g10_buf_platform_unsafe_put_get: ["buffer.field-platform", "unsafe-put-get", 1],
  g10_buf_platform_pinned_int_array: ["buffer.field-platform", "pinned-int-array", 1],
  g10_buf_rust_volatile_pinned_int_array: ["buffer.field-rust", "volatile-pinned-int-array", 500],
  g10_buf_rust_volatile_ptr: ["buffer.field-rust", "volatile-ptr", 500],
  g10_buf_rust_atomic_acquire: ["buffer.field-rust", "atomic-acquire", 500],
  g10_buf_address_get_addr: ["buffer.address", "get-direct-buffer-address", 500],
  g10_buf_address_get_cap: ["buffer.address", "get-direct-buffer-capacity", 500],
};

function mapTestName(name) {
  // androidx.benchmark prepends suppressed error tags (e.g. EMULATOR_, UNLOCKED_, LOW-BATTERY_) to benchmark names.
  const clean = name.replace(/^(?:[A-Z][A-Z0-9-]*_)+(?=g\d\d)/, "");
  if (TEST_MAP[clean]) return TEST_MAP[clean];
  const m3a = clean.match(/^g03a_(ascii16|nonascii16|ascii1k|nonascii1k)_(.+)$/);
  if (m3a) {
    const key = m3a[1].replace("16", "-16").replace("1k", "-1k");
    return [`string.r-to-k-${key}`, m3a[2].replaceAll("_", "-"), 100];
  }
  const m3b = clean.match(/^g03b_(ascii16|nonascii16|ascii1k|nonascii1k)_(.+)$/);
  if (m3b) {
    const key = m3b[1].replace("16", "-16").replace("1k", "-1k");
    return [`string.k-to-r-${key}`, m3b[2].replaceAll("_", "-"), 1];
  }
  throw new Error(`Unmapped androidx.benchmark test: ${name}`);
}

function parseBenchmarkData(filePath) {
  const raw = JSON.parse(readFileSync(filePath, "utf8"));
  const ctx = raw.context ?? {};
  const b = ctx.build ?? {};
  const cases = [];
  for (const bm of raw.benchmarks ?? []) {
    const [areaOp, mech, batch] = mapTestName(bm.name);
    const [area, operation] = areaOp.split(".");
    const id = `${areaOp}@${platform}/${mech}`;
    const t = bm.metrics?.timeNs;
    const a = bm.metrics?.allocationCount;
    if (!t) continue;
    cases.push({
      id,
      area,
      operation,
      platform,
      mechanism: mech,
      unit: "ns/op",
      min: t.minimum / batch,
      median: t.median / batch,
      mean: t.runs?.length ? t.runs.reduce((x, y) => x + y, 0) / t.runs.length / batch : t.median / batch,
      max: t.maximum / batch,
      spread: (t.maximum - t.minimum) / batch,
      allocs_per_op: a ? a.median / batch : null,
      alloc_bytes_per_op: null,
    });
  }
  const arch = b.device ?? (platform === "art-emulator" ? "x86_64 emulator" : "arm64");
  const isEmu = platform === "art-emulator";
  return {
    schema: 1,
    suite: platform,
    platform,
    library: "androidx.benchmark 1.4.1 (BenchmarkRule)",
    runner: {
      os: `Android API ${b.version?.sdk ?? "?"} (${b.model ?? "?"})`,
      arch: isEmu ? "x86_64 (ART emulator, NOT Quest arm64)" : arch,
      cpu: `${b.brand ?? ""} ${b.model ?? ""} (${ctx.cpuCoreCount ?? "?"} cores @ ${ctx.cpuMaxFreqHz ? (ctx.cpuMaxFreqHz / 1e9).toFixed(2) + " GHz" : "?"})`.trim(),
      cpus: ctx.cpuCoreCount ?? 0,
      runtime: `ART (API ${b.version?.sdk ?? "?"}, lockedClocks=${ctx.cpuLocked ?? false})`,
      note: isEmu ? "x86_64 ART on Linux KVM emulator; not Quest 3 arm64 hardware" : "Physical device",
    },
    timestamp: new Date().toISOString(),
    cases,
  };
}

const rawJsonFiles = [];
if (parseOnly.length) {
  rawJsonFiles.push(...parseOnly);
} else {
  const gradle = existsSync(join(here, "gradlew")) ? join(here, "gradlew") : "gradle";
  const adb = process.env.ANDROID_SERIAL ? ["adb", "-s", process.env.ANDROID_SERIAL] : ["adb"];
  // Enable hidden API access on device/emulator if permitted so pinned-array floor cases also run.
  spawnSync(adb[0], [...adb.slice(1), "shell", "settings", "put", "global", "hidden_api_policy", "1"], { stdio: "ignore" });
  const outRoot = join(here, "build/outputs/connected_android_test_additional_output");
  for (let t = 1; t <= trials; t++) {
    console.error(`=== Android ART (${platform}) trial ${t}/${trials} ===`);
    sh(gradle, ["connectedReleaseAndroidTest", "--rerun", "--no-daemon"], here, true);
    const found = findBenchmarkJsons(outRoot);
    if (!found.length) throw new Error(`No benchmarkData.json found under ${outRoot}`);
    found.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
    const copyPath = join(outDir, `${platform}-raw-${t}.json`);
    writeFileSync(copyPath, readFileSync(found[0]));
    rawJsonFiles.push(copyPath);
  }
}

const trialFiles = rawJsonFiles.map((f, idx) => {
  const parsed = parseBenchmarkData(f);
  const out = join(outDir, `${platform}-trial-${idx + 1}.json`);
  writeFileSync(out, JSON.stringify(parsed, null, 2) + "\n");
  return out;
});

sh("node", [
  join(repoRoot, "floors/scripts/aggregate.mjs"),
  "merge",
  "--out", join(outDir, `${platform}.json`),
  "--md", join(outDir, `${platform}.md`),
  ...trialFiles,
], repoRoot);
console.error(`Wrote ${join(outDir, `${platform}.json`)} and ${join(outDir, `${platform}.md`)}`);
