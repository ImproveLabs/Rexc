// Benchmark harness backed by `mitata`, shared across Bun, Node, and headless browsers
// (Playwright Chromium, Firefox, WebKit). Emits unified Case ID entries with min, median (p50),
// mean, max, spread (p99 - min), and heap bytes/op where the runtime exposes heap stats.
import { measure, do_not_optimize } from "../node_modules/mitata/src/main.mjs";

export { do_not_optimize };
export const results = [];

const isQuick = Boolean(globalThis.process?.env?.FLOOR_QUICK);
let config = {
  quick: isQuick,
  browser: false,
  filter: null,
};

export function configure(options) {
  config = { ...config, ...options };
}

let heapFnPromise = null;
function getHeapFn() {
  if (!heapFnPromise) {
    heapFnPromise = (async () => {
      if (globalThis.Bun) {
        try {
          const { memoryUsage } = await import("bun:jsc");
          return () => memoryUsage().current;
        } catch {}
      }
      if (globalThis.process?.versions?.node) {
        try {
          const { getHeapStatistics } = await import("node:v8");
          getHeapStatistics();
          return () => {
            const m = getHeapStatistics();
            return m.used_heap_size + m.malloced_memory;
          };
        } catch {}
      }
      return undefined;
    })();
  }
  return heapFnPromise;
}

export function parseCaseId(id) {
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

export const fmt = (x) => (x >= 1000 ? x.toFixed(0) : x >= 100 ? x.toFixed(1) : x.toFixed(2));

function skip(id) {
  return config.filter && !config.filter.test(id);
}

function recordStats(id, stats, divisor, unit) {
  const meta = parseCaseId(id);
  const min = stats.min / divisor;
  const median = stats.p50 / divisor;
  const mean = stats.avg / divisor;
  const max = stats.max / divisor;
  const p99 = (stats.p99 ?? stats.max) / divisor;
  const spread = p99 - min;
  const allocBytes = stats.heap && Number.isFinite(stats.heap.avg) ? stats.heap.avg / divisor : null;
  const entry = {
    id,
    ...meta,
    unit,
    min,
    median,
    mean,
    max,
    spread,
    allocs_per_op: null,
    alloc_bytes_per_op: unit === "ns/op" ? allocBytes : null,
    samples: stats.samples?.length ?? 0,
  };
  results.push(entry);
  const heapStr = entry.alloc_bytes_per_op != null ? `  heap ${entry.alloc_bytes_per_op.toFixed(1)} B/op` : "";
  const line = `${id.padEnd(64)} min ${fmt(min).padStart(9)}  med ${fmt(median).padStart(9)}  p99-min ${fmt(spread).padStart(8)} ${unit}${heapStr}`;
  (globalThis.floorLog ?? console.log)(line);
  return entry;
}

/** Synchronous benchmark backed by mitata.measure. `fn` executes `per` operations per call. */
export async function bench(id, fn, { per = 1, unit = "ns/op", batch = true } = {}) {
  if (skip(id)) return;
  const heap = await getHeapFn();
  const opts = {
    heap,
    gc: false,
    min_cpu_time: config.quick ? 30e6 : config.browser ? 150e6 : 250e6,
    min_samples: config.quick ? 8 : 31,
    warmup_samples: config.quick ? 2 : 5,
    ...(batch ? {} : { batch_threshold: -1, batch_samples: 1, batch_unroll: 1 }),
  };
  const stats = await measure(fn, opts);
  return recordStats(id, stats, per, unit);
}

/** Asynchronous benchmark backed by mitata.measure. `fn(n)` awaits `n * per` operations. */
export async function benchAsync(id, fn, { n = 1, per = 1, unit = "ns/op", ms = false, samples = null, warmup = null, minN = 16 } = {}) {
  if (skip(id)) return;
  let effN = config.quick ? Math.max(1, Math.round(n / 4)) : n;
  // Adaptively cap batch size if a single sample would exceed ~100ms (e.g. slow headless WebKit IPC).
  if (effN > minN && !ms) {
    const probeN = Math.min(effN, Math.max(16, minN));
    const t0 = performance.now();
    await fn(probeN);
    const probeMs = performance.now() - t0;
    const estSampleMs = (probeMs / probeN) * effN;
    if (estSampleMs > 120) {
      effN = Math.max(Math.min(effN, minN), Math.floor((120 / probeMs) * probeN));
    }
  }
  const divisor = ms ? 1e6 : effN * per;
  const minS = config.quick ? 3 : (samples ?? 11);
  const maxS = config.quick ? 5 : Math.max(minS, samples ?? 21);
  const warmS = config.quick ? 1 : (warmup ?? 3);
  const opts = {
    gc: false,
    min_cpu_time: config.quick ? 50e6 : config.browser ? 350e6 : 300e6,
    min_samples: minS,
    max_samples: maxS,
    warmup_samples: warmS,
    batch_samples: 1,
    batch_unroll: 1,
  };
  const stats = await measure(async () => do_not_optimize(await fn(effN)), opts);
  return recordStats(id, stats, divisor, unit);
}

/** Keeps `width` operations in flight until `total` complete. */
export function inFlight(start, total, width = 256) {
  return new Promise((resolve, reject) => {
    let launched = 0, done = 0, sum = 0;
    const launch = () => {
      const i = launched++;
      start(i).then((v) => {
        sum += v;
        if (++done === total) resolve(sum);
        else if (launched < total) launch();
      }, reject);
    };
    for (let k = 0; k < width && k < total; k++) launch();
  });
}

export const immediate = () => new Promise((r) => (globalThis.setImmediate ?? setTimeout)(r));

export function report(meta) {
  return { ...meta, cases: results };
}
