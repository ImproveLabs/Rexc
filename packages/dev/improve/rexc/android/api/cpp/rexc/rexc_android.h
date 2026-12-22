/*
 * The Rexc C ABI on Android: how Rust calls the same Kotlin module instances JavaScript calls.
 *
 * It lives in librexc-core, which links kolibri and nothing with JavaScript in it (no JSI, Hermes or
 * React Native). Rust receives the table from rexc_android_api() - in practice its address, handed
 * through JNI by `RexcHost.apiPointer` - so the Rust library has no link-time dependency on this one.
 *
 * Calling convention (mirrors what Expo's compiler plugin generates for JavaScript):
 *  - Bind a module by name, then a member by name and `signature`: "shape#fingerprint" (see RexcMember
 *    in Kotlin). A differing shape or fingerprint fails the bind with ERR_REXC_DRIFT naming the member,
 *    so stale generated code fails once, at startup, never as a JNI crash or a misread buffer.
 *  - Arguments: scalars and slot objects go in `slots`, in declared order, skipping buffered
 *    arguments; if any argument is buffered, the payload length follows as one int slot. Buffered
 *    arguments are written, in declared order, into this thread's buffer (rexc_api.buffer) in Expo's
 *    typed binary format before the call.
 *  - A buffered result is returned as `len` bytes at `data` (this thread's buffer); copy it before the
 *    next call on this thread. A String result is returned as UTF-8 at `data` (thread scratch).
 *  - Every function may be called from any thread. Nothing here touches a JavaScript thread.
 */
#ifndef REXC_ANDROID_H
#define REXC_ANDROID_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Versioning rule for rexc_api.
 * - REXC_ANDROID_ABI_VERSION is the major version. Bump it for any incompatible change: removing, reordering
 *   or retyping an entry, or changing what an entry does. A Rust crate built for another version refuses the
 *   table with ERR_REXC_ABI.
 * - Compatible changes only append entries at the end. The version stays and `size` (sizeof(rexc_api) in the
 *   core) grows. A crate built against a longer table refuses a core whose `size` is smaller (it would call
 *   past the end); a crate built against a shorter table reads its prefix and works with a newer core.
 * - Every entry's index is pinned at compile time on both sides (static_assert in RexcCore.cpp, offset_of! in
 *   rust/rexc/src/android/sys.rs), so an edit that moves an entry fails to build on the side that made it.
 * - The Kotlin classes (dev.improve.rexc.*) and librexc-core can come from different builds: a consumer's
 *   expo-modules-core compiles librexc-core from the AAR's cpp zip. JNI_OnLoad compares RexcAbi.VERSION with
 *   this version and refuses to load on a mismatch, naming both.
 */
#define REXC_ANDROID_ABI_VERSION 5

typedef union rexc_jvalue {
  uint8_t z;
  int8_t b;
  uint16_t c;
  int16_t s;
  int32_t i;
  int64_t j;
  float f;
  double d;
  void* l;
} rexc_jvalue;

typedef struct rexc_module rexc_module;
typedef struct rexc_function rexc_function;

/** An error: Kotlin's `JavaScriptThrowable.code` (or the exception class name) and its message. */
typedef struct rexc_error {
  char* code;
  char* message;
  uint8_t* fields;
  size_t fields_len;
} rexc_error;

typedef struct rexc_result {
  rexc_jvalue value;
  const uint8_t* data;
  int64_t len;
  int32_t is_null;
} rexc_result;

/** An async call settled: ok=1 with the result bytes, or ok=0 with code and message. Called once. */
typedef void (*rexc_complete_fn)(void* ctx, int32_t ok, const uint8_t* data, size_t len, const char* code, const char* message);
/** One emit: the payload, encoded as a buffered value of the event's type. Valid during the call. */
typedef void (*rexc_event_fn)(void* ctx, const uint8_t* data, size_t len);
/** Releases a context the core no longer calls. */
typedef void (*rexc_drop_fn)(void* ctx);

/**
 * Calls a Rust closure handed to a function-typed parameter. Its arguments are the first `len` bytes
 * of this thread's binary buffer (the lambda's parameters, encoded in order). Writes the result to
 * this thread's buffer and returns its length, or returns -1 with *error set (see error_new).
 * Runs inline on the thread that invoked the Kotlin lambda.
 */
typedef int64_t (*rexc_closure_fn)(void* ctx, const uint8_t* args, size_t len, rexc_error** error);

/**
 * Calls a Rust closure whose parameters and result are all JVM primitives, with no buffer and nothing boxed: the
 * path of a Kotlin `fun interface` parameter whose method takes and returns only `Int`, `Long`, `Float`, `Double` and
 * `Boolean` (or returns `Unit`). Argument i is slots[i]: an `Int`, `Long` or `Boolean` as its value, a `Float` or a
 * `Double` as its IEEE bits, zero-extended; the result goes to *out the same way (0 for `Unit`). Returns 0, or -1 with
 * *error set (see error_new). Runs inline on the thread that invoked the Kotlin lambda.
 */
