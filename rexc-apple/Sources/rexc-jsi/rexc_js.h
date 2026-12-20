#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Append entries and check size before use. Bump the version for incompatible
// changes.
#define REXC_JS_VERSION 3

typedef struct RexcJsCall RexcJsCall;
typedef const void* RexcJsHandle;
typedef struct {
  const uint8_t* data;
  size_t len;
} RexcJsSpan;

// Ownership transfers even on failure. The host releases exactly once, possibly
// on another thread.
typedef struct {
  uint8_t* data;
  size_t len;
  size_t capacity;
  void (*release)(uint8_t*, size_t, size_t);
} RexcJsOwnedBytes;

typedef struct RexcJsModule RexcJsModule;
typedef struct RexcJsApi RexcJsApi;
typedef struct {
  void* data;
  void (*release)(void*);
} RexcJsOwned;

// Either run (on JS) or release (anywhere) consumes payload, exactly once.
typedef struct {
  RexcJsOwned payload;
  RexcJsHandle (*run)(void*, const RexcJsApi*, RexcJsCall*);
} RexcJsJob;

// Handles live until the call returns. NULL or false signals failure. Output
// spans are borrowed until the next table operation. kind: undefined, null,
// boolean, number, string, bigint, object, symbol (0..7). intern returns a
// process-wide nonzero index, resolved separately per runtime. No exceptions or
// panics may cross this boundary.
struct RexcJsApi {
  uint32_t size;
  uint32_t version;
  RexcJsHandle (*argument)(RexcJsCall*, size_t);
  uint8_t (*kind)(RexcJsCall*, RexcJsHandle);
  bool (*number)(RexcJsCall*, RexcJsHandle, double*);
  bool (*boolean)(RexcJsCall*, RexcJsHandle, bool*);
  bool (*bigint)(RexcJsCall*, RexcJsHandle, uint64_t*);
  // When wide is true the returned span holds aligned UTF-16 units and len
  // counts units.
  bool (*string)(RexcJsCall*, RexcJsHandle, RexcJsSpan*, bool* wide);
  bool (*date)(RexcJsCall*, RexcJsHandle, double*);
  bool (*bytes)(RexcJsCall*, RexcJsHandle, RexcJsSpan*);
  bool (*object)(RexcJsCall*, RexcJsHandle);
  bool (*length)(RexcJsCall*, RexcJsHandle, size_t*);
  // Fill the entire destination or return the first invalid value without
  // repeating getters.
  bool (*numbers)(RexcJsCall*, RexcJsHandle, double*, size_t, RexcJsHandle* invalid);
  RexcJsHandle (*item)(RexcJsCall*, RexcJsHandle, size_t);
  size_t (*intern)(RexcJsCall*, RexcJsSpan);
  RexcJsHandle (*get)(RexcJsCall*, RexcJsHandle, size_t);
  RexcJsHandle (*keys)(RexcJsCall*, RexcJsHandle);
  RexcJsHandle (*lookup)(RexcJsCall*, RexcJsHandle, RexcJsSpan);
  RexcJsHandle (*undefined)(RexcJsCall*);
  RexcJsHandle (*null_value)(RexcJsCall*);
  RexcJsHandle (*make_number)(RexcJsCall*, double);
  RexcJsHandle (*make_boolean)(RexcJsCall*, bool);
  RexcJsHandle (*make_bigint)(RexcJsCall*, uint64_t);
  RexcJsHandle (*make_string)(RexcJsCall*, RexcJsSpan, bool);
  RexcJsHandle (*make_date)(RexcJsCall*, double);
  RexcJsHandle (*make_bytes)(RexcJsCall*, RexcJsOwnedBytes);
  RexcJsHandle (*make_object)(RexcJsCall*);
  RexcJsHandle (*make_list)(RexcJsCall*, size_t);
  bool (*set_item)(RexcJsCall*, RexcJsHandle, size_t, RexcJsHandle);
  bool (*set)(RexcJsCall*, RexcJsHandle, size_t, RexcJsHandle);
  bool (*insert)(RexcJsCall*, RexcJsHandle, RexcJsSpan, RexcJsHandle);
  void (*raise)(RexcJsCall*, RexcJsSpan, RexcJsSpan, RexcJsHandle);
  RexcJsHandle (*receiver)(RexcJsCall*);
  RexcJsHandle (*wrap)(RexcJsCall*, const RexcJsModule*, RexcJsOwned);
  void* (*unwrap)(RexcJsCall*, RexcJsHandle, const RexcJsModule*, bool* disposed);
  // listen and start give Rust a ticket to a held function set or deferred.
  void* (*listen)(RexcJsCall*, RexcJsHandle, const RexcJsSpan*, size_t);
  bool (*notify)(RexcJsCall*, const RexcJsHandle*, size_t);
  void* (*start)(RexcJsCall*, RexcJsOwned cancel);
  // Only these last two can run on other threads. Release follows the final
  // post.
  void (*post)(void*, uint32_t, RexcJsJob);
  void (*release)(void*);
  RexcJsHandle (*make_numbers)(RexcJsCall*, const double*, size_t);
  RexcJsHandle (*make_record)(RexcJsCall*, size_t* slot, const RexcJsSpan* keys, size_t keys_len,
                              const RexcJsHandle* values, size_t len);
};

typedef struct {
  RexcJsSpan name;
  uint32_t arity;
  uint32_t flags;  // 1 async, 2 getter
  RexcJsHandle (*invoke)(const RexcJsApi*, RexcJsCall*);
} RexcJsMember;

struct RexcJsModule {
  uint32_t size;
  uint32_t version;
  RexcJsSpan name;
  uint64_t (*fingerprint)(void);
  const RexcJsMember* members;
  size_t count;
};

// Static descriptors. Returns count on success, the duplicate index or SIZE_MAX
// on failure.
__attribute__((visibility("default"))) size_t rexc_js_register(const RexcJsModule* const* modules,
                                                              size_t count);

#ifdef __cplusplus
}
#endif
