#!/usr/bin/env node
// Builds libfloors + JMH fat JAR, runs HotSpot JMH with `-prof gc` (multiple forks = independent trials),
// maps JMH JSON results to shared Case IDs, and merges them via floors/scripts/aggregate.mjs.
//
// Usage:
//   node floors/android/jmh/run.mjs [--forks=3] [--quick] [--filter=regex] [--skip-gradle] [--out-dir=results]
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const androidDir = resolve(here, "..");
const repoRoot = resolve(here, "../../..");

const args = process.argv.slice(2);
const quick = args.includes("--quick");
const skipGradle = args.includes("--skip-gradle");
const forks = Number(args.find((a) => a.startsWith("--forks="))?.slice(8) ?? (quick ? 1 : 3));
const filter = args.find((a) => a.startsWith("--filter="))?.slice(9) ?? null;
const outDir = resolve(here, args.find((a) => a.startsWith("--out-dir="))?.slice(10) ?? "results");
mkdirSync(outDir, { recursive: true });

function sh(cmd, argv, cwd = here, inherit = false) {
  const r = spawnSync(cmd, argv, {
    cwd,
    encoding: "utf8",
    maxBuffer: 64 << 20,
    stdio: inherit ? "inherit" : "pipe",
  });
  if (r.status !== 0) {
    throw new Error(`${cmd} ${argv.join(" ")} failed (${r.status}):\n${r.stderr ?? ""}\n${r.stdout ?? ""}`);
  }
  return r.stdout ?? "";
}

function resolveJavaHome() {
  if (process.env.JAVA_HOME && existsSync(join(process.env.JAVA_HOME, "bin/java"))) return process.env.JAVA_HOME;
  if (process.platform === "darwin") {
    const r = spawnSync("/usr/libexec/java_home", ["-v", "17"], { encoding: "utf8" });
    if (r.status === 0 && r.stdout.trim()) return r.stdout.trim();
  }
  throw new Error("JAVA_HOME not set and JDK 17 could not be located");
}

const javaHome = resolveJavaHome();
const javaBin = join(javaHome, "bin/java");

// 1. Build native JNI library for host OS (macOS .dylib or Linux .so)
const isMac = process.platform === "darwin";
const ext = isMac ? "dylib" : "so";
const jniOs = isMac ? "darwin" : "linux";
const nativeOutDir = join(here, "build/native");
mkdirSync(nativeOutDir, { recursive: true });
const libPath = join(nativeOutDir, `libfloors.${ext}`);
console.error(`Compiling ${libPath}...`);
const cc = isMac ? "clang" : "cc";
sh(cc, [
  "-O2", "-shared", "-fPIC", "-std=c11", "-D_GNU_SOURCE",
  `-I${join(javaHome, "include")}`,
  `-I${join(javaHome, "include", jniOs)}`,
  "-o", libPath,
  join(androidDir, "native/floors.c"),
  ...(isMac ? [] : ["-lpthread"]),
]);

// 2. Build JMH fat JAR
const jarPath = join(here, "build/libs/floors-jmh.jar");
if (!skipGradle || !existsSync(jarPath)) {
  const gradle = existsSync(join(here, "gradlew")) ? join(here, "gradlew") : "gradle";
  console.error(`Building JMH fat JAR with ${gradle}...`);
  sh(gradle, ["jmhJar", "--no-daemon"], here, true);
}

// 3. Run JMH with -prof gc and JSON output
const jmhJsonPath = join(outDir, "jmh-raw.json");
const jmhArgs = [
  "-jar", jarPath,
  "-bm", "avgt",
  "-tu", "ns",
  "-rf", "json",
  "-rff", jmhJsonPath,
  "-prof", "gc",
  "-f", String(forks),
  "-jvmArgsAppend", `-Dfloors.lib=${libPath}`,
  ...(quick ? ["-wi", "1", "-i", "2", "-w", "100ms", "-r", "100ms"] : ["-wi", "2", "-i", "4", "-w", "200ms", "-r", "250ms"]),
  ...(filter ? [filter] : []),
];
console.error(`Running JMH (${forks} forks)...`);
sh(javaBin, jmhArgs, here, true);