typedef int32_t (*rexc_closure_slots_fn)(void* ctx, const int64_t* slots, int64_t* out, rexc_error** error);

/**
 * Starts an async Rust closure, for a `suspend (A) -> R` or `(A) -> Promise<R>` parameter. Arguments as for
 * rexc_closure_fn; `call` names this call. Returns the result's length on this thread's buffer when the future
 * was ready at its first poll, -1 with *error set, or REXC_PENDING: then the closure settles `call` exactly
 * once later with closure_settle, from any thread, also when cancel(ctx, call) ended it.
 */
typedef int64_t (*rexc_async_closure_fn)(void* ctx, const uint8_t* args, size_t len, int64_t call, rexc_error** error);
/**
 * The Kotlin coroutine waiting on `call` was cancelled: drop its future and settle `call` with ERR_REXC_CANCELLED,
 * unless it is settled or being settled already, or not started. Kotlin keeps the call until that settle, so a result
 * already on its way is still taken over (a SharedRef's handle in it is given, and Kotlin deletes it).
 */
typedef void (*rexc_cancel_fn)(void* ctx, int64_t call);
#define REXC_PENDING (-2)
/** The length in bytes over which a result's memory is released (rexc_api.result_release). */
#define REXC_RESULT_KEPT (64 * 1024)

/** Rexc buffers, declared in rexc_buffers.h. */
struct rexc_buffer_api;

/**
 * A primitive-array argument: pass a pointer to one in the slot as `l`; the core copies it into a JVM array
 * for the call. Shape codes: `B` byte[] (len in bytes), and with len counting elements `N` int[] (int32),
 * `G` long[] (int64), `R` float[], `U` double[], `O` boolean[] (one byte, 0 or 1): the primitive arrays Expo supports.
 */
typedef struct rexc_bytes {
  const uint8_t* data;
  int64_t len;
} rexc_bytes;

/** A Rust closure as the core holds it. Pass it in a function slot (`f`) as `l`. */
typedef struct rexc_closure rexc_closure;

