import {
  configureWebEvents,
  rexcWebAddListener,
  rexcWebDeliverEvent,
  rexcWebRustObserver,
} from "./events.ts";
import {
  rexcWebAddRefClosure,
  rexcWebCallClosure,
  rexcWebReleaseClosure,
  rexcWebRetainClosure,
} from "./closures.ts";
import type { ObservedHook } from "./events.ts";

export type PlatformMember =
  | ((...args: unknown[]) => unknown)
  | ((...args: unknown[]) => Promise<unknown>);

export type PlatformHalf = Record<string, Record<string, PlatformMember>>;

function packInvokeArgs(args: unknown[]): unknown {
  if (args.length === 0) return [];
  return args.length === 1 ? [args[0]] : args;
}

let ready = false;
let wasmInvoke: ((module: string, member: string, args: unknown) => unknown) | null = null;
let wasmInvokeAsync:
  | ((module: string, member: string, args: unknown) => Promise<unknown>)
  | null = null;
let wasmResolve: ((module: string, member: string) => number) | null = null;
let wasmInvokeId: ((id: number, args: unknown) => unknown) | null = null;
let wasmInvokeAsyncId: ((id: number, args: unknown) => Promise<unknown>) | null = null;
let wasmInvokeId0: ((id: number) => unknown) | null = null;
let wasmInvokeId1: ((id: number, a0: unknown) => unknown) | null = null;
let wasmInvokeId2: ((id: number, a0: unknown, a1: unknown) => unknown) | null = null;
let wasmInvokeId3: ((id: number, a0: unknown, a1: unknown, a2: unknown) => unknown) | null = null;
let wasmInvokeId4:
  | ((id: number, a0: unknown, a1: unknown, a2: unknown, a3: unknown) => unknown)
  | null = null;
let wasmGlueExports: Record<string, unknown> | null = null;
/** `rexc_web_resolve`'s answer for a member it has no number for. */
const UNRESOLVED = 0xffffffff;
const resolvedIds = new Map<string, number>();
/** How many times `configureWebHost` ran: a number resolved for an earlier wasm module is not this one's. */
let configuration = 0;
let wasmDeliverRustEvent:
  | ((module: string, event: string, payload: unknown) => void)
  | null = null;
let platform: PlatformHalf = {};
let observedHook: ObservedHook | null = null;

export function configureWebHost(options: {
  invoke: (module: string, member: string, args: unknown) => unknown;
  invokeAsync?: (module: string, member: string, args: unknown) => Promise<unknown>;
  resolve?: (module: string, member: string) => number;
  invokeId?: (id: number, args: unknown) => unknown;
  invokeAsyncId?: (id: number, args: unknown) => Promise<unknown>;
  invokeId0?: (id: number) => unknown;
  invokeId1?: (id: number, a0: unknown) => unknown;
  invokeId2?: (id: number, a0: unknown, a1: unknown) => unknown;
  invokeId3?: (id: number, a0: unknown, a1: unknown, a2: unknown) => unknown;
  invokeId4?: (id: number, a0: unknown, a1: unknown, a2: unknown, a3: unknown) => unknown;
  glueExports?: Record<string, unknown>;
  deliverRustEvent?: (module: string, event: string, payload: unknown) => void;
  disposeObject?: (typeName: string, handle: number) => void;
  callRustSyncClosure?: (id: number, args: unknown) => unknown;
  releaseRustSyncClosure?: (id: number) => void;
  platform?: PlatformHalf;
  onObserved?: ObservedHook;
}) {
  wasmInvoke = options.invoke;
  wasmInvokeAsync = options.invokeAsync ?? null;
  wasmResolve = options.resolve ?? null;
  wasmInvokeId = options.invokeId ?? null;
  wasmInvokeAsyncId = options.invokeAsyncId ?? null;
  wasmInvokeId0 = options.invokeId0 ?? null;
  wasmInvokeId1 = options.invokeId1 ?? null;
  wasmInvokeId2 = options.invokeId2 ?? null;
  wasmInvokeId3 = options.invokeId3 ?? null;
  wasmInvokeId4 = options.invokeId4 ?? null;
  wasmGlueExports = options.glueExports ?? null;
  resolvedIds.clear();
  configuration += 1;
  wasmDeliverRustEvent = options.deliverRustEvent ?? null;
  wasmDisposeObject = options.disposeObject ?? null;
  wasmRustSyncClosure = options.callRustSyncClosure ?? null;
  wasmReleaseRustSyncClosure = options.releaseRustSyncClosure ?? null;
  platform = options.platform ?? {};
  observedHook = options.onObserved ?? null;
  configureWebEvents(
    observedHook,
    wasmDeliverRustEvent
      ? (module, event, payload) => wasmDeliverRustEvent!(module, event, payload)
      : null,
  );
  ready = true;
}

