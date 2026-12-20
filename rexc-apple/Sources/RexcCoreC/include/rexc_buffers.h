#ifndef REXC_BUFFERS_H
#define REXC_BUFFERS_H

// Rexc buffers on Apple platforms: one block of memory that Swift and Rust share without copying
// (DESIGN.md, "Buffers"). A block is a 64-byte header followed by the zeroed, 64-aligned data, with an
// atomic reference count: Swift's `RexcBuffer` holds one count, `rexc_apple::RexcBuffer` holds one, and
// the block is freed when the last is released, on whichever thread releases it.

#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>

typedef struct rexc_buffer rexc_buffer;

/// A new zeroed block of `len` bytes holding one reference, or NULL when memory runs out.
rexc_buffer *rexc_buffer_new(size_t len);
void rexc_buffer_retain(rexc_buffer *buffer);
/// Releases one reference; the last frees the block.
void rexc_buffer_release(rexc_buffer *buffer);
uint8_t *rexc_buffer_data(const rexc_buffer *buffer);
size_t rexc_buffer_len(const rexc_buffer *buffer);
/// The number of references held now (tests).
uint32_t rexc_buffer_holders(const rexc_buffer *buffer);
/// Retires the buffer for new views and calls; memory stays until the last reference goes.
void rexc_buffer_close(rexc_buffer *buffer);
bool rexc_buffer_is_closed(const rexc_buffer *buffer);
/// Records `layout` (`len` bytes, canonical text) as the buffer's layout if it has none. Returns 0 when it is
/// recorded now or was the same, 1 when another layout is recorded (`*recorded` then points at it, NUL-terminated,
/// valid while the buffer lives), 2 when the buffer is closed.
int32_t rexc_buffer_record_layout(rexc_buffer *buffer, const char *layout, size_t len, const char **recorded);
bool rexc_buffer_layout_known(const rexc_buffer *buffer, const void *key);
void rexc_buffer_layout_remember(rexc_buffer *buffer, const void *key);
/// The number of blocks alive in the process (tests: memory freed after the last reference).
int64_t rexc_buffer_live_blocks(void);

// Per-field access for the generated Swift views: same-width relaxed atomics, and Acquire/Release for
// `sync` fields (the contract of `rexc_buffer`, which Rust's views follow too). Each is one load or store.
#define REXC_BUFFER_ACCESS(width, type)                                                                         \
  static inline type rexc_load_##width(const void *at) {                                                       \
    return __atomic_load_n((const type *)at, __ATOMIC_RELAXED);                                                \
  }                                                                                                            \
  static inline void rexc_store_##width(void *at, type value) { __atomic_store_n((type *)at, value, __ATOMIC_RELAXED); } \
  static inline type rexc_load_acquire_##width(const void *at) {                                               \
    return __atomic_load_n((const type *)at, __ATOMIC_ACQUIRE);                                                \
  }                                                                                                            \
  static inline void rexc_store_release_##width(void *at, type value) {                                        \
    __atomic_store_n((type *)at, value, __ATOMIC_RELEASE);                                                     \
  }

REXC_BUFFER_ACCESS(u8, uint8_t)
REXC_BUFFER_ACCESS(u16, uint16_t)
REXC_BUFFER_ACCESS(u32, uint32_t)
REXC_BUFFER_ACCESS(u64, uint64_t)

#undef REXC_BUFFER_ACCESS

#endif