// 4. Map JMH benchmark names + params to shared Case IDs
const STR_KEY = ["ascii-16", "nonascii-16", "ascii-1k", "nonascii-1k"];
const M1 = [
  "call.sync-add@hotspot/static-a",
  "call.sync-add@hotspot/static-varargs",
  "call.sync-add@hotspot/virtual-final",
  "call.sync-add@hotspot/nonvirtual",
  "call.sync-add@hotspot/interface",
  "call.sync-add@hotspot/static-getenv",
  "call.sync-add@hotspot/static-attach-daemon",
  "call.sync-add@hotspot/static-attach",
  "call.sync-add@hotspot/static-tls-env",
  "load.module-lookup@hotspot/getenv",
  "load.module-lookup@hotspot/attach-daemon",
  "load.module-lookup@hotspot/attach",
  "load.module-lookup@hotspot/tls-env",
];
const M3A = {
  0: "new-string-utf",
  1: "new-string-utf16",
  2: "direct-buf-utf8",
  3: "direct-buf-latin1",
  4: "byte-array-utf8",
  5: "new-string-utf-alone",
  6: "new-string-utf16-alone",
};
const M3B = {
  utfChars: "get-string-utf-chars",
  critical: "get-string-critical",
  chars: "get-string-chars",
  region: "get-string-region",
  utfRegion: "get-string-utf-region",
  encodeArrayRegion: "encode-byte-array-region",
  encodeArrayCritical: "encode-byte-array-critical",
  encodeDirectBufCritical: "encode-direct-buf-critical",
  kotlinUtf8DirectBufCritical: "kotlin-utf8-direct-buf-critical",
  kotlinUtf8ArrayBulkCritical: "kotlin-utf8-array-bulk-critical",
  charsetEncoderDirectBufCritical: "charset-encoder-direct-buf-critical",
};
const M9 = ["global-ref", "local-ref", "weak-global-ref", "weak-upgrade-local"];