export function assertReady() {
  if (!ready || !wasmInvoke) {
    throw Object.assign(new Error("call rexcWebReady() before using Rexc modules on web"), {
      code: "ERR_REXC_WEB_NOT_READY",
    });
  }
}

export async function rexcWebPlatformInvokeAsync(
  module: string,
  member: string,
  ...args: unknown[]
): Promise<unknown> {
  const half = platform[module]?.[member];
  if (!half) {
    throw Object.assign(
      new Error(`${module}.${member} has no web implementation`),
      { code: "ERR_REXC_UNSUPPORTED_PLATFORM" },
    );
  }
  const out = half(...args);
  return out instanceof Promise ? out : out;
}

export function rexcWebPlatformInvoke(module: string, member: string, ...args: unknown[]): unknown {
  const half = platform[module]?.[member];
  if (!half) {
    throw Object.assign(
      new Error(`${module}.${member} has no web implementation`),
      { code: "ERR_REXC_UNSUPPORTED_PLATFORM" },
    );
  }
  const out = half(...args);
  if (out instanceof Promise) {
    throw Object.assign(new Error(`${module}.${member} is async; use the async invoke path`), {
      code: "ERR_REXC_WEB_ASYNC_REQUIRED",
    });
  }
  return out;
}

/** Called from wasm imports (RexcWebHost). */
export const RexcWebHost = {
  rexc_web_platform_invoke(module: string, member: string, args: unknown) {
    const unpacked = Array.isArray(args) ? args : args === undefined ? [] : [args];
    return rexcWebPlatformInvoke(module, member, ...unpacked);
  },
  rexc_web_platform_invoke_async(module: string, member: string, args: unknown) {
    const unpacked = Array.isArray(args) ? args : args === undefined ? [] : [args];
    return rexcWebPlatformInvokeAsync(module, member, ...unpacked);
  },
  rexc_web_deliver_event(module: string, event: string, payload: unknown) {
    rexcWebDeliverEvent(module, event, payload);
  },
  rexc_web_deliver_rust_event(module: string, event: string, payload: unknown) {
    const deliver = wasmDeliverRustEvent;
    if (!deliver) {
      throw Object.assign(new Error("rexcWebReady did not configure rust event delivery"), {
        code: "ERR_REXC_WEB_EVENT",
      });
    }
    deliver(module, event, payload);
  },
  rexc_web_rust_observer(module: string, event: string, delta: number) {
    rexcWebRustObserver(module, event, delta);
  },
  rexc_web_host_retain_closure(
    callback: ((...args: unknown[]) => unknown) & { rexcRelease?: () => void },
  ) {
    if (callback.rexcRelease) return rexcWebRetainClosure(callback, callback.rexcRelease);
    return rexcWebRetainClosure((packed: unknown) => {
      const args = Array.isArray(packed) ? packed : [packed];
      return callback(...args);
    });
  },
  rexc_web_host_release_closure(id: number) {
    rexcWebReleaseClosure(id);
  },
  rexc_web_host_addref_closure(id: number) {
    rexcWebAddRefClosure(id);
  },
  rexc_web_call_closure_sync(id: number, args: unknown) {
    const out = rexcWebCallClosure(id, args);
    if (out instanceof Promise) {
      throw Object.assign(new Error("async closure used from a sync Rust call"), {
        code: "ERR_REXC_WEB_CLOSURE",
      });
    }
    return out;
  },
  rexc_web_call_closure_async(id: number, args: unknown) {
    return Promise.resolve(rexcWebCallClosure(id, args));
  },
  rexc_web_call_rust_sync_closure(id: number, args: unknown) {
    const call = wasmRustSyncClosure;
    if (!call) {
      throw Object.assign(new Error("rexcWebReady did not configure rust sync closures"), {
        code: "ERR_REXC_WEB_CLOSURE",
      });
    }
    return call(id, args);
  },
  rexc_web_release_rust_sync_closure(id: number) {
    wasmReleaseRustSyncClosure?.(id);
  },
};

