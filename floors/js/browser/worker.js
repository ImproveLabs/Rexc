// Classic Web Worker for browser wasm async and event floors (no top-level await).
self.onmessage = (e) => {
  const d = e.data;
  if (typeof d === "number") return self.postMessage(d + 1);
  if (d && d.sab) {
    const s = new Int32Array(d.sab);
    self.postMessage({ ready: true });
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
    if (!batch) { for (let i = 0; i < n; i++) self.postMessage(i); return; }
    for (let i = 0; i < n; i += batch) {
      const a = new Int32Array(Math.min(batch, n - i));
      for (let k = 0; k < a.length; k++) a[k] = i + k;
      self.postMessage(a, [a.buffer]);
    }
  }
};
self.postMessage({ booted: true });
