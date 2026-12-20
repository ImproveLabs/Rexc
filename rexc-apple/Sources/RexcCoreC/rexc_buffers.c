#include "rexc_buffers.h"

#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

// The header shares the first cache line with nothing else: data starts 64 bytes in, so it is 64-aligned.
struct rexc_buffer {
  _Atomic uint32_t count;
  _Atomic bool closed;
  _Atomic(char *) layout;
  _Atomic(const void *) known_desc;
  size_t len;
};

_Static_assert(sizeof(struct rexc_buffer) <= 64, "the header fits its 64 bytes");

static _Atomic int64_t live_blocks = 0;

rexc_buffer *rexc_buffer_new(size_t len) {
  if (len > SIZE_MAX - 64) return NULL;
  void *memory = NULL;
  if (len >= 65536) {
    memory = calloc(1, 64 + len);
    if (memory == NULL) return NULL;
  } else {
    if (posix_memalign(&memory, 64, 64 + len) != 0) return NULL;
    memset(memory, 0, 64 + len);
  }
  rexc_buffer *buffer = memory;
  atomic_init(&buffer->count, 1);
  atomic_init(&buffer->closed, false);
  atomic_init(&buffer->layout, NULL);
  atomic_init(&buffer->known_desc, NULL);
  buffer->len = len;
  atomic_fetch_add_explicit(&live_blocks, 1, memory_order_relaxed);
  return buffer;
}

void rexc_buffer_retain(rexc_buffer *buffer) {
  atomic_fetch_add_explicit(&buffer->count, 1, memory_order_relaxed);
}

void rexc_buffer_release(rexc_buffer *buffer) {
  if (atomic_fetch_sub_explicit(&buffer->count, 1, memory_order_release) != 1) return;
  atomic_thread_fence(memory_order_acquire);
  free(atomic_load_explicit(&buffer->layout, memory_order_relaxed));
  free(buffer);
  atomic_fetch_sub_explicit(&live_blocks, 1, memory_order_relaxed);
}

uint8_t *rexc_buffer_data(const rexc_buffer *buffer) { return (uint8_t *)buffer + 64; }

size_t rexc_buffer_len(const rexc_buffer *buffer) { return buffer->len; }

uint32_t rexc_buffer_holders(const rexc_buffer *buffer) {
  return atomic_load_explicit(&((struct rexc_buffer *)buffer)->count, memory_order_relaxed);
}

void rexc_buffer_close(rexc_buffer *buffer) { atomic_store_explicit(&buffer->closed, true, memory_order_release); }

bool rexc_buffer_is_closed(const rexc_buffer *buffer) {
  return atomic_load_explicit(&((struct rexc_buffer *)buffer)->closed, memory_order_acquire);
}

int32_t rexc_buffer_record_layout(rexc_buffer *buffer, const char *layout, size_t len, const char **recorded) {
  if (rexc_buffer_is_closed(buffer)) return 2;
  char *current = atomic_load_explicit(&buffer->layout, memory_order_acquire);
  if (current == NULL) {
    char *copy = malloc(len + 1);
    if (copy == NULL) return 2;
    memcpy(copy, layout, len);
    copy[len] = 0;
    if (atomic_compare_exchange_strong_explicit(&buffer->layout, &current, copy, memory_order_acq_rel,
                                                memory_order_acquire)) {
      return 0;
    }
    free(copy); // another thread recorded first: compare with what it recorded
  }
  if (strlen(current) == len && memcmp(current, layout, len) == 0) return 0;
  *recorded = current;
  return 1;
}

bool rexc_buffer_layout_known(const rexc_buffer *buffer, const void *key) {
  if (rexc_buffer_is_closed(buffer)) return false;
  return atomic_load_explicit(&((struct rexc_buffer *)buffer)->known_desc, memory_order_acquire) == key;
}

void rexc_buffer_layout_remember(rexc_buffer *buffer, const void *key) {
  atomic_store_explicit(&buffer->known_desc, key, memory_order_release);
}

int64_t rexc_buffer_live_blocks(void) { return atomic_load_explicit(&live_blocks, memory_order_relaxed); }