typedef struct rexc_api {
  uint32_t abi_version;
  uint32_t size;

  rexc_module* (*module_bind)(void* host, const char* name, rexc_error** error);
  void (*module_release)(rexc_module* module);

  const rexc_function* (*function_bind)(rexc_module* module, const char* name, const char* signature, rexc_error** error);
  const rexc_function* (*getter_bind)(rexc_module* module, const char* name, const char* signature, rexc_error** error);
  const rexc_function* (*setter_bind)(rexc_module* module, const char* name, const char* signature, rexc_error** error);

  /** This thread's binary buffer and its capacity. */
  uint8_t* (*buffer)(size_t* capacity);

  /** A synchronous call. Returns 0, or -1 with *error set. */
  int32_t (*call)(const rexc_function* function, const rexc_jvalue* slots, rexc_result* out, rexc_error** error);

  /**
   * Starts an async call. Returns its id, or 0 with *error set (then neither callback runs). Exactly
   * one of complete(ctx, ...) or drop(ctx) runs afterwards: complete when it settles, drop when it was
   * cancelled first. complete may run before this returns, and on any thread.
   */
  int64_t (*call_async)(const rexc_function* function, const rexc_jvalue* slots, rexc_complete_fn complete, rexc_drop_fn drop, void* ctx, rexc_error** error);
  /** Cancels an async call: its coroutine is cancelled and drop(ctx) runs instead of complete. */
  void (*cancel)(int64_t id);

  /** Subscribes to an @Event. Returns a subscription id, or 0 with *error set. */
  int64_t (*subscribe)(rexc_module* module, const char* event, const char* signature, rexc_event_fn on_event, rexc_drop_fn drop, void* ctx, rexc_error** error);
  /** Ends a subscription. No call to on_event starts after this returns; drop(ctx) runs once no call is in flight. */
  void (*unsubscribe)(rexc_module* module, int64_t id);

  void (*string_free)(char* string);
  void (*error_free)(rexc_error* error);

  /** Whether a shared library whose file name contains `name` is mapped into this process. */
  int32_t (*is_library_loaded)(const char* name);

  /**
   * Wraps a Rust closure. Kotlin may call it from any thread, inline, until it is released and every
   * lambda holding it is gone; then drop(ctx) runs once, on whichever thread let go last.
   */
  rexc_closure* (*closure_new)(void* ctx, rexc_closure_fn call, rexc_drop_fn drop);
  /**
   * Rust lets go of the closure. With revoke=1, a Kotlin lambda that still holds it throws
   * ERR_REXC_CLOSURE_DROPPED from then on (a call already running finishes). With revoke=0 it stays
   * callable until Kotlin drops the last lambda.
   */
  void (*closure_release)(rexc_closure* closure, int32_t revoke);
  /** An error for a rexc_closure_fn to return; the core frees it. */
  rexc_error* (*error_new)(const char* code, const char* message);

  /**
   * Buffered arguments over the buffer's capacity (256 KiB): hands `data` (the arguments encoded in
   * order, as they would have been on the buffer) to Expo's overflow route for the next call of
   * `function` on this thread. Pass -1 as the payload length in that call. Returns 0, or -1 with *error set.
   */
  int32_t (*overflow_arguments)(const rexc_function* function, const uint8_t* data, int64_t len, rexc_error** error);

  /* --- Appended entries: the ABI version stays, `size` grows (see the versioning rule above). --- */

  /**
   * This thread's JNIEnv, attaching the thread if needed. Ask again for every call: another library in the
   * process (JNA, jni-rs) may detach the thread between two calls, which leaves a kept env dead.
   */
  void* (*current_env)(void);
  /** [call] with the caller's JNIEnv for this thread (from current_env). */
  int32_t (*call_on)(void* env, const rexc_function* function, const rexc_jvalue* slots, rexc_result* out, rexc_error** error);

  /**
   * Wraps an async Rust closure (see rexc_async_closure_fn). Its lifetime is a closure_new closure's, released
   * with closure_release; a call still pending when it is released or revoked runs on and settles.
   */
  rexc_closure* (*async_closure_new)(void* ctx, rexc_async_closure_fn start, rexc_cancel_fn cancel, rexc_drop_fn drop);
  /** Settles a pending async closure call: ok=1 with the result encoded in data (any size), or ok=0 with code and message. */
  void (*closure_settle)(int64_t call, int32_t ok, const uint8_t* data, size_t len, const char* code, const char* message);

  /** Rexc buffers (rexc_buffers.h): memory Kotlin and Rust share without copying. Shape code `X` passes one. */
  const struct rexc_buffer_api* (*buffers)(void);

  /**
   * The process's current host: the RexcHost started last and not yet closed, or NULL. Rust code that never got the
   * host's pointers from Kotlin finds the table with rexc_android_api() (an exported symbol of librexc-core) and the
   * host here, so no `external fun` of the app has to hand them over.
   */
  void* (*current_host)(void);

  /**
   * Android activities as Rexc tracks them (dev.improve.rexc.RexcActivities): `fn(ctx, id, 1)` when one is created and
   * `fn(ctx, id, 0)` when it is destroyed, on the thread the lifecycle callback runs on (the main thread). The
   * activities alive at subscription are reported created first, before this returns. Returns a token for
   * activity_unsubscribe, which calls `drop(ctx)` once no call is running.
   */
  int64_t (*activity_subscribe)(void* ctx, void (*fn)(void* ctx, int32_t id, int32_t created), rexc_drop_fn drop);
  void (*activity_unsubscribe)(int64_t token);

  /**
   * Platform objects (`SharedRef<T>`, shape code `P`; DESIGN.md, "Platform objects"). ref_new returns a new JNI global
   * reference to `object`, a local or global reference valid on the calling thread (null for null); with
   * `delete_local` it then deletes `object`, a local reference. ref_delete deletes a global reference from ref_new or
   * from a call's result, on any thread. A `P` argument slot carries a global (or local) reference to the object
   * itself, which the core wraps in a `RexcSharedRef` for the call; a `P` result carries a new global reference to the
   * object the returned `SharedRef` carries, which the caller owns (`value.l`; `is_null` for null).
   */
  void* (*ref_new)(void* object, int32_t delete_local);
  void (*ref_delete)(void* global);

  /**
   * closure_new with the closure's primitive path as well (rexc_closure_slots_fn): what Kotlin calls for a lambda of a
   * primitive `fun interface`. Every sync closure Rust makes comes from here; `slots` fails for one whose types are
   * not all primitives, which Kotlin never calls so.
   */
  rexc_closure* (*closure_new_slots)(void* ctx, rexc_closure_fn call, rexc_closure_slots_fn slots, rexc_drop_fn drop);

  /**
   * Frees the memory this thread's last call result points into (`rexc_result.data`), when it is not the thread's
   * binary buffer and is worth freeing: a result over 256 KiB, a `String` or a `ByteArray` over 64 KiB. Call it once
   * such a result (`len` over REXC_RESULT_KEPT) is read; until then the thread keeps it, up to its next one.
   */
  void (*result_release)(void);
} rexc_api;

const rexc_api* rexc_android_api(void);

#ifdef __cplusplus
}
#endif

#endif