let wasmRustSyncClosure: ((id: number, args: unknown) => unknown) | null = null;
let wasmReleaseRustSyncClosure: ((id: number) => void) | null = null;

function resolveId(module: string, member: string): number {
  const key = `${module}\0${member}`;
  const cached = resolvedIds.get(key);
  if (cached !== undefined) return cached;
  if (!wasmResolve) return UNRESOLVED;
  const id = wasmResolve(module, member) >>> 0;
  resolvedIds.set(key, id);
  return id;
}

function invokeResolved(id: number, module: string, member: string, args: unknown[]): unknown {
  if (id === UNRESOLVED || !wasmInvokeId) return wasmInvoke!(module, member, packInvokeArgs(args));
  if (args.length === 0 && wasmInvokeId0) return wasmInvokeId0(id);
  if (args.length === 1 && wasmInvokeId1) return wasmInvokeId1(id, args[0]);
  if (args.length === 2 && wasmInvokeId2) return wasmInvokeId2(id, args[0], args[1]);
  if (args.length === 3 && wasmInvokeId3) return wasmInvokeId3(id, args[0], args[1], args[2]);
  if (args.length === 4 && wasmInvokeId4) return wasmInvokeId4(id, args[0], args[1], args[2], args[3]);
  return wasmInvokeId(id, packInvokeArgs(args));
}

function invokeResolvedAsync(id: number, module: string, member: string, args: unknown[]): Promise<unknown> {
  if (id !== UNRESOLVED && wasmInvokeAsyncId) return wasmInvokeAsyncId(id, packInvokeArgs(args));
  if (wasmInvokeAsync) return wasmInvokeAsync(module, member, packInvokeArgs(args));
  throw Object.assign(new Error("rexcWebReady did not configure async wasm invoke"), {
    code: "ERR_REXC_WEB_ASYNC",
  });
}

export function rexcWebInvoke(module: string, member: string, ...args: unknown[]) {
  assertReady();
  return invokeResolved(resolveId(module, member), module, member, args);
}

export async function rexcWebInvokeAsync(module: string, member: string, ...args: unknown[]) {
  assertReady();
  return invokeResolvedAsync(resolveId(module, member), module, member, args);
}

/** A member's number, looked up by its first call and again when another wasm module is configured. */
function boundId(module: string, member: string): () => number {
  let id = UNRESOLVED;
  let resolvedFor = 0;
  return () => {
    assertReady();
    if (resolvedFor !== configuration) {
      id = resolveId(module, member);
      resolvedFor = configuration;
    }
    return id;
  };
}

/**
 * `rexcWebInvoke` for one member, which looks the member up once instead of in every call. The generated modules bind
 * theirs as they load, before `rexcWebReady`.
 */
export function rexcWebBind(module: string, member: string): (...args: unknown[]) => unknown {
  const id = boundId(module, member);
  return (...args) => invokeResolved(id(), module, member, args);
}

/** As `rexcWebBind`, for an async member. */
export function rexcWebBindAsync(module: string, member: string): (...args: unknown[]) => Promise<unknown> {
  const id = boundId(module, member);
  return async (...args) => invokeResolvedAsync(id(), module, member, args);
}

export function rexcWebDirect(exportName: string, ...args: unknown[]) {
  assertReady();
  const fn = wasmGlueExports?.[exportName];
  if (typeof fn !== "function") {
    throw Object.assign(new Error(`wasm export '${exportName}' is not available`), {
      code: "ERR_REXC_NO_MEMBER",
    });
  }
  return (fn as (...a: unknown[]) => unknown)(...args);
}

export function rexcWebDisposeObject(typeName: string, handle: number) {
  assertReady();
  const dispose = wasmDisposeObject;
  if (!dispose) {
    throw Object.assign(new Error("rexcWebReady did not configure object dispose"), {
      code: "ERR_REXC_WEB_OBJECT",
    });
  }
  dispose(typeName, handle);
}

let wasmDisposeObject: ((typeName: string, handle: number) => void) | null = null;

export function rexcWebAddModuleListener(
  module: string,
  event: string,
  listener: (payload: unknown) => void,
) {
  return rexcWebAddListener(module, event, listener);
}