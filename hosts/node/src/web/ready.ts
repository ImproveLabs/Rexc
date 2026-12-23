import { configureWebHost, RexcWebHost, type PlatformHalf } from "./host.ts";

export type RexcWebReadyOptions = {
  /** Platform halves keyed by module name, then member JavaScript name. */
  platform?: PlatformHalf;
} & (
  | {
      /** URL of the wasm-bindgen glue script (for example `.rexc/web/rexc_link.js`). */
      glueUrl: string;
      /** URL of the wasm file. Defaults to the sibling `_bg.wasm` file. */
      wasmUrl?: string;
      glue?: never;
      wasm?: never;
    }
  | {
      /** The namespace imported from the wasm-bindgen glue script. */
      glue: WasmGlue;
      /** Passed directly to wasm-bindgen. Use a precompiled module on Cloudflare Workers. */
      wasm: WasmInput;
      glueUrl?: never;
      wasmUrl?: never;
    }
);

type WasmInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

type WasmGlue = {
  default: (input: { module_or_path: WasmInput }) => Promise<unknown>;
  rexc_web_invoke: (module: string, member: string, args: unknown) => unknown;
  rexc_web_invoke_async?: (module: string, member: string, args: unknown) => Promise<unknown>;
  rexc_web_resolve?: (module: string, member: string) => number;
  rexc_web_invoke_id?: (id: number, args: unknown) => unknown;
  rexc_web_invoke_async_id?: (id: number, args: unknown) => Promise<unknown>;
  rexc_web_invoke_id0?: (id: number) => unknown;
  rexc_web_invoke_id1?: (id: number, a0: unknown) => unknown;
  rexc_web_invoke_id2?: (id: number, a0: unknown, a1: unknown) => unknown;
  rexc_web_invoke_id3?: (id: number, a0: unknown, a1: unknown, a2: unknown) => unknown;
  rexc_web_invoke_id4?: (id: number, a0: unknown, a1: unknown, a2: unknown, a3: unknown) => unknown;
  rexc_web_call_rust_sync_closure?: (id: number, args: unknown) => unknown;
  rexc_web_release_rust_sync_closure?: (id: number) => void;
  rexc_web_retain_closure?: (callback: (...args: unknown[]) => unknown) => number;
  rexc_web_deliver_rust_event?: (module: string, event: string, payload: unknown) => void;
  rexc_web_dispose_object?: (typeName: string, handle: number) => void;
  rexc_web_start?: () => boolean;
  rexc_web_rust_sync_closure_count?: () => number;
  [key: string]: unknown;
};

let readyPromise: Promise<void> | null = null;
let wasmRustSyncClosureCount: (() => number) | null = null;

/** Test hook: Rust-side closure handlers registered in wasm. */
export function rexcWebRustSyncClosureTableSize() {
  return wasmRustSyncClosureCount?.() ?? 0;
}

export async function rexcWebReady(options: RexcWebReadyOptions): Promise<void> {
  const { glue, wasm, glueUrl, wasmUrl } = options;
  const fromUrl = typeof glueUrl === "string" && glue === undefined && wasm === undefined;
  const fromImport = glue != null && wasm != null && glueUrl === undefined && wasmUrl === undefined;
  if (!fromUrl && !fromImport) {
    throw Object.assign(new TypeError("rexcWebReady expects { glueUrl, wasmUrl? } or { glue, wasm }"), {
      code: "ERR_REXC_WEB_OPTIONS",
    });
  }
  if (!readyPromise) {
    readyPromise = load(options).catch((error) => {
      readyPromise = null;
      throw error;
    });
  }
  return readyPromise;
}

async function loadFromUrls(glueUrl: string, wasmUrl = glueUrl.replace(/\.js(\?.*)?$/, "_bg.wasm$1")) {
  // Both at once: neither needs the other to download. A glue that does not load is the error reported.
  const abort = new AbortController();
  const [glue, response] = await Promise.allSettled([
    (import(/* @metro-ignore */ glueUrl) as Promise<WasmGlue>).catch((error) => {
      abort.abort();
      throw error;
    }),
    fetch(wasmUrl, { signal: abort.signal }),
  ]);
  if (glue.status === "rejected") throw glue.reason;
  if (response.status === "rejected") throw response.reason;
  if (!response.value.ok) throw new Error(`failed to fetch ${wasmUrl}: ${response.value.status}`);
  return { glue: glue.value, wasm: response.value };
}

async function load(options: RexcWebReadyOptions) {
  // wasm-bindgen imports read `RexcWebHost` from the global object during invoke.
  (globalThis as { RexcWebHost?: typeof RexcWebHost }).RexcWebHost = RexcWebHost;
  const { glue, wasm } = options.glue ? options : await loadFromUrls(options.glueUrl, options.wasmUrl);
  await glue.default({ module_or_path: wasm });
  if (typeof glue.rexc_web_start === "function" && !glue.rexc_web_start()) {
    throw new Error("rexc_web_start returned false");
  }
  configureWebHost({
    invoke: (module, member, args) => glue.rexc_web_invoke(module, member, args),
    invokeAsync: glue.rexc_web_invoke_async
      ? (module, member, args) => glue.rexc_web_invoke_async!(module, member, args)
      : undefined,
    resolve: glue.rexc_web_resolve
      ? (module, member) => glue.rexc_web_resolve!(module, member)
      : undefined,
    invokeId: glue.rexc_web_invoke_id
      ? (id, args) => glue.rexc_web_invoke_id!(id, args)
      : undefined,
    invokeAsyncId: glue.rexc_web_invoke_async_id
      ? (id, args) => glue.rexc_web_invoke_async_id!(id, args)
      : undefined,
    invokeId0: glue.rexc_web_invoke_id0 ? (id) => glue.rexc_web_invoke_id0!(id) : undefined,
    invokeId1: glue.rexc_web_invoke_id1 ? (id, a0) => glue.rexc_web_invoke_id1!(id, a0) : undefined,
    invokeId2: glue.rexc_web_invoke_id2
      ? (id, a0, a1) => glue.rexc_web_invoke_id2!(id, a0, a1)
      : undefined,
    invokeId3: glue.rexc_web_invoke_id3
      ? (id, a0, a1, a2) => glue.rexc_web_invoke_id3!(id, a0, a1, a2)
      : undefined,
    invokeId4: glue.rexc_web_invoke_id4
      ? (id, a0, a1, a2, a3) => glue.rexc_web_invoke_id4!(id, a0, a1, a2, a3)
      : undefined,
    glueExports: glue,
    disposeObject: glue.rexc_web_dispose_object
      ? (typeName, handle) => glue.rexc_web_dispose_object!(typeName, handle)
      : undefined,
    deliverRustEvent: glue.rexc_web_deliver_rust_event
      ? (module, event, payload) => glue.rexc_web_deliver_rust_event!(module, event, payload)
      : undefined,
    callRustSyncClosure: glue.rexc_web_call_rust_sync_closure
      ? (id, args) => glue.rexc_web_call_rust_sync_closure!(id, args)
      : undefined,
    releaseRustSyncClosure: glue.rexc_web_release_rust_sync_closure
      ? (id) => glue.rexc_web_release_rust_sync_closure!(id)
      : undefined,
    platform: options.platform,
  });
  wasmRustSyncClosureCount = glue.rexc_web_rust_sync_closure_count
    ? () => glue.rexc_web_rust_sync_closure_count!()
    : null;
}

export { assertReady, rexcWebInvoke } from "./host.ts";