const DIRECT_MAP = {
  "G02CallK2R.k2rExternal": "call.platform-to-rust-add@hotspot/external",
  "G02CallK2R.k2rFastNative": "call.platform-to-rust-add@hotspot/fast-native",
  "G02CallK2R.k2rCriticalNative": "call.platform-to-rust-add@hotspot/critical-native",

  "G05Records.scalarR2KNewObject": "record.scalar-r-to-k@hotspot/new-object",
  "G05Records.scalarR2KFlattenedArgs": "record.scalar-r-to-k@hotspot/flattened-args",
  "G05Records.scalarR2KFlattenedBuild": "record.scalar-r-to-k@hotspot/flattened-args-build",
  "G05Records.scalarR2KDirectBuf": "record.scalar-r-to-k@hotspot/direct-buf",
  "G05Records.scalarR2KDirectBufBuild": "record.scalar-r-to-k@hotspot/direct-buf-build",
  "G05Records.scalarK2RObjectGetFields": "record.scalar-k-to-r@hotspot/object-get-fields",
  "G05Records.scalarK2RFlattenedExternal": "record.scalar-k-to-r@hotspot/flattened-external",
  "G05Records.scalarK2RFlattenedFastNative": "record.scalar-k-to-r@hotspot/flattened-fast-native",
  "G05Records.scalarK2RFlattenedCriticalNative": "record.scalar-k-to-r@hotspot/flattened-critical-native",
  "G05Records.scalarK2RDirectBufCritical": "record.scalar-k-to-r@hotspot/direct-buf-critical",
  "G05Records.mixedR2KObjects": "record.mixed-r-to-k@hotspot/objects",
  "G05Records.mixedR2KFlattenedArgs": "record.mixed-r-to-k@hotspot/flattened-args",
  "G05Records.mixedR2KDirectBuf": "record.mixed-r-to-k@hotspot/direct-buf",
  "G05Records.mixedK2RObjectGetFields": "record.mixed-k-to-r@hotspot/object-get-fields",
  "G05Records.mixedK2RFlattenedArgs": "record.mixed-k-to-r@hotspot/flattened-args",
  "G05Records.mixedK2RDirectBufCritical": "record.mixed-k-to-r@hotspot/direct-buf-critical",
  "G05Records.list100R2KObjectArray": "record.list-100@hotspot/r-to-k-object-array",
  "G05Records.list100R2KArrayList": "record.list-100@hotspot/r-to-k-array-list",
  "G05Records.list100R2KDirectBufBuild": "record.list-100@hotspot/r-to-k-direct-buf-build",
  "G05Records.list100R2KDirectBufNoObj": "record.list-100@hotspot/r-to-k-direct-buf-no-obj",
  "G05Records.list100K2RListGetFields": "record.list-100@hotspot/k-to-r-list-get-fields",
  "G05Records.list100K2RArrayGetFields": "record.list-100@hotspot/k-to-r-array-get-fields",
  "G05Records.list100K2RDirectBufCritical": "record.list-100@hotspot/k-to-r-direct-buf-critical",

  "G06Closures.intStaticExternal": "closure.int-to-int@hotspot/static-external",
  "G06Closures.intStaticFastNative": "closure.int-to-int@hotspot/static-fast-native",
  "G06Closures.intStaticCriticalNative": "closure.int-to-int@hotspot/static-critical-native",
  "G06Closures.intFunInterfaceCritical": "closure.int-to-int@hotspot/fun-interface-critical",
  "G06Closures.intFunInterfaceExternal": "closure.int-to-int@hotspot/fun-interface-external",
  "G06Closures.intInstanceExternal": "closure.int-to-int@hotspot/instance-external",
  "G06Closures.intInstanceFastNative": "closure.int-to-int@hotspot/instance-fast-native",
  "G06Closures.intBoxedLambdaCritical": "closure.int-to-int@hotspot/boxed-lambda-critical",
  "G06Closures.recFunInterfaceCriticalPrims": "closure.record-arg@hotspot/fun-interface-critical-prims",
  "G06Closures.recFunInterfaceFastObject": "closure.record-arg@hotspot/fun-interface-fast-object",
  "G06Closures.recFunInterfaceDirectBufCritical": "closure.record-arg@hotspot/fun-interface-direct-buf-critical",

  "G07Async.noSuspendPlainCallback": "async.no-suspend@hotspot/plain-callback",
  "G07Async.noSuspendStdlibStartCoroutine": "async.no-suspend@hotspot/stdlib-start-coroutine",
  "G07Async.noSuspendKotlinxUnconfined": "async.no-suspend@hotspot/kotlinx-unconfined",
  "G07Async.suspendStdlibParkedFutex": "async.suspend@hotspot/stdlib-parked-futex",
  "G07Async.suspendKotlinxDefaultFutex": "async.suspend@hotspot/kotlinx-default-futex",
  "G07Async.suspendWorkerParkFutex": "async.suspend@hotspot/worker-park-futex",
  "G07Async.suspendWorkerParkSpin": "async.suspend@hotspot/worker-park-spin",
  "G07Async.wakeNativePingPongFutex": "async.wake@hotspot/native-pingpong-futex",
  "G07Async.wakeNativePingPongSpin": "async.wake@hotspot/native-pingpong-spin",

  "G08Events.smallExternal": "event.scalar@hotspot/external",
  "G08Events.smallFastNative": "event.scalar@hotspot/fast-native",
  "G08Events.smallCriticalNative": "event.scalar@hotspot/critical-native",
  "G08Events.smallDirectBufCritical": "event.scalar@hotspot/direct-buf-critical",
  "G08Events.string16FastNativeUtfRegion": "event.string@hotspot/fast-native-utf-region",
  "G08Events.string16DirectBufCritical": "event.string@hotspot/direct-buf-critical",

  "G10Buffer.fieldByteBufferPutGet": "buffer.field-platform@hotspot/byte-buffer-put-get",
  "G10Buffer.fieldByteBufferGet": "buffer.field-platform@hotspot/byte-buffer-get",
  "G10Buffer.fieldByteBufferPut": "buffer.field-platform@hotspot/byte-buffer-put",
  "G10Buffer.fieldVarHandleSetGet": "buffer.field-platform@hotspot/varhandle-set-get",
  "G10Buffer.fieldVarHandleAcqRel": "buffer.field-platform@hotspot/varhandle-acq-rel",
  "G10Buffer.fieldUnsafePutGet": "buffer.field-platform@hotspot/unsafe-put-get",
  "G10Buffer.rustVolatilePtr": "buffer.field-rust@hotspot/volatile-ptr",
  "G10Buffer.rustAtomicAcquire": "buffer.field-rust@hotspot/atomic-acquire",
  "G10Buffer.addressGetDirectBufferAddress": "buffer.address@hotspot/get-direct-buffer-address",
  "G10Buffer.addressGetDirectBufferCapacity": "buffer.address@hotspot/get-direct-buffer-capacity",
};

const BYTES_MAP = {
  r2kByteArrayRegion: ["r-to-k", "byte-array-region"],
  r2kNewDirectByteBuffer: ["r-to-k", "new-direct-byte-buffer"],
  r2kSharedDirectBuf: ["r-to-k", "shared-direct-buf"],
  k2rGetByteArrayRegion: ["k-to-r", "get-byte-array-region"],
  k2rGetPrimitiveArrayCritical: ["k-to-r", "get-primitive-array-critical"],
  k2rGetByteArrayElements: ["k-to-r", "get-byte-array-elements"],
  k2rDirectBufAddrCap: ["k-to-r", "direct-buf-addr-cap"],
  k2rSharedDirectBufCritical: ["k-to-r", "shared-direct-buf-critical"],
  k2rArrayPutDirectBufCritical: ["k-to-r", "array-put-direct-buf-critical"],
};

