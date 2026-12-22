import { rexcWebDisposeObject } from "./host.ts";

/** A `#[rexc::object]` wrapper's hold on its Rust object: 0 once it was disposed. */
export type RexcWebHandle = { value: number };

// Frees what nobody disposed. A generated wrapper's methods all read the handle object, so it is unreachable only when
// neither the wrapper nor a method taken off it can be called again.
const collected =
  typeof FinalizationRegistry === "undefined"
    ? null
    : new FinalizationRegistry<{ typeName: string; value: number }>(({ typeName, value }) =>
        rexcWebDisposeObject(typeName, value),
      );

/** Takes over a handle Rust returned. */
export function rexcWebOwnObject(typeName: string, value: number): RexcWebHandle {
  const handle = { value };
  collected?.register(handle, { typeName, value }, handle);
  return handle;
}

/** Releases the Rust object now. Again is harmless: Rust may have given the number to another object since. */
export function rexcWebReleaseObject(typeName: string, handle: RexcWebHandle) {
  const { value } = handle;
  if (value === 0) return;
  handle.value = 0;
  collected?.unregister(handle);
  rexcWebDisposeObject(typeName, value);
}

/** The number to pass to Rust. */
export function rexcWebObjectHandle(typeName: string, handle: RexcWebHandle | undefined): number {
  if (handle === undefined) {
    throw Object.assign(new Error(`not a Rexc ${typeName} handle`), { code: "ERR_REXC_ARGUMENT" });
  }
  if (handle.value === 0) {
    throw Object.assign(new Error(`${typeName} has been disposed`), { code: "ERR_REXC_DISPOSED" });
  }
  return handle.value;
}
