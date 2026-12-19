// Node-API floors: for each operation Rexc exposes to JavaScript, several Node-API
// mechanisms, so the benchmarks can keep the cheapest one. Built twice: as a
// Node-API 8 module (floor.node) and with NAPI_EXPERIMENTAL (floor_exp.node), which
// changes when finalizers run. Symbols newer than Node-API 8 are looked up at load,
// so the same file loads in Bun and Node.
#include <node_api.h>
#include <uv.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(call)                              \
  do {                                           \
    if ((call) != napi_ok) {                     \
      napi_throw_error(env, NULL, #call);        \
      return NULL;                               \
    }                                            \
  } while (0)
#define FIN(f) ((node_api_basic_finalize)(f))
#define FN(name) static napi_value name(napi_env env, napi_callback_info info)
#define ARGS(n)          \
  size_t argc = n;       \
  napi_value argv[n];    \
  CHECK(napi_get_cb_info(env, info, &argc, argv, NULL, NULL))

// ---- optional symbols ------------------------------------------------------
typedef napi_status (*ext_latin1_t)(napi_env, char*, size_t, napi_finalize, void*, napi_value*, bool*);
typedef napi_status (*ext_utf16_t)(napi_env, char16_t*, size_t, napi_finalize, void*, napi_value*, bool*);
typedef napi_status (*key_utf8_t)(napi_env, const char*, size_t, napi_value*);
typedef napi_status (*key_utf16_t)(napi_env, const char16_t*, size_t, napi_value*);
typedef napi_status (*owp_t)(napi_env, napi_value, const napi_value*, const napi_value*, size_t, napi_value*);
static ext_latin1_t p_ext_latin1;
static ext_utf16_t p_ext_utf16;
static key_utf8_t p_key_utf8, p_key_latin1;
static key_utf16_t p_key_utf16;
static owp_t p_owp;
static int (*p_uv_async_init)(uv_loop_t*, uv_async_t*, uv_async_cb);
static int (*p_uv_async_send)(uv_async_t*);
static void (*p_uv_ref)(uv_handle_t*);
static void (*p_uv_unref)(uv_handle_t*);

// ---- payloads --------------------------------------------------------------
static char ASCII16[17] = "abcdefghijklmnop";
static char NONASCII_UTF8[] = "h\xc3\xa9llo w\xc3\xb6rld \xe6\x97\xa5\xe6\x9c\xac\xe8\xaa\x9e!";  // 16 chars, 24 B
static char16_t NONASCII_UTF16[] = u"h\u00e9llo w\u00f6rld \u65e5\u672c\u8a9e!";
static char ASCII1K[1024];
static char16_t ASCII16_U16[16], ASCII1K_U16[1024];
static uint8_t SRC[65536], DST[65536];
#define NONASCII_UTF8_LEN (sizeof(NONASCII_UTF8) - 1)
#define SCRATCH_SIZE (1 << 20)
static uint8_t* scratch;  // backing store of exports.scratch, an ArrayBuffer kept alive by a reference
static napi_ref scratch_ref;

static napi_ref ref_a16, ref_u16, ref_a1k;  // cached strings
enum { K_NAME, K_TAGS, K_ACTIVE, K_SCORE, K_A, K_B, K_C, K_D, K_E, K_F, K_G, K_H, K_I, K_J, K_STATE, K_COUNT = K_STATE + 8 };
static const char* KEY_NAMES[K_COUNT] = {"name", "tags", "active", "score", "a", "b", "c", "d", "e", "f", "g", "h", "i", "j",
    "bundleId", "frontmostBundleId", "role", "placeholder", "description", "focused", "value", "windowOpen"};
static napi_ref key_refs[K_COUNT];
static napi_ref factory4_ref, factory10_ref, factory_state_ref, proto_ref, fn_ref, work_name_ref;

static napi_value int32(napi_env env, int32_t v) {
  napi_value r;
  napi_create_int32(env, v, &r);
  return r;
}

// ---- 1. sync calls ---------------------------------------------------------
FN(noop) { return NULL; }
FN(add) {
  ARGS(2);
  int32_t a, b;
  CHECK(napi_get_value_int32(env, argv[0], &a));
  CHECK(napi_get_value_int32(env, argv[1], &b));
  napi_value r;
  CHECK(napi_create_int32(env, a + b, &r));
  return r;
}
FN(add_f64) {
  ARGS(2);
  double a, b;
  CHECK(napi_get_value_double(env, argv[0], &a));
  CHECK(napi_get_value_double(env, argv[1], &b));
  napi_value r;
  CHECK(napi_create_double(env, a + b, &r));
  return r;
}

// ---- 2. strings ------------------------------------------------------------
#define STR_OUT(name, expr) \
  FN(name) {                \
    napi_value r;           \
    CHECK(expr);            \
    return r;               \
  }
STR_OUT(out_utf8_a16, napi_create_string_utf8(env, ASCII16, 16, &r))
STR_OUT(out_utf8_u16, napi_create_string_utf8(env, NONASCII_UTF8, NONASCII_UTF8_LEN, &r))
STR_OUT(out_utf8_a1k, napi_create_string_utf8(env, ASCII1K, 1024, &r))
STR_OUT(out_latin1_a16, napi_create_string_latin1(env, ASCII16, 16, &r))
STR_OUT(out_latin1_a1k, napi_create_string_latin1(env, ASCII1K, 1024, &r))
STR_OUT(out_utf16_a16, napi_create_string_utf16(env, ASCII16_U16, 16, &r))
STR_OUT(out_utf16_u16, napi_create_string_utf16(env, NONASCII_UTF16, 16, &r))
STR_OUT(out_utf16_a1k, napi_create_string_utf16(env, ASCII1K_U16, 1024, &r))
static bool copied;
STR_OUT(out_ext_latin1_a16, p_ext_latin1(env, ASCII16, 16, NULL, NULL, &r, &copied))
STR_OUT(out_ext_latin1_a1k, p_ext_latin1(env, ASCII1K, 1024, NULL, NULL, &r, &copied))
STR_OUT(out_ext_utf16_u16, p_ext_utf16(env, NONASCII_UTF16, 16, NULL, NULL, &r, &copied))
STR_OUT(out_ext_utf16_a1k, p_ext_utf16(env, ASCII1K_U16, 1024, NULL, NULL, &r, &copied))
STR_OUT(out_key_utf8_a16, p_key_utf8(env, ASCII16, 16, &r))
STR_OUT(out_key_latin1_a16, p_key_latin1(env, ASCII16, 16, &r))
STR_OUT(out_key_utf16_u16, p_key_utf16(env, NONASCII_UTF16, 16, &r))
STR_OUT(out_cached_a16, napi_get_reference_value(env, ref_a16, &r))
STR_OUT(out_cached_u16, napi_get_reference_value(env, ref_u16, &r))
STR_OUT(out_cached_a1k, napi_get_reference_value(env, ref_a1k, &r))
FN(was_copied) {
  napi_value r;
  napi_get_boolean(env, copied, &r);
  return r;
}
// Native writes bytes into the shared scratch and returns the length; JS decodes.
FN(out_scratch_a16) { memcpy(scratch, ASCII16, 16); return int32(env, 16); }
FN(out_scratch_u16) { memcpy(scratch, NONASCII_UTF8, NONASCII_UTF8_LEN); return int32(env, NONASCII_UTF8_LEN); }
FN(out_scratch_a1k) { memcpy(scratch, ASCII1K, 1024); return int32(env, 1024); }

FN(in_utf8) {
  ARGS(1);
  char buf[4096];
  size_t len;
  CHECK(napi_get_value_string_utf8(env, argv[0], buf, sizeof buf, &len));
  return int32(env, (int32_t)len + buf[0]);
}
// Length first, then an exact allocation: what a binding that does not know the size does.
FN(in_utf8_twice) {
  ARGS(1);
  size_t len;
  CHECK(napi_get_value_string_utf8(env, argv[0], NULL, 0, &len));
  char* buf = malloc(len + 1);
  CHECK(napi_get_value_string_utf8(env, argv[0], buf, len + 1, &len));
  int32_t r = (int32_t)len + buf[0];
  free(buf);
  return int32(env, r);
}
FN(in_latin1) {
  ARGS(1);
  char buf[4096];
  size_t len;
  CHECK(napi_get_value_string_latin1(env, argv[0], buf, sizeof buf, &len));
  return int32(env, (int32_t)len + buf[0]);
}
FN(in_utf16) {
  ARGS(1);
  char16_t buf[2048];
  size_t len;
  CHECK(napi_get_value_string_utf16(env, argv[0], buf, 2048, &len));
  return int32(env, (int32_t)len + buf[0]);
}
// JS encoded into the scratch (encodeInto / latin1Write); native reads it in place.
FN(in_scratch) {
  ARGS(1);
  int32_t len;
  CHECK(napi_get_value_int32(env, argv[0], &len));
  return int32(env, len + scratch[0] + scratch[len - 1]);
}
FN(echo_utf8) {
  ARGS(1);
  char buf[4096];
  size_t len;
  CHECK(napi_get_value_string_utf8(env, argv[0], buf, sizeof buf, &len));
  napi_value r;
  CHECK(napi_create_string_utf8(env, buf, len, &r));
  return r;
}
FN(echo_latin1) {
  ARGS(1);
  char buf[4096];
  size_t len;
  CHECK(napi_get_value_string_latin1(env, argv[0], buf, sizeof buf, &len));
  napi_value r;
  CHECK(napi_create_string_latin1(env, buf, len, &r));
  return r;
}
FN(echo_utf16) {
  ARGS(1);
  char16_t buf[2048];
  size_t len;
  CHECK(napi_get_value_string_utf16(env, argv[0], buf, 2048, &len));
  napi_value r;
  CHECK(napi_create_string_utf16(env, buf, len, &r));
  return r;
}

// ---- 3. bytes --------------------------------------------------------------
#define SIZE_ARG                                 \
  ARGS(1);                                       \
  int32_t n;                                     \
  CHECK(napi_get_value_int32(env, argv[0], &n))
FN(bytes_buffer_copy) {
  SIZE_ARG;
  napi_value r;
  void* data;
  CHECK(napi_create_buffer_copy(env, n, SRC, &data, &r));
  return r;
}
FN(bytes_ab_copy) {
  SIZE_ARG;
  napi_value ab, r;
  void* data;
  CHECK(napi_create_arraybuffer(env, n, &data, &ab));
  memcpy(data, SRC, n);
  CHECK(napi_create_typedarray(env, napi_uint8_array, n, ab, 0, &r));
  return r;
}
FN(bytes_ext_ab) {
  SIZE_ARG;
  napi_value ab, r;
  CHECK(napi_create_external_arraybuffer(env, SRC, n, NULL, NULL, &ab));
  CHECK(napi_create_typedarray(env, napi_uint8_array, n, ab, 0, &r));
  return r;
}
FN(bytes_ext_buffer) {
  SIZE_ARG;
  napi_value r;
  CHECK(napi_create_external_buffer(env, n, SRC, NULL, NULL, &r));
  return r;
}
FN(bytes_scratch) {
  SIZE_ARG;
  memcpy(scratch, SRC, n);
  return int32(env, n);
}
FN(bytes_in_view) {
  ARGS(1);
  void* data;
  size_t len;
  CHECK(napi_get_typedarray_info(env, argv[0], NULL, &len, &data, NULL, NULL));
  return int32(env, (int32_t)len + ((uint8_t*)data)[0]);
}
FN(bytes_in_copy) {
  ARGS(1);
  void* data;
  size_t len;
  CHECK(napi_get_typedarray_info(env, argv[0], NULL, &len, &data, NULL, NULL));
  memcpy(DST, data, len);
  return int32(env, (int32_t)len + DST[0]);
}
FN(bytes_in_buffer) {
  ARGS(1);
  void* data;
  size_t len;
  CHECK(napi_get_buffer_info(env, argv[0], &data, &len));
  return int32(env, (int32_t)len + ((uint8_t*)data)[0]);
}
FN(bytes_in_scratch) {
  SIZE_ARG;
  return int32(env, n + scratch[0] + scratch[n - 1]);
}

// ---- 4. records ------------------------------------------------------------
static napi_value key(napi_env env, int k) {
  napi_value r;
  napi_get_reference_value(env, key_refs[k], &r);
  return r;
}
static napi_status tags(napi_env env, napi_value* r) {
  napi_value a, b;
  napi_create_array_with_length(env, 2, r);
  napi_create_string_utf8(env, "a", 1, &a);
  napi_create_string_utf8(env, "bb", 2, &b);
  napi_set_element(env, *r, 0, a);
  return napi_set_element(env, *r, 1, b);
}
static void values4(napi_env env, napi_value v[4]) {
  napi_create_string_utf8(env, "river", 5, &v[0]);
  tags(env, &v[1]);
  napi_get_boolean(env, true, &v[2]);
  napi_create_double(env, 2.5, &v[3]);
}
static const double V10[7] = {1, 2, 3.5, 4, 5, 6.25, 7};
static void values10(napi_env env, napi_value v[10]) {
  for (int i = 0; i < 7; i++) napi_create_double(env, V10[i], &v[i]);
  napi_get_boolean(env, true, &v[7]);
  napi_get_boolean(env, false, &v[8]);
  napi_get_boolean(env, true, &v[9]);
}
#define RECORD_FNS(N, FIRST)                                                                  \
  FN(rec##N##_named) {                                                                        \
    napi_value o, v[N];                                                                       \
    values##N(env, v);                                                                        \
    CHECK(napi_create_object(env, &o));                                                       \
    for (int i = 0; i < N; i++) CHECK(napi_set_named_property(env, o, KEY_NAMES[FIRST + i], v[i])); \
    return o;                                                                                 \
  }                                                                                           \
  FN(rec##N##_keys) {                                                                         \
    napi_value o, v[N];                                                                       \
    values##N(env, v);                                                                        \
    CHECK(napi_create_object(env, &o));                                                       \
    for (int i = 0; i < N; i++) CHECK(napi_set_property(env, o, key(env, FIRST + i), v[i]));  \
    return o;                                                                                 \
  }                                                                                           \
  FN(rec##N##_define) {                                                                       \
    napi_value o, v[N];                                                                       \
    napi_property_descriptor d[N];                                                            \
    values##N(env, v);                                                                        \
    for (int i = 0; i < N; i++)                                                               \
      d[i] = (napi_property_descriptor){KEY_NAMES[FIRST + i], NULL, NULL, NULL, NULL, v[i],   \
                                        napi_default_jsproperty, NULL};                       \
    CHECK(napi_create_object(env, &o));                                                       \
    CHECK(napi_define_properties(env, o, N, d));                                              \
    return o;                                                                                 \
  }                                                                                           \
  FN(rec##N##_define_keys) {                                                                  \
    napi_value o, v[N];                                                                       \
    napi_property_descriptor d[N];                                                            \
    values##N(env, v);                                                                        \
    for (int i = 0; i < N; i++)                                                               \
      d[i] = (napi_property_descriptor){NULL, key(env, FIRST + i), NULL, NULL, NULL, v[i],    \
                                        napi_default_jsproperty, NULL};                       \
    CHECK(napi_create_object(env, &o));                                                       \
    CHECK(napi_define_properties(env, o, N, d));                                              \
    return o;                                                                                 \
  }                                                                                           \
  FN(rec##N##_with_props) {                                                                   \
    napi_value o, v[N], k[N], proto;                                                          \
    values##N(env, v);                                                                        \
    for (int i = 0; i < N; i++) k[i] = key(env, FIRST + i);                                   \
    CHECK(napi_get_reference_value(env, proto_ref, &proto));                                  \
    CHECK(p_owp(env, proto, k, v, N, &o));                                                    \
    return o;                                                                                 \
  }                                                                                           \
  FN(rec##N##_factory) {                                                                      \
    napi_value f, v[N], undef, o;                                                             \
    values##N(env, v);                                                                        \
    CHECK(napi_get_reference_value(env, factory##N##_ref, &f));                               \
    CHECK(napi_get_undefined(env, &undef));                                                   \
    CHECK(napi_call_function(env, undef, f, N, v, &o));                                       \
    return o;                                                                                 \
  }                                                                                           \
  FN(rec##N##_array) {                                                                        \
    napi_value a, v[N];                                                                       \
    values##N(env, v);                                                                        \
    CHECK(napi_create_array_with_length(env, N, &a));                                         \
    for (int i = 0; i < N; i++) CHECK(napi_set_element(env, a, i, v[i]));                     \
    return a;                                                                                 \
  }
RECORD_FNS(4, K_NAME)
RECORD_FNS(10, K_A)
// 4-field record encoded into the scratch: [u8 nameLen][name][u8 tagCount]([u8 len][bytes])*[u8 active][pad to 8][f64 score]
FN(rec4_scratch) {
  uint8_t* p = scratch;
  *p++ = 5;
  memcpy(p, "river", 5), p += 5;
  *p++ = 2;
  *p++ = 1, *p++ = 'a';
  *p++ = 2, *p++ = 'b', *p++ = 'b';
  *p++ = 1;
  double s = 2.5;
  memcpy(scratch + 16, &s, 8);
  return NULL;
}
FN(rec10_scratch) {
  double* d = (double*)scratch;
  for (int i = 0; i < 7; i++) d[i] = V10[i];
  d[7] = 1, d[8] = 0, d[9] = 1;
  return NULL;
}
// Rexc's BenchState: 8 fields, 6 optional strings (one null), a bool, an optional bool.
static const char* STATE_STR[6] = {"com.example.launcher", "com.example.launcher", "AXTextField", "Search for apps and commands...", NULL, "hello"};
static void state_values(napi_env env, napi_value v[8]) {
  int slot[6] = {0, 1, 2, 3, 4, 6};
  for (int i = 0; i < 6; i++) {
    if (STATE_STR[i]) napi_create_string_utf8(env, STATE_STR[i], strlen(STATE_STR[i]), &v[slot[i]]);
    else napi_get_null(env, &v[slot[i]]);
  }
  napi_get_boolean(env, true, &v[5]);
  napi_get_boolean(env, true, &v[7]);
}
FN(state_factory) {
  napi_value f, v[8], undef, o;
  state_values(env, v);
  CHECK(napi_get_reference_value(env, factory_state_ref, &f));
  CHECK(napi_get_undefined(env, &undef));
  CHECK(napi_call_function(env, undef, f, 8, v, &o));
  return o;
}
FN(state_with_props) {
  napi_value o, v[8], k[8], proto;
  state_values(env, v);
  for (int i = 0; i < 8; i++) k[i] = key(env, K_STATE + i);
  CHECK(napi_get_reference_value(env, proto_ref, &proto));
  CHECK(p_owp(env, proto, k, v, 8, &o));
  return o;
}
// [u8 len or 255 for null][bytes] for each of the 6 strings, then [u8 focused][u8 windowOpen: 0, 1, 2 = null].
FN(state_scratch) {
  uint8_t* p = scratch;
  for (int i = 0; i < 6; i++) {
    if (!STATE_STR[i]) { *p++ = 255; continue; }
    size_t n = strlen(STATE_STR[i]);
    *p++ = (uint8_t)n;
    memcpy(p, STATE_STR[i], n), p += n;
  }
  *p++ = 1, *p++ = 1;
  return NULL;
}
FN(set_state_factory) {
  ARGS(1);
  CHECK(napi_create_reference(env, argv[0], 1, &factory_state_ref));
  return NULL;
}
FN(set_factories) {
  ARGS(2);
  CHECK(napi_create_reference(env, argv[0], 1, &factory4_ref));
  CHECK(napi_create_reference(env, argv[1], 1, &factory10_ref));
  return NULL;
}

// Records in. Each reader extracts every field and returns a checksum.
static int32_t read4(napi_env env, napi_value name, napi_value tagv, napi_value active, napi_value score) {
  char buf[256];
  size_t len;
  int32_t sum = 0;
  napi_get_value_string_utf8(env, name, buf, sizeof buf, &len);
  sum += len;
  uint32_t n;
  napi_get_array_length(env, tagv, &n);
  for (uint32_t i = 0; i < n; i++) {
    napi_value t;
    napi_get_element(env, tagv, i, &t);
    napi_get_value_string_utf8(env, t, buf, sizeof buf, &len);
    sum += len;
  }
  bool b;
  napi_get_value_bool(env, active, &b);
  napi_valuetype type;
  napi_typeof(env, score, &type);
  if (type == napi_number) {
    double d;
    napi_get_value_double(env, score, &d);
    sum += (int32_t)d;
  }
  return sum + b;
}
FN(read4_named) {
  ARGS(1);
  napi_value v[4];
  for (int i = 0; i < 4; i++) CHECK(napi_get_named_property(env, argv[0], KEY_NAMES[K_NAME + i], &v[i]));
  return int32(env, read4(env, v[0], v[1], v[2], v[3]));
}
FN(read4_keys) {
  ARGS(1);
  napi_value v[4];
  for (int i = 0; i < 4; i++) CHECK(napi_get_property(env, argv[0], key(env, K_NAME + i), &v[i]));
  return int32(env, read4(env, v[0], v[1], v[2], v[3]));
}
FN(read4_args) {
  ARGS(4);
  return int32(env, read4(env, argv[0], argv[1], argv[2], argv[3]));
}
static int32_t read10(napi_env env, napi_value* v) {
  double sum = 0;
  for (int i = 0; i < 7; i++) {
    double d;
    napi_get_value_double(env, v[i], &d);
    sum += d;
  }
  for (int i = 7; i < 10; i++) {
    bool b;
    napi_get_value_bool(env, v[i], &b);
    sum += b;
  }
  return (int32_t)sum;
}
FN(read10_named) {
  ARGS(1);
  napi_value v[10];
  for (int i = 0; i < 10; i++) CHECK(napi_get_named_property(env, argv[0], KEY_NAMES[K_A + i], &v[i]));
  return int32(env, read10(env, v));
}
FN(read10_keys) {
  ARGS(1);
  napi_value v[10];
  for (int i = 0; i < 10; i++) CHECK(napi_get_property(env, argv[0], key(env, K_A + i), &v[i]));
  return int32(env, read10(env, v));
}
FN(read10_args) {
  ARGS(10);
  return int32(env, read10(env, argv));
}
FN(read10_scratch) {
  double* d = (double*)scratch, sum = 0;
  for (int i = 0; i < 10; i++) sum += d[i];
  return int32(env, (int32_t)sum);
}

// ---- 5. async --------------------------------------------------------------
typedef struct job {
  struct job* next;
  napi_deferred deferred;
  int32_t value;
  int mode;
  napi_async_work work;
} job;
static pthread_mutex_t in_lock = PTHREAD_MUTEX_INITIALIZER, out_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t in_cond = PTHREAD_COND_INITIALIZER;
static job *in_head, *in_tail, *out_head;
static atomic_int in_count;
static bool worker_sleeping, out_signaled, worker_started;
static napi_threadsafe_function tsfn_each, tsfn_batch;
static uv_async_t uv_handle;
static bool uv_ready;
static napi_async_context uv_context;
static napi_ref uv_resource_ref;
static napi_env main_env;

static void deliver(job* j);
static void* worker_main(void* arg) {
  (void)arg;
  for (;;) {
    // Spin briefly before sleeping so a steady stream does not pay a wake-up per job.
    for (int i = 0; i < 20000 && atomic_load_explicit(&in_count, memory_order_acquire) == 0; i++) {
#if defined(__aarch64__)
      __asm__ volatile("yield");
#elif defined(__x86_64__)
      __asm__ volatile("pause");
#else
      atomic_signal_fence(memory_order_seq_cst);
#endif
    }
    pthread_mutex_lock(&in_lock);
    while (!in_head) {
      worker_sleeping = true;
      pthread_cond_wait(&in_cond, &in_lock);
      worker_sleeping = false;
    }
    job* list = in_head;
    in_head = in_tail = NULL;
    atomic_store(&in_count, 0);
    pthread_mutex_unlock(&in_lock);
    while (list) {
      job* next = list->next;
      list->value += 1;  // the "work"
      deliver(list);
      list = next;
    }
  }
  return NULL;
}
static void submit(job* j) {
  j->next = NULL;
  pthread_mutex_lock(&in_lock);
  if (in_tail) in_tail->next = j;
  else in_head = j;
  in_tail = j;
  atomic_fetch_add_explicit(&in_count, 1, memory_order_release);
  bool wake = worker_sleeping;
  pthread_mutex_unlock(&in_lock);
  if (wake) pthread_cond_signal(&in_cond);
}
static void resolve(napi_env env, job* j) {
  napi_value v;
  napi_create_int32(env, j->value, &v);
  napi_resolve_deferred(env, j->deferred, v);
  free(j);
}
static void drain(napi_env env) {
  pthread_mutex_lock(&out_lock);
  job* list = out_head;
  out_head = NULL;
  out_signaled = false;
  pthread_mutex_unlock(&out_lock);
  // The list is LIFO; order does not matter for promises.
  while (list) {
    job* next = list->next;
    resolve(env, list);
    list = next;
  }
}
static void each_call_js(napi_env env, napi_value cb, void* ctx, void* data) {
  (void)cb, (void)ctx;
  if (env) resolve(env, data);
}
static void batch_call_js(napi_env env, napi_value cb, void* ctx, void* data) {
  (void)cb, (void)ctx, (void)data;
  if (env) drain(env);
}
static void uv_drain(uv_async_t* h) {
  (void)h;
  napi_env env = main_env;
  napi_handle_scope hs;
  napi_callback_scope cs;
  napi_value resource;
  napi_open_handle_scope(env, &hs);
  napi_get_reference_value(env, uv_resource_ref, &resource);
  napi_open_callback_scope(env, resource, uv_context, &cs);
  drain(env);
  napi_close_callback_scope(env, cs);  // runs the microtasks the resolutions queued
  napi_close_handle_scope(env, hs);
}
static void deliver(job* j) {
  if (j->mode == 0) {
    napi_call_threadsafe_function(tsfn_each, j, napi_tsfn_nonblocking);
    return;
  }
  pthread_mutex_lock(&out_lock);
  j->next = out_head;
  out_head = j;
  bool signal = !out_signaled;
  out_signaled = true;
  pthread_mutex_unlock(&out_lock);
  if (signal) {
    if (j->mode == 1) napi_call_threadsafe_function(tsfn_batch, NULL, napi_tsfn_nonblocking);
    else p_uv_async_send(&uv_handle);
  }
}
FN(async_open) {
  napi_value name;
  napi_create_string_utf8(env, "floor", 5, &name);
  main_env = env;
  if (!worker_started) {
    pthread_t t;
    pthread_create(&t, NULL, worker_main, NULL);
    pthread_detach(t);
    worker_started = true;
    CHECK(napi_create_threadsafe_function(env, NULL, NULL, name, 0, 1, NULL, NULL, NULL, each_call_js, &tsfn_each));
    CHECK(napi_create_threadsafe_function(env, NULL, NULL, name, 0, 1, NULL, NULL, NULL, batch_call_js, &tsfn_batch));
    uv_loop_t* loop = NULL;
    if (p_uv_async_init && napi_get_uv_event_loop(env, &loop) == napi_ok && loop &&
        p_uv_async_init(loop, &uv_handle, uv_drain) == 0) {
      napi_value resource;
      napi_create_object(env, &resource);
      napi_create_reference(env, resource, 1, &uv_resource_ref);
      napi_async_init(env, resource, name, &uv_context);
      uv_ready = true;
    }
  }
  napi_ref_threadsafe_function(env, tsfn_each);
  napi_ref_threadsafe_function(env, tsfn_batch);
  if (uv_ready) p_uv_ref((uv_handle_t*)&uv_handle);
  napi_value r;
  napi_get_boolean(env, uv_ready, &r);
  return r;
}
FN(async_close) {
  napi_unref_threadsafe_function(env, tsfn_each);
  napi_unref_threadsafe_function(env, tsfn_batch);
  if (uv_ready) p_uv_unref((uv_handle_t*)&uv_handle);
  return NULL;
}
static napi_value start(napi_env env, napi_callback_info info, int mode) {
  ARGS(1);
  job* j = malloc(sizeof *j);
  napi_value promise;
  CHECK(napi_get_value_int32(env, argv[0], &j->value));
  j->mode = mode;
  CHECK(napi_create_promise(env, &j->deferred, &promise));
  submit(j);
  return promise;
}
FN(async_tsfn) { return start(env, info, 0); }
FN(async_batch) { return start(env, info, 1); }
FN(async_uv) { return start(env, info, 2); }
static void work_execute(napi_env env, void* data) {
  (void)env;
  ((job*)data)->value += 1;
}
static void work_complete(napi_env env, napi_status status, void* data) {
  (void)status;
  job* j = data;
  napi_delete_async_work(env, j->work);
  resolve(env, j);
}
FN(async_work) {
  ARGS(1);
  job* j = malloc(sizeof *j);
  napi_value promise, name;
  CHECK(napi_get_value_int32(env, argv[0], &j->value));
  CHECK(napi_create_promise(env, &j->deferred, &promise));
  CHECK(napi_get_reference_value(env, work_name_ref, &name));
  CHECK(napi_create_async_work(env, NULL, name, work_execute, work_complete, j, &j->work));
  CHECK(napi_queue_async_work(env, j->work));
  return promise;
}
FN(async_ready) {
  ARGS(1);
  napi_deferred d;
  napi_value promise;
  CHECK(napi_create_promise(env, &d, &promise));
  CHECK(napi_resolve_deferred(env, d, argv[0]));
  return promise;
}

// ---- 6. events -------------------------------------------------------------
typedef struct {
  napi_threadsafe_function tsfn;
  int32_t n;
  int mode;  // 0 per event, 1 batch with a call per event, 2 batch into the shared Int32Array
  pthread_mutex_t lock;
  int32_t *buf, len, cap;
  bool signaled;
  int32_t delivered;
  napi_ref listener;
} emitter;
static emitter* uv_emitter;
static void* emit_main(void* arg) {
  emitter* e = arg;
  for (int32_t i = 0; i < e->n; i++) {
    if (e->mode == 0) {
      napi_call_threadsafe_function(e->tsfn, (void*)(intptr_t)i, napi_tsfn_blocking);
      continue;
    }
    pthread_mutex_lock(&e->lock);
    if (e->len == e->cap) e->buf = realloc(e->buf, (e->cap = e->cap * 2) * sizeof(int32_t));
    e->buf[e->len++] = i;
    bool signal = !e->signaled;
    e->signaled = true;
    pthread_mutex_unlock(&e->lock);
    if (signal) {
      if (e->mode == 3) p_uv_async_send(&uv_handle);
      else napi_call_threadsafe_function(e->tsfn, NULL, napi_tsfn_blocking);
    }
  }
  if (e->tsfn) napi_release_threadsafe_function(e->tsfn, napi_tsfn_release);
  return NULL;
}
static void emitter_drain(napi_env env, napi_value cb, emitter* e) {
  pthread_mutex_lock(&e->lock);
  int32_t* list = e->buf;
  int32_t len = e->len;
  e->buf = malloc((e->cap = len > 1024 ? len : 1024) * sizeof(int32_t));
  e->len = 0;
  e->signaled = false;
  pthread_mutex_unlock(&e->lock);
  napi_value undef, arg;
  napi_get_undefined(env, &undef);
  if (e->mode == 1) {
    for (int32_t i = 0; i < len; i++) {
      napi_handle_scope hs;
      napi_open_handle_scope(env, &hs);
      napi_create_int32(env, list[i], &arg);
      napi_call_function(env, undef, cb, 1, &arg, NULL);
      napi_close_handle_scope(env, hs);
    }
  } else if (e->mode == 4) {
    // Tick-like records {index, label}: 16-byte slots [i32 index][i32 label length][8 label bytes].
    for (int32_t off = 0; off < len;) {
      int32_t chunk = len - off < SCRATCH_SIZE / 16 ? len - off : SCRATCH_SIZE / 16;
      for (int32_t k = 0; k < chunk; k++) {
        int32_t* slot = (int32_t*)(scratch + 16 * k);
        slot[0] = list[off + k];
        slot[1] = 4;
        memcpy(scratch + 16 * k + 8, "tick", 4);
      }
      napi_create_int32(env, chunk, &arg);
      napi_call_function(env, undef, cb, 1, &arg, NULL);
      off += chunk;
    }
  } else {
    int32_t* shared = (int32_t*)scratch;
    for (int32_t off = 0; off < len;) {
      int32_t chunk = len - off < SCRATCH_SIZE / 4 ? len - off : SCRATCH_SIZE / 4;
      memcpy(shared, list + off, chunk * sizeof(int32_t));
      napi_create_int32(env, chunk, &arg);
      napi_call_function(env, undef, cb, 1, &arg, NULL);
      off += chunk;
    }
  }
  free(list);
  e->delivered += len;
}
static void emit_each_js(napi_env env, napi_value cb, void* ctx, void* data) {
  (void)ctx;
  if (!env) return;
  napi_value undef, arg;
  napi_get_undefined(env, &undef);
  napi_create_int32(env, (int32_t)(intptr_t)data, &arg);
  napi_call_function(env, undef, cb, 1, &arg, NULL);
}
static void emit_batch_js(napi_env env, napi_value cb, void* ctx, void* data) {
  (void)data;
  if (env) emitter_drain(env, cb, ctx);
}
static void emit_finalize(napi_env env, void* data, void* hint) {
  (void)env, (void)hint;
  emitter* e = data;
  free(e->buf);
  free(e);
}
static void uv_emit(uv_async_t* h) {
  (void)h;
  napi_env env = main_env;
  emitter* e = uv_emitter;
  napi_handle_scope hs;
  napi_callback_scope cs;
  napi_value resource, cb;
  napi_open_handle_scope(env, &hs);
  napi_get_reference_value(env, uv_resource_ref, &resource);
  napi_get_reference_value(env, e->listener, &cb);
  napi_open_callback_scope(env, resource, uv_context, &cs);
  emitter_drain(env, cb, e);
  napi_close_callback_scope(env, cs);
  napi_close_handle_scope(env, hs);
}
// events(listener, n, mode): starts a thread that emits 0..n-1.
FN(events) {
  ARGS(3);
  emitter* e = calloc(1, sizeof *e);
  int32_t mode;
  CHECK(napi_get_value_int32(env, argv[1], &e->n));
  CHECK(napi_get_value_int32(env, argv[2], &mode));
  e->mode = mode;
  e->cap = 1024;
  e->buf = malloc(e->cap * sizeof(int32_t));
  pthread_mutex_init(&e->lock, NULL);
  napi_value name;
  napi_create_string_utf8(env, "events", 6, &name);
  if (mode == 3) {
    if (!uv_ready) {
      napi_throw_error(env, NULL, "no libuv");
      return NULL;
    }
    // The uv handle is shared with the async benchmarks: route it to this emitter.
    napi_create_reference(env, argv[0], 1, &e->listener);
    uv_emitter = e;
    uv_handle.async_cb = uv_emit;
    p_uv_ref((uv_handle_t*)&uv_handle);
  } else {
    CHECK(napi_create_threadsafe_function(env, argv[0], NULL, name, 0, 1, e, emit_finalize, e,
                                          mode == 0 ? emit_each_js : emit_batch_js, &e->tsfn));
  }
  pthread_t t;
  pthread_create(&t, NULL, emit_main, e);
  pthread_detach(t);
  return NULL;
}
FN(events_uv_done) {
  // Restore the async handler after a uv events run.
  uv_handle.async_cb = uv_drain;
  p_uv_unref((uv_handle_t*)&uv_handle);
  return NULL;
}

// ---- 7. closures -----------------------------------------------------------
// call_n(fn, n): calls fn(i) n times from native, one handle scope per call.
FN(call_n) {
  ARGS(2);
  int32_t n, sum = 0;
  CHECK(napi_get_value_int32(env, argv[1], &n));
  napi_value undef;
  napi_get_undefined(env, &undef);
  for (int32_t i = 0; i < n; i++) {
    napi_handle_scope hs;
    napi_value arg, out;
    int32_t r;
    napi_open_handle_scope(env, &hs);
    napi_create_int32(env, i, &arg);
    napi_call_function(env, undef, argv[0], 1, &arg, &out);
    napi_get_value_int32(env, out, &r);
    sum += r;
    napi_close_handle_scope(env, hs);
  }
  return int32(env, sum);
}
FN(set_fn) {
  ARGS(1);
  CHECK(napi_create_reference(env, argv[0], 1, &fn_ref));
  return NULL;
}
// The retained function, fetched from its reference per call, as a held closure would be.
FN(call_ref_n) {
  ARGS(1);
  int32_t n, sum = 0;
  CHECK(napi_get_value_int32(env, argv[0], &n));
  napi_value undef;
  napi_get_undefined(env, &undef);
  for (int32_t i = 0; i < n; i++) {
    napi_handle_scope hs;
    napi_value arg, out, fn;
    int32_t r;
    napi_open_handle_scope(env, &hs);
    napi_get_reference_value(env, fn_ref, &fn);
    napi_create_int32(env, i, &arg);
    napi_call_function(env, undef, fn, 1, &arg, &out);
    napi_get_value_int32(env, out, &r);
    sum += r;
    napi_close_handle_scope(env, hs);
  }
  return int32(env, sum);
}
static napi_value closure_cb(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value arg;
  void* data;
  int32_t x;
  napi_get_cb_info(env, info, &argc, &arg, NULL, &data);
  napi_get_value_int32(env, arg, &x);
  return int32(env, x + *(int32_t*)data);
}
static void free_finalizer(napi_env env, void* data, void* hint) {
  (void)env, (void)hint;
  free(data);
}
static int32_t closure_static = 1;
FN(make_closure) {
  napi_value f;
  int32_t* state = malloc(sizeof *state);
  *state = 1;
  CHECK(napi_create_function(env, "c", 1, closure_cb, state, &f));
  CHECK(napi_add_finalizer(env, f, state, FIN(free_finalizer), NULL, NULL));
  return f;
}
FN(make_closure_static) {
  napi_value f;
  CHECK(napi_create_function(env, "c", 1, closure_cb, &closure_static, &f));
  return f;
}

// ---- 8. holding native objects ---------------------------------------------
typedef struct {
  int32_t value;
} native;
FN(native_ctor) {
  size_t argc = 1;
  napi_value arg, self;
  CHECK(napi_get_cb_info(env, info, &argc, &arg, &self, NULL));
  native* p = malloc(sizeof *p);
  CHECK(napi_get_value_int32(env, arg, &p->value));
  CHECK(napi_wrap(env, self, p, FIN(free_finalizer), NULL, NULL));
  return self;
}
static native static_native = {7};
FN(native_ctor_nofin) {
  napi_value self;
  CHECK(napi_get_cb_info(env, info, NULL, NULL, &self, NULL));
  CHECK(napi_wrap(env, self, &static_native, NULL, NULL, NULL));
  return self;
}
FN(native_get) {
  napi_value self;
  void* p;
  CHECK(napi_get_cb_info(env, info, NULL, NULL, &self, NULL));
  CHECK(napi_unwrap(env, self, &p));
  return int32(env, ((native*)p)->value);
}
FN(external_new) {
  ARGS(1);
  native* p = malloc(sizeof *p);
  CHECK(napi_get_value_int32(env, argv[0], &p->value));
  napi_value r;
  CHECK(napi_create_external(env, p, FIN(free_finalizer), NULL, &r));
  return r;
}
FN(external_get) {
  ARGS(1);
  void* p;
  CHECK(napi_get_value_external(env, argv[0], &p));
  return int32(env, ((native*)p)->value);
}
#define SLOTS (1 << 21)
static int32_t slot_value[SLOTS], slot_next[SLOTS], free_head = -1, slot_top;
FN(handle_new) {
  ARGS(1);
  int32_t h = free_head >= 0 ? free_head : slot_top++;
  if (h == free_head) free_head = slot_next[h];
  CHECK(napi_get_value_int32(env, argv[0], &slot_value[h]));
  return int32(env, h);
}
FN(handle_get) {
  ARGS(1);
  int32_t h;
  CHECK(napi_get_value_int32(env, argv[0], &h));
  return int32(env, slot_value[h]);
}
FN(handle_free) {
  ARGS(1);
  int32_t h;
  CHECK(napi_get_value_int32(env, argv[0], &h));
  slot_next[h] = free_head;
  free_head = h;
  return NULL;
}

// ---- registration ----------------------------------------------------------
#define M(name) {#name, NULL, name, NULL, NULL, NULL, napi_default, NULL}
static napi_value init(napi_env env, napi_value exports) {
  p_ext_latin1 = (ext_latin1_t)dlsym(RTLD_DEFAULT, "node_api_create_external_string_latin1");
  p_ext_utf16 = (ext_utf16_t)dlsym(RTLD_DEFAULT, "node_api_create_external_string_utf16");
  p_key_utf8 = (key_utf8_t)dlsym(RTLD_DEFAULT, "node_api_create_property_key_utf8");
  p_key_latin1 = (key_utf8_t)dlsym(RTLD_DEFAULT, "node_api_create_property_key_latin1");
  p_key_utf16 = (key_utf16_t)dlsym(RTLD_DEFAULT, "node_api_create_property_key_utf16");
  p_owp = (owp_t)dlsym(RTLD_DEFAULT, "node_api_create_object_with_properties");
  p_uv_async_init = dlsym(RTLD_DEFAULT, "uv_async_init");
  p_uv_async_send = dlsym(RTLD_DEFAULT, "uv_async_send");
  p_uv_ref = dlsym(RTLD_DEFAULT, "uv_ref");
  p_uv_unref = dlsym(RTLD_DEFAULT, "uv_unref");
  for (int i = 0; i < 1024; i++) ASCII1K[i] = 'a' + i % 26, ASCII1K_U16[i] = 'a' + i % 26;
  for (int i = 0; i < 16; i++) ASCII16_U16[i] = ASCII16[i];
  for (int i = 0; i < 65536; i++) SRC[i] = i * 7;

  napi_value v;
  napi_create_string_utf8(env, ASCII16, 16, &v), napi_create_reference(env, v, 1, &ref_a16);
  napi_create_string_utf8(env, NONASCII_UTF8, NONASCII_UTF8_LEN, &v), napi_create_reference(env, v, 1, &ref_u16);
  napi_create_string_utf8(env, ASCII1K, 1024, &v), napi_create_reference(env, v, 1, &ref_a1k);
  for (int i = 0; i < K_COUNT; i++) {
    if (p_key_utf8) p_key_utf8(env, KEY_NAMES[i], NAPI_AUTO_LENGTH, &v);
    else napi_create_string_utf8(env, KEY_NAMES[i], NAPI_AUTO_LENGTH, &v);
    napi_create_reference(env, v, 1, &key_refs[i]);
  }
  napi_value global, object, proto;
  napi_get_global(env, &global);
  napi_get_named_property(env, global, "Object", &object);
  napi_get_named_property(env, object, "prototype", &proto);
  napi_create_reference(env, proto, 1, &proto_ref);
  napi_create_string_utf8(env, "work", 4, &v), napi_create_reference(env, v, 1, &work_name_ref);
  napi_value ab;
  napi_create_arraybuffer(env, SCRATCH_SIZE, (void**)&scratch, &ab);
  napi_create_reference(env, ab, 1, &scratch_ref);
  napi_set_named_property(env, exports, "scratch", ab);

  napi_property_descriptor methods[] = {
      M(noop), M(add), M(add_f64),
      M(out_utf8_a16), M(out_utf8_u16), M(out_utf8_a1k), M(out_latin1_a16), M(out_latin1_a1k),
      M(out_utf16_a16), M(out_utf16_u16), M(out_utf16_a1k), M(out_ext_latin1_a16), M(out_ext_latin1_a1k),
      M(out_ext_utf16_u16), M(out_ext_utf16_a1k), M(out_key_utf8_a16), M(out_key_latin1_a16),
      M(out_key_utf16_u16), M(out_cached_a16), M(out_cached_u16), M(out_cached_a1k), M(was_copied),
      M(out_scratch_a16), M(out_scratch_u16), M(out_scratch_a1k),
      M(in_utf8), M(in_utf8_twice), M(in_latin1), M(in_utf16), M(in_scratch),
      M(echo_utf8), M(echo_latin1), M(echo_utf16),
      M(bytes_buffer_copy), M(bytes_ab_copy), M(bytes_ext_ab), M(bytes_ext_buffer), M(bytes_scratch),
      M(bytes_in_view), M(bytes_in_copy), M(bytes_in_buffer), M(bytes_in_scratch),
      M(rec4_named), M(rec4_keys), M(rec4_define), M(rec4_define_keys), M(rec4_with_props), M(rec4_factory),
      M(rec4_array), M(rec4_scratch),
      M(rec10_named), M(rec10_keys), M(rec10_define), M(rec10_define_keys), M(rec10_with_props),
      M(rec10_factory), M(rec10_array), M(rec10_scratch), M(set_factories),
      M(state_factory), M(state_with_props), M(state_scratch), M(set_state_factory),
      M(read4_named), M(read4_keys), M(read4_args), M(read10_named), M(read10_keys), M(read10_args),
      M(read10_scratch),
      M(async_open), M(async_close), M(async_tsfn), M(async_batch), M(async_uv), M(async_work), M(async_ready),
      M(events), M(events_uv_done),
      M(call_n), M(set_fn), M(call_ref_n), M(make_closure), M(make_closure_static),
      M(external_new), M(external_get), M(handle_new), M(handle_get), M(handle_free),
  };
  napi_define_properties(env, exports, sizeof methods / sizeof *methods, methods);
  napi_value cls, cls2;
  napi_property_descriptor proto_methods[] = {{"get", NULL, native_get, NULL, NULL, NULL, napi_default, NULL}};
  napi_define_class(env, "Native", NAPI_AUTO_LENGTH, native_ctor, NULL, 1, proto_methods, &cls);
  napi_define_class(env, "NativeNoFinalizer", NAPI_AUTO_LENGTH, native_ctor_nofin, NULL, 1, proto_methods, &cls2);
  napi_set_named_property(env, exports, "Native", cls);
  napi_set_named_property(env, exports, "NativeNoFinalizer", cls2);
  napi_value flags;
  napi_create_object(env, &flags);
  const char* names[] = {"externalStrings", "propertyKeys", "objectWithProperties", "libuv", "tickEvents"};
  bool present[] = {p_ext_latin1 != NULL, p_key_utf8 != NULL, p_owp != NULL, p_uv_async_init != NULL, true};
  for (int i = 0; i < 5; i++) {
    napi_get_boolean(env, present[i], &v);
    napi_set_named_property(env, flags, names[i], v);
  }
  napi_set_named_property(env, exports, "has", flags);
  return exports;
}
NAPI_MODULE_INIT() { return init(env, exports); }
