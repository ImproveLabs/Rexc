type Entry = { fn: (args: unknown) => unknown; refs: number; release: (() => void) | undefined };

const closures = new Map<number, Entry>();
let nextClosureId = 1;

/** `release` runs when the last reference goes: a Rust closure's drops its Rust function. */
export function rexcWebRetainClosure(fn: (args: unknown) => unknown, release?: () => void): number {
  const id = nextClosureId++;
  closures.set(id, { fn, refs: 1, release });
  return id;
}

export function rexcWebAddRefClosure(id: number) {
  const entry = closures.get(id);
  if (!entry) {
    throw Object.assign(new Error(`web closure ${id} is not registered`), { code: "ERR_REXC_CLOSURE_DROPPED" });
  }
  entry.refs += 1;
}

export function rexcWebReleaseClosure(id: number) {
  const entry = closures.get(id);
  if (!entry) return;
  entry.refs -= 1;
  if (entry.refs > 0) return;
  closures.delete(id);
  entry.release?.();
}

export function rexcWebCallClosure(id: number, args: unknown): unknown {
  const entry = closures.get(id);
  if (!entry) {
    throw Object.assign(new Error(`web closure ${id} is not registered`), { code: "ERR_REXC_CLOSURE_DROPPED" });
  }
  const packed = Array.isArray(args) ? args : [args];
  const out = entry.fn(packed.length === 1 ? packed[0] : packed);
  if (out instanceof Promise) {
    throw Object.assign(new Error(`web closure ${id} is async`), { code: "ERR_REXC_WEB_CLOSURE_ASYNC" });
  }
  return out;
}

export async function rexcWebCallClosureAsync(id: number, args: unknown): Promise<unknown> {
  const entry = closures.get(id);
  if (!entry) {
    throw Object.assign(new Error(`web closure ${id} is not registered`), { code: "ERR_REXC_CLOSURE_DROPPED" });
  }
  const packed = Array.isArray(args) ? args : [args];
  const out = entry.fn(packed.length === 1 ? packed[0] : packed);
  return out instanceof Promise ? out : out;
}

/** Test hook: live closure registrations in the web host. */
export function rexcWebClosureTableSize() {
  return closures.size;
}