/** `release` is a Rust closure's: its `fn` takes the array of arguments, where JavaScript's takes a single one bare. */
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

function call(id: number, args: unknown): unknown {
  const entry = closures.get(id);
  if (!entry) {
    throw Object.assign(new Error(`web closure ${id} is not registered`), { code: "ERR_REXC_CLOSURE_DROPPED" });
  }
  const packed = Array.isArray(args) ? args : [args];
  return entry.fn(packed.length === 1 && !entry.release ? packed[0] : packed);
}

/** `args` is the array of the closure's arguments. A single one may be passed bare, unless it is an array itself. */
export function rexcWebCallClosure(id: number, args: unknown): unknown {
  const out = call(id, args);
  if (out instanceof Promise) {
    throw Object.assign(new Error(`web closure ${id} is async`), { code: "ERR_REXC_WEB_CLOSURE_ASYNC" });
  }
  return out;
}

export async function rexcWebCallClosureAsync(id: number, args: unknown): Promise<unknown> {
  return call(id, args);
}

/** Test hook: live closure registrations in the web host. */
export function rexcWebClosureTableSize() {
  return closures.size;
}