function mapJmhToId(entry) {
  const short = entry.benchmark.replace(/^floors\.jmh\.FloorsJmh\./, "");
  const p = entry.params ?? {};
  if (DIRECT_MAP[short]) return DIRECT_MAP[short];
  if (short === "G01CallR2K.callR2K") return M1[Number(p.mode)];
  if (short === "G03aStringsR2K.strR2K") return `string.r-to-k-${STR_KEY[Number(p.which)]}@hotspot/${M3A[Number(p.mode)]}`;
  if (short === "G03aStringsR2KLatin1.strR2KLatin1") return `string.r-to-k-${STR_KEY[Number(p.which)]}@hotspot/direct-buf-latin1`;
  if (short.startsWith("G03bStringsK2R.")) {
    const fn = short.slice("G03bStringsK2R.".length);
    return `string.k-to-r-${STR_KEY[Number(p.which)]}@hotspot/${M3B[fn]}`;
  }
  if (short.startsWith("G04Bytes.")) {
    const fn = short.slice("G04Bytes.".length);
    const sz = Number(p.size) === 1024 ? "1k" : "64k";
    const [dir, mech] = BYTES_MAP[fn];
    return `bytes.${dir}-${sz}@hotspot/${mech}`;
  }
  if (short === "G09Refs.refPair1t") return `object.clone-drop@hotspot/${M9[Number(p.mode)]}`;
  if (short === "G09Refs.refPair4t") return `object.clone-drop-4t@hotspot/${M9[Number(p.mode)]}`;
  throw new Error(`Unmapped JMH benchmark: ${entry.benchmark} ${JSON.stringify(p)}`);
}

function median(xs) {
  const s = [...xs].sort((a, b) => a - b);
  return s.length % 2 ? s[s.length >> 1] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2;
}

function cmdLine(cmd, argv) {
  const r = spawnSync(cmd, argv, { encoding: "utf8" });
  return r.status === 0 ? r.stdout.trim() : "";
}

function runnerMeta(jmhData) {
  const cpu = isMac
    ? cmdLine("sysctl", ["-n", "machdep.cpu.brand_string"])
    : cmdLine("bash", ["-lc", "lscpu | awk -F: '/Model name/ {gsub(/^ +/,\"\",$2); print $2; exit}'"]);
  const cpus = isMac ? Number(cmdLine("sysctl", ["-n", "hw.ncpu"]) || 0) : Number(cmdLine("nproc", []) || 0);
  const sample = jmhData[0] ?? {};
  return {
    os: `${process.platform} (${cmdLine("uname", ["-r"])})`,
    arch: process.arch,
    cpu,
    cpus,
    runtime: `${sample.vmName ?? "HotSpot"} ${sample.jdkVersion ?? ""} (JMH ${sample.jmhVersion ?? "1.37"})`,
  };
}

const raw = JSON.parse(readFileSync(jmhJsonPath, "utf8"));
const runner = runnerMeta(raw);
const numTrials = Math.max(1, ...raw.map((e) => e.primaryMetric?.rawData?.length ?? 1));
const trialFiles = [];

for (let t = 0; t < numTrials; t++) {
  const cases = [];
  for (const entry of raw) {
    const id = mapJmhToId(entry);
    const [left, right] = id.split("@");
    const [area, operation] = left.split(".");
    const [platform, mechanism] = right.split("/");
    const forkData = entry.primaryMetric.rawData[t] ?? entry.primaryMetric.rawData[0];
    const min = Math.min(...forkData);
    const med = median(forkData);
    const max = Math.max(...forkData);
    const mean = forkData.reduce((a, b) => a + b, 0) / forkData.length;
    const gcMetric = entry.secondaryMetrics?.["gc.alloc.rate.norm"];
    const gcFork = gcMetric?.rawData?.[t];
    const allocBytes = gcFork ? median(gcFork) : (gcMetric?.score ?? null);
    cases.push({
      id,
      area,
      operation,
      platform,
      mechanism,
      unit: "ns/op",
      min,
      median: med,
      mean,
      max,
      spread: max - min,
      allocs_per_op: null,
      alloc_bytes_per_op: allocBytes,
    });
  }
  const trialFile = join(outDir, `hotspot-trial-${t + 1}.json`);
  writeFileSync(
    trialFile,
    JSON.stringify(
      {
        schema: 1,
        suite: "hotspot",
        platform: "hotspot",
        library: "JMH 1.37 (-prof gc)",
        runner,
        timestamp: new Date().toISOString(),
        cases,
      },
      null,
      2,
    ) + "\n",
  );
  trialFiles.push(trialFile);
}

sh("node", [
  join(repoRoot, "floors/scripts/aggregate.mjs"),
  "merge",
  "--out", join(outDir, "hotspot.json"),
  "--md", join(outDir, "hotspot.md"),
  ...trialFiles,
], repoRoot);
console.error(`Wrote ${join(outDir, "hotspot.json")} and ${join(outDir, "hotspot.md")}`);
