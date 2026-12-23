#ifndef REXC_APPLE_H
#define REXC_APPLE_H

#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>

/// A byte buffer that Swift allocates with malloc and the receiver frees with `rexc_apple_buf_free`
/// (or libc `free`). `ptr` is NULL when `len` is 0.
typedef struct rexc_buf {
  uint8_t *ptr;
  size_t len;
  size_t cap;
} rexc_buf;

/// Status codes of every buffer thunk and async completion.
enum {
  REXC_OK = 0,
  /// The callee threw. The out buffer holds the encoded error: code (string), message (string).
  REXC_ERROR = 1,
  /// The callee's task was cancelled.
  REXC_CANCELLED = 2,
  /// The arguments could not be decoded (signature skew between Rust and Swift).
  REXC_DECODE_ERROR = 3,
  /// A Rust closure that Swift called was dropped by its Rust owner: the call did nothing.
  REXC_DROPPED = 4,
};

/// The version of `rexc_vtable` (REXC.md, Appendix B).
/// 3: buffers and Rust closures among a call's arguments, a closure's arguments and an event's payload are lent, as
/// platform objects are; a closure carries its retain function.
/// 4: a call of an async Rust closure returns its task, which Swift can cancel.
#define REXC_VTABLE_ABI_VERSION 4

/// What a `rexc_member` is.
enum {
  REXC_MEMBER_FUNCTION = 0,
  REXC_MEMBER_GETTER = 1,
  REXC_MEMBER_SETTER = 2,
  /// An event: `entry` is NULL; Rust subscribes by name (`rexc_apple_event_subscribe`).
  REXC_MEMBER_EVENT = 3,
};

/// How a member's thunk is called (`rexc_member.abi`), with `REXC_ABI_MAIN_ACTOR` or-ed in for a member isolated to
/// the main actor.
enum {
  /// Scalars in and out as C values, and a last `rexc_buf *error`:
  /// `R f(const void *instance, A..., rexc_buf *error)`. On failure the thunk writes the error into `*error` (code and
  /// message, as the buffer convention encodes one) and returns zero; on success it leaves `*error` untouched.
  REXC_ABI_DIRECT = 0,
  /// `int32_t f(const void *instance, const uint8_t *args, size_t len, rexc_buf *out)`: arguments and result encoded.
  REXC_ABI_BUFFER = 1,
  /// `void *f(const void *instance, const uint8_t *args, size_t len, void *ctx, rexc_complete_fn complete)`: starts a
  /// task, returns its handle (or NULL when it completed at once) and completes through `complete`.
  REXC_ABI_ASYNC = 2,
  REXC_ABI_MAIN_ACTOR = 0x100,
};

/// One member of a module, as the Spec declares it.
typedef struct rexc_member {
  /// The requirement's name (the JavaScript name), `set:<name>` for a property's setter.
  const char *name;
  /// The FNV-1a 64 of the member's canonical text (REXC.md, section 10.3), as the Spec pins it.
  uint64_t fingerprint;
  /// The thunk; NULL for an event.
  const void *entry;
  uint32_t kind;
  uint32_t abi;
} rexc_member;

/// The table of a module that its `rexc_apple_<Class>_vtable` symbol returns. `members` lists the Spec's members in
/// requirement order (Rust-only members included), then its events. Rust binds each member by name and compares its
/// fingerprint once, when the module binds.
typedef struct rexc_vtable {
  uint32_t abi_version;
  uint32_t count;
  /// Returns the module instance that the Rexc registry owns, creating it on first use.
  const void *(*instance)(void);
  const rexc_member *members;
} rexc_vtable;

typedef void (*rexc_complete_fn)(void *ctx, int32_t status, const uint8_t *ptr, size_t len);
typedef void (*rexc_event_fn)(void *ctx, const uint8_t *ptr, size_t len);
typedef void (*rexc_drop_fn)(void *ctx);

typedef void (*rexc_retain_fn)(void *ctx);

/// A Rust closure that a `@Rexc` member takes, as Swift calls it. `ctx` is the closure, lent for the member's call:
/// Swift retains it with a `rexc_retain_fn` to keep it, and releases it with a `rexc_drop_fn`. The arguments are encoded
/// like a call's. `out` comes with `cap` bytes of the caller's at `ptr` (or NULL and 0): the result (or the error: code,
/// message) is written there when it fits, and `ptr` stays. Else `ptr` is new memory from malloc, which Swift frees.
typedef int32_t (*rexc_closure_call_fn)(void *ctx, const uint8_t *args, size_t len, rexc_buf *out);
/// The same closure called with primitive arguments and result, when every one is a Bool, Int32, Int, Int64, Float or
/// Double (or the result is Void): no encoding and no allocation. `slots` holds 8 values, one per argument in order:
/// an integer or Bool as its value, a Float or Double as its IEEE bits, zero-extended. On REXC_OK `*result` is the
/// result in the same form (0 for Void); otherwise `error` is the code and message, as in `out` above.
typedef int32_t (*rexc_closure_slots_fn)(void *ctx, const int64_t *slots, int64_t *result, rexc_buf *error);
/// An async Rust closure: Rust runs the future and calls `complete(complete_ctx, status, ptr, len)` once. Returns the
/// call's task for a `rexc_closure_task_fn`, or NULL when it completed at once.
typedef void *(*rexc_closure_async_fn)(void *ctx, const uint8_t *args, size_t len, void *complete_ctx, rexc_complete_fn complete);
/// What Swift does with the task of an async closure's call, through the function the closure carries for it. A cancel,
/// at most one and before the release, completes the call with REXC_CANCELLED unless it completed already. Every task is
/// released once, after its call completed, and that drops the future of a cancelled call.
enum {
  REXC_TASK_RELEASE = 0,
  REXC_TASK_CANCEL = 1,
};
typedef void (*rexc_closure_task_fn)(void *task, int32_t action);

/// Thread-local inline-completion marker used by `_rexcStartAsync` / `_rexcStartAsyncOnMain` to skip allocating
/// `RexcTaskHandle` when `Task.immediate` completes synchronously on the caller's thread.
void *rexc_tls_swap_completed(void *next);
void rexc_tls_set_completed(void *ctx);

#endif
