// Runs one of rexc-js-tests' scripts on the values host, with the globals Runner.cpp installs. `bun:ffi` stands in for a
// web view: a call hands text to Rust and has the answer when it returns.
//
//   bun runner.ts <library> <script.js> [--async]
import { dlopen, FFIType, JSCallback, ptr } from "bun:ffi";
import { pathToFileURL } from "node:url";
import { openRexcModules, RexcPage, type Ask } from "../../hosts/node/src/values/index.ts";

export function openLibrary(library: string, onListenerError?: (error: unknown) => void) {
  const { symbols } = dlopen(library, {
    page_open: { args: [FFIType.function], returns: FFIType.bool },
    page_answer: { args: [FFIType.ptr, FFIType.u64_fast], returns: FFIType.u64_fast },
    page_take: { args: [], returns: FFIType.u64_fast },
    page_text: { args: [FFIType.ptr], returns: FFIType.void },
    page_close: { args: [], returns: FFIType.void },
    page_holds: { args: [], returns: FFIType.u32 },
  });
  const text = (length: number | bigint): string => {
    if (Number(length) === 0) return "";
    const bytes = new Uint8Array(Number(length));
    symbols.page_text(ptr(bytes));
    return new TextDecoder().decode(bytes);
  };
  const ask: Ask = (request) => {
    const bytes = new TextEncoder().encode(request);
    return text(symbols.page_answer(ptr(bytes), bytes.length));
  };
  const take = () => {
    const events = text(symbols.page_take());
    if (events) receiver?.receive(events);
  };
  const wake = new JSCallback(() => setImmediate(take), { args: [], returns: FFIType.void, threadsafe: true });
  if (!symbols.page_open(wake.ptr!)) throw new Error("the page did not open");
  let receiver: RexcPage | undefined;
  /** Loads the page's script, again when called again. */
  const load = () => {
    const opened = openRexcModules(ask, { onListenerError });
    receiver = opened.page;
    return opened;
  };
  /** The page of generated web bindings, which name Rust objects by number. */
  const loadNumbered = () => (receiver = new RexcPage(ask, { onListenerError }));
  const holds = () => {
    const packed = symbols.page_holds();
    return { listeners: Math.floor(packed / 1e6), promises: Math.floor(packed / 1e3) % 1e3, objects: packed % 1e3 };
  };
  return { load, loadNumbered, ask, holds, close: () => symbols.page_close() };
}

if (import.meta.main) {
  const [library, script, mode] = process.argv.slice(2);
  let reports = 0;
  let failed = false;
  const { load, holds } = openLibrary(library!, (error) => {
    reports++;
    if (!String((error as Error | undefined)?.message).includes("listener sentinel")) {
      failed = true;
      console.error(error);
    }
  });
  const { modules } = load();
  const start = process.hrtime.bigint();
  const finished = new Promise<boolean>((resolve) => {
    Object.assign(globalThis, {
      expo: { modules },
      generation: 0,
      log: (line: unknown) => console.log(String(line)),
      now: () => Number(process.hrtime.bigint() - start),
      collect: () => Bun.gc(true),
      held: () => holds().listeners,
      reports: () => reports,
      finish: (error: boolean) => resolve(error || failed),
    });
  });
  await import(pathToFileURL(script!).href);
  if (mode === "--async") {
    const timeout = setTimeout(() => {
      console.error("JS timeout");
      process.exit(1);
    }, 60_000);
    failed = await finished;
    clearTimeout(timeout);
  }
  process.exit(failed ? 1 : 0);
}
