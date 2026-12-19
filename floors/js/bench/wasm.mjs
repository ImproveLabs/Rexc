// wasm floors, shared by Bun, Node, and browsers (Chromium, Firefox, WebKit), backed by mitata.
// run({ platform, floor, jsstring, tiny, worker, workerUrl })
import { bench, benchAsync, do_not_optimize, inFlight } from "./lib.mjs";

const A16 = "abcdefghijklmnop";
const U16 = "héllo wörld 日本語!";
const A1K = Array.from({ length: 1024 }, (_, i) => String.fromCharCode(97 + (i % 26))).join("");
const strings = { "ascii-16": A16, "nonascii-16": U16, "ascii-1k": A1K };

export async function run({ platform, floor, jsstring, tiny, worker, workerUrl }) {
  const te = new TextEncoder(), td = new TextDecoder();
  let impCalls = 0;
  const t0 = performance.now();
  const { instance } = await WebAssembly.instantiate(floor, { env: { imp: (i) => i + 1, sink: () => { impCalls++; } } });
  const firstInstantiateMs = performance.now() - t0;
  const ex = instance.exports;
  ex.init();
  const base = ex.scratch_ptr();
  const mem = ex.memory.buffer;
  const u8 = new Uint8Array(mem, base, 1 << 20);
  const f64 = new Float64Array(mem, base, 16);
  const NodeBuffer = globalThis.Buffer;
  const buf = NodeBuffer ? NodeBuffer.from(mem, base, 1 << 20) : null;
  let counter = 0;

  // 1. calls
  const K = 1024;
  await bench(`call.sync-noop@${platform}/wasm-export`, () => { for (let i = 0; i < K; i++) ex.noop(); return do_not_optimize(K); }, { per: K });
  await bench(`call.sync-add@${platform}/wasm-export`, () => { let s = 0; for (let i = 0; i < K; i++) s += ex.add(i, 1); return do_not_optimize(s); }, { per: K });
  await bench(`call.sync-add-f64@${platform}/wasm-export`, () => { let s = 0; for (let i = 0; i < K; i++) s += ex.add_f64(i, 0.5); return do_not_optimize(s); }, { per: K });
  await bench(`call.wasm-to-js@${platform}/import-i32`, () => do_not_optimize(ex.call_import_n(1000)), { per: 1000 });
  await bench(`call.wasm-to-js@${platform}/import-void`, () => { ex.call_sink_n(1000); return do_not_optimize(impCalls); }, { per: 1000 });
  const jsAdd = (a, b) => a + b;
  await bench(`call.sync-add@${platform}/plain-js-ref`, () => { let s = 0; for (let i = 0; i < K; i++) s += jsAdd(i, 1); return do_not_optimize(s); }, { per: K });

  // 2. strings
  for (const k of ["ascii-16", "nonascii-16", "ascii-1k"]) {
    const str = strings[k];
    await bench(`string.in-${k}@${platform}/encode-into`, () => do_not_optimize(ex.in_str(te.encodeInto(str, u8).written)));
    if (k !== "nonascii-16") {
      await bench(`string.in-${k}@${platform}/char-code-at`, () => {
        const l = str.length;
        for (let j = 0; j < l; j++) u8[j] = str.charCodeAt(j);
        return do_not_optimize(ex.in_str(l));
      });
    }
    if (buf) await bench(`string.in-${k}@${platform}/buffer-utf8-write`, () => do_not_optimize(ex.in_str(buf.utf8Write(str, 0))));
    if (buf && k !== "nonascii-16") await bench(`string.in-${k}@${platform}/buffer-latin1-write`, () => do_not_optimize(ex.in_str(buf.latin1Write(str, 0))));
  }

  const outs = { "ascii-16": ex.out_a16, "nonascii-16": ex.out_u16, "ascii-1k": ex.out_a1k };
  for (const k of ["ascii-16", "nonascii-16", "ascii-1k"]) {
    const f = outs[k];
    if (td.decode(u8.subarray(0, f())) !== strings[k]) throw Error("wasm decode");
    await bench(`string.out-${k}@${platform}/text-decoder`, () => do_not_optimize(td.decode(u8.subarray(0, f())).length));
    if (k !== "nonascii-16") {
      await bench(`string.out-${k}@${platform}/from-char-code`, () => do_not_optimize(String.fromCharCode.apply(null, u8.subarray(0, f())).length));
    }
    if (buf) await bench(`string.out-${k}@${platform}/buffer-utf8-slice`, () => do_not_optimize(buf.utf8Slice(0, f()).length));
    if (buf && k !== "nonascii-16") await bench(`string.out-${k}@${platform}/buffer-latin1-slice`, () => do_not_optimize(buf.latin1Slice(0, f()).length));
  }

  for (const k of ["ascii-16", "nonascii-16", "ascii-1k"]) {
    const str = strings[k];
    const echo = () => { const len = ex.echo(te.encodeInto(str, u8).written); return td.decode(u8.subarray(0, len)); };
    if (echo() !== str) throw Error("echo");
    await bench(`string.echo-${k}@${platform}/encode-into-text-decoder`, () => do_not_optimize(echo().length));
    if (buf) {
      await bench(`string.echo-${k}@${platform}/buffer-utf8`, () => {
        const len = ex.echo(buf.utf8Write(str, 0));
        return do_not_optimize(buf.utf8Slice(0, len).length);
      });
    }
    if (buf && k !== "nonascii-16") {
      await bench(`string.echo-${k}@${platform}/buffer-latin1`, () => {
        const len = ex.echo(buf.latin1Write(str, 0));
        return do_not_optimize(buf.latin1Slice(0, len).length);
      });
    }
  }

  // JS String Builtins
  let builtins = "unsupported";
  const poisoned = { length: () => { throw Error("polyfill"); }, charCodeAt: () => { throw Error("polyfill"); } };
  let jsx = null;
  try {
    const mod = await WebAssembly.compile(jsstring, { builtins: ["js-string"] });
    const inst = await WebAssembly.instantiate(mod, { "wasm:js-string": poisoned, env: { make10: makeObject10, invoke: (f, x) => f(x) } });
    inst.exports.str_len("ab");
    builtins = "native";
    jsx = inst.exports;
  } catch {
    const inst = await WebAssembly.instantiate(jsstring, { "wasm:js-string": { length: (s) => s.length, charCodeAt: (s, i) => s.charCodeAt(i) }, env: { make10: makeObject10, invoke: (f, x) => f(x) } });
    builtins = "polyfill";
    jsx = inst.exports;
  }
  for (const k of ["ascii-16", "ascii-1k"]) {
    const str = strings[k];
    await bench(`string.in-${k}@${platform}/js-string-builtins`, () => do_not_optimize(jsx.str_in(str)));
  }

  // 3. bytes
  for (const size of [1024, 65536]) {
    const k = size === 1024 ? "1k" : "64k";
    await bench(`bytes.out-${k}@${platform}/memory-in-place`, () => { const len = ex.bytes_out(size); return do_not_optimize(u8[1] + u8[len - 1]); });
    await bench(`bytes.out-${k}@${platform}/uint8array-view`, () => { const len = ex.bytes_out(size); return do_not_optimize(new Uint8Array(mem, base, len)[1]); });
    await bench(`bytes.out-${k}@${platform}/slice-copy`, () => do_not_optimize(u8.slice(0, ex.bytes_out(size))[1]));
    const input = new Uint8Array(size).fill(3);
    await bench(`bytes.in-${k}@${platform}/memory-set`, () => { u8.set(input); return do_not_optimize(ex.bytes_in(size)); });
  }

  // 4. records
  const build10 = (d) => ({ a: d[0], b: d[1], c: d[2], d: d[3], e: d[4], f: d[5], g: d[6], h: d[7] === 1, i: d[8] === 1, j: d[9] === 1 });
  await bench(`record.scalar-10-out@${platform}/f64-memory-build`, () => { ex.rec10_out(); return do_not_optimize(build10(f64).g); });
  await bench(`record.scalar-10-out@${platform}/f64-memory-no-obj`, () => { ex.rec10_out(); return do_not_optimize(f64[6] + f64[9]); });
  await bench(`record.scalar-10-out@${platform}/import-make10-externref`, () => do_not_optimize(jsx.rec10().g));

  const dv = new DataView(mem, base, 64);
  const decode4 = () => {
    ex.rec4_out();
    let p = 0;
    const nl = u8[p++]; const name = td.decode(u8.subarray(p, p + nl)); p += nl;
    const tc = u8[p++]; const tags = new Array(tc);
    for (let t = 0; t < tc; t++) { const l = u8[p++]; tags[t] = td.decode(u8.subarray(p, p + l)); p += l; }
    return { name, tags, active: u8[p] === 1, score: dv.getFloat64(16, true) };
  };
  const decode4Latin1 = () => {
    ex.rec4_out();
    let p = 0;
    const nl = u8[p++]; const name = String.fromCharCode.apply(null, u8.subarray(p, p + nl)); p += nl;
    const tc = u8[p++]; const tags = new Array(tc);
    for (let t = 0; t < tc; t++) { const l = u8[p++]; tags[t] = String.fromCharCode.apply(null, u8.subarray(p, p + l)); p += l; }
    return { name, tags, active: u8[p] === 1, score: dv.getFloat64(16, true) };
  };
  if (JSON.stringify(decode4()) !== JSON.stringify({ name: "river", tags: ["a", "bb"], active: true, score: 2.5 })) throw Error("wasm decode4");
  await bench(`record.rec4-out@${platform}/memory-text-decoder`, () => do_not_optimize(decode4().score));
  await bench(`record.rec4-out@${platform}/memory-from-char-code`, () => do_not_optimize(decode4Latin1().score));

  const r10 = { a: 1, b: 2, c: 3.5, d: 4, e: 5, f: 6.25, g: 7, h: true, i: false, j: true };
  await bench(`record.scalar-10-in@${platform}/export-10-params`, () => {
    const o = r10;
    return do_not_optimize(ex.rec10_args(o.a, o.b, o.c, o.d, o.e, o.f, o.g, o.h ? 1 : 0, o.i ? 1 : 0, o.j ? 1 : 0));
  });
  await bench(`record.scalar-10-in@${platform}/f64-memory`, () => {
    const o = r10, d = f64;
    d[0] = o.a; d[1] = o.b; d[2] = o.c; d[3] = o.d; d[4] = o.e; d[5] = o.f; d[6] = o.g;
    d[7] = o.h ? 1 : 0; d[8] = o.i ? 1 : 0; d[9] = o.j ? 1 : 0;
    return do_not_optimize(ex.rec10_in());
  });

  // 7. closures
  const inc = (x) => x + 1;
  await bench(`closure.native-to-js@${platform}/static-import`, () => do_not_optimize(ex.call_import_n(1000)), { per: 1000 });
  await bench(`closure.native-to-js@${platform}/externref-trampoline`, () => do_not_optimize(jsx.call_ref_n(inc, 1000)), { per: 1000 });
  const wrapped = (x) => ex.add(x, 1);
  await bench(`closure.js-to-native@${platform}/js-arrow`, () => do_not_optimize(wrapped(counter++)));

  // 8. objects
  const registry = new FinalizationRegistry((h) => ex.handle_free(h));
  await bench(`object.rust-create@${platform}/handle-explicit-free`, () => {
    const h = ex.handle_new(counter++);
    const v = ex.handle_get(h);
    ex.handle_free(h);
    return do_not_optimize(v);
  });
  await bench(`object.rust-create@${platform}/handle-finalization-registry`, () => {
    const o = { h: ex.handle_new(counter++) };
    registry.register(o, o.h);
    return do_not_optimize(ex.handle_get(o.h));
  });
  const h = ex.handle_new(3);
  await bench(`object.rust-method@${platform}/handle`, () => do_not_optimize(ex.handle_get(h)));

  // 9. load (repeat instantiate)
  await bench(`load.instantiate@${platform}/floor-sync`, () =>
    do_not_optimize(new WebAssembly.Instance(new WebAssembly.Module(floor), { env: { imp: (x) => x, sink() {} } }).exports.add(1, 2)),
    { batch: false },
  );
  if (tiny) {
    await bench(`load.instantiate@${platform}/tiny-sync`, () =>
      do_not_optimize(new WebAssembly.Instance(new WebAssembly.Module(tiny)).exports.add(1, 2)),
      { batch: false },
    );
  }

  // 5. async, in-thread
  const one = (fn) => async (n) => { let s = 0; for (let i = 0; i < n; i++) s += await fn(i); return s; };
  await benchAsync(`async.ready@${platform}/await-sync-result`, one((i) => ex.add(i, 1)), { n: 20000 });
  await benchAsync(`async.ready@${platform}/promise-resolve-sync`, one((i) => Promise.resolve(ex.add(i, 1))), { n: 20000 });

  // 5/6. another thread: a Worker
  if (worker) {
    const w = worker(workerUrl);
    const waiting = [];
    let onEvent = null, eventMode = false;
    let resolveBoot = null, rejectBoot = null;
    const booted = new Promise((res, rej) => { resolveBoot = res; rejectBoot = rej; });
    if (w.onerror) w.onerror((err) => rejectBoot?.(new Error(`worker error: ${err?.message ?? err}`)));
    w.onmessage((d) => {
      if (d && typeof d === "object" && d.booted) { resolveBoot?.(); resolveBoot = null; return; }
      if (!eventMode && typeof d === "number") waiting.shift()(d);
      else onEvent?.(d);
    });
    await booted;
    const ask = (v) => new Promise((r) => { waiting.push(r); w.post(v); });
    if ((await ask(41)) !== 42) throw Error("worker");
    await benchAsync(`async.one-at-a-time@${platform}/worker-post-message`, one(ask), { n: 2000 });
    await benchAsync(`async.in-flight-256@${platform}/worker-post-message`, (n) => inFlight(ask, n, 256), { n: 20000, minN: 512 });
    if (typeof SharedArrayBuffer !== "undefined" && typeof Atomics.waitAsync === "function") {
      const sab = new SharedArrayBuffer(64);
      const s = new Int32Array(sab);
      w.post({ sab });
      await new Promise((r) => { onEvent = r; });
      let seq = 0;
      const askShared = async (v) => {
        s[1] = v;
        const want = ++seq;
        Atomics.store(s, 0, want);
        Atomics.notify(s, 0);
        while (Atomics.load(s, 2) !== want) {
          const r = Atomics.waitAsync(s, 2, want - 1);
          if (r.async) await r.value;
        }
        return s[3];
      };
      if ((await askShared(41)) !== 42) throw Error("sab");
      await benchAsync(`async.one-at-a-time@${platform}/sab-atomics-wait-async`, one(askShared), { n: 2000 });
      w.post({ stopShared: true });
      Atomics.store(s, 0, -1);
      Atomics.notify(s, 0);
    } else {
      (globalThis.floorLog ?? console.log)(`async SAB skipped: SharedArrayBuffer ${typeof SharedArrayBuffer}, waitAsync ${typeof Atomics.waitAsync}`);
    }
    const N = 100000;
    const events = (batch) => () => new Promise((resolve, reject) => {
      let seen = 0;
      const handler = (v) => { if (v !== seen) reject(Error(`order ${v} ${seen}`)); if (++seen === N) resolve(seen); };
      eventMode = true;
      onEvent = (d) => { if (typeof d === "number") handler(d); else for (let k = 0; k < d.length; k++) handler(d[k]); };
      w.post({ events: N, batch });
    }).finally(() => { eventMode = false; });
    await benchAsync(`event.events-100k@${platform}/worker-post-message-per-event`, events(0), { n: 1, unit: "ms/100k", ms: true, samples: 5, warmup: 1 });
    await benchAsync(`event.events-100k@${platform}/worker-post-message-batch-1024`, events(1024), { n: 1, unit: "ms/100k", ms: true, samples: 7, warmup: 1 });
    w.terminate();
  }
  return { firstInstantiateMs, builtins };
}

function makeObject10(a, b, c, d, e, f, g, h, i, j) {
  return { a, b, c, d, e, f, g, h: h === 1, i: i === 1, j: j === 1 };
}
