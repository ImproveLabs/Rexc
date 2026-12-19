// The other thread for the wasm/web async and event floors (Web Worker or worker_threads).
const port = typeof self !== "undefined" && typeof self.postMessage === "function" && typeof window === "undefined"
  ? { post: (m, t) => self.postMessage(m, t), on: (f) => (self.onmessage = (e) => f(e.data)) }
  : await (async () => { const { parentPort } = await import("node:worker_threads"); return { post: (m, t) => parentPort.postMessage(m, t), on: (f) => parentPort.on("message", f) }; })();
port.on((d) => {
  if (typeof d === "number") return port.post(d + 1);
  if (d && d.sab) {
    const s = new Int32Array(d.sab);
    port.post({ ready: true });
    let last = 0;
    for (;;) {
      Atomics.wait(s, 0, last);
      last = Atomics.load(s, 0);
      if (last === -1) return;
      s[3] = s[1] + 1;
      Atomics.store(s, 2, last);
      Atomics.notify(s, 2);
    }
  }
  if (d && d.events) {
    const n = d.events, batch = d.batch;
    if (!batch) { for (let i = 0; i < n; i++) port.post(i); return; }
    for (let i = 0; i < n; i += batch) {
      const a = new Int32Array(Math.min(batch, n - i));
      for (let k = 0; k < a.length; k++) a[k] = i + k;
      port.post(a, [a.buffer]);
    }
  }
});
port.post({ booted: true });
