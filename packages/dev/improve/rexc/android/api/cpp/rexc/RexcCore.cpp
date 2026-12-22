// The Rexc C ABI over Expo's generated trampolines. JSI-free: it includes only <jni.h> and kolibri.
//
// It drives the very methods Expo's JavaScript bridge drives - the trampolines the compiler plugin
// generated, resolved from the same `ModuleBuilder` description - with Rust's values instead of
// `jsi::Value`s. Buffered values use kolibri's per-thread binary buffer, the one Expo's Kotlin
// `Trampoline` reads and writes on the calling thread.

#include "rexc_android.h"
#include "rexc_buffers.h"  // Rexc buffers

#include <jni.h>

#include <algorithm>
#include <atomic>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <unordered_map>
#include <vector>

#include <kolibri/NativeObject.h>
#include <kolibri/binary/BinaryBuffer.h>
#include <kolibri/env.h>
#include <kolibri/string_utils.h>

#if defined(__APPLE__)
#include <mach-o/dyld.h>
#else
#include <link.h>
#endif

static_assert(sizeof(rexc_jvalue) == sizeof(jvalue), "rexc_jvalue must mirror jvalue");

namespace rexc::android {
  namespace {
    constexpr int kMaxSlots = 10;  // Expo's 8 arguments, the payload length, the promise handle.

    struct Classes {
      jclass host = nullptr;
      jclass binding = nullptr;
      jclass member = nullptr;
      jclass calls = nullptr;
      jmethodID errorFields = nullptr;
      jclass throwableHelper = nullptr;
      jclass rustFunction = nullptr;
      jclass callException = nullptr;
      jmethodID rustFunctionInit = nullptr;
      jclass closureCalls = nullptr;
      jmethodID closureCallsBuffer = nullptr;
      jmethodID closureCallsSettle = nullptr;
      jmethodID callExceptionInit = nullptr;

      jmethodID hostBind = nullptr;
      jmethodID hostUnsubscribe = nullptr;
      jmethodID bindingFunction = nullptr;
      jmethodID bindingGetter = nullptr;
      jmethodID bindingSetter = nullptr;
      jmethodID bindingSubscribe = nullptr;
      jfieldID bindingInstance = nullptr;
      jfieldID memberMethodName = nullptr;
      jfieldID memberDescriptor = nullptr;
      jfieldID memberShape = nullptr;
      jmethodID callsHandle = nullptr;
      jmethodID callsCancel = nullptr;
      jmethodID callsForget = nullptr;
      jmethodID describe = nullptr;
      jmethodID bindingOverflowBuffer = nullptr;
      jmethodID bindingOverflowArguments = nullptr;
      jmethodID bindingOverflowResult = nullptr;
      jmethodID bufferPosition = nullptr;

      // Platform objects (`P`): the RexcSharedRef Rexc wraps Rust's objects in, and SharedRef.getRef().
      jclass rexcSharedRef = nullptr;
      jmethodID rexcSharedRefInit = nullptr;
      jmethodID sharedRefGet = nullptr;
    };

    // Filled in JNI_OnLoad, where FindClass sees the app's class loader. A Rust thread attached
    // later sees only the system loader, so nothing may be looked up by name from there.
    Classes gClasses;

    struct Host {
      jobject object;  // global ref to the Kotlin RexcHost
    };

    /** The host Rust code gets from rexc_api.current_host: the latest started and not yet closed. */
    std::atomic<Host*> gCurrentHost{nullptr};

    void* currentHost() {
      return gCurrentHost.load(std::memory_order_acquire);
    }

    // --- Activities (rexc_api.activity_subscribe) -------------------------------------------------------------
    // One recursive lock around the live set, the listeners and every call to them: a listener sees each
    // activity created before it is destroyed, also while it subscribes, and may unsubscribe from inside a call.
    struct ActivityListener {
      void* ctx;
      void (*fn)(void*, int32_t, int32_t);
      rexc_drop_fn drop;
      ~ActivityListener() {
        if (drop != nullptr) drop(ctx);
      }
    };
    std::recursive_mutex gActivitiesLock;
    std::vector<int32_t> gLiveActivities;
    std::unordered_map<int64_t, std::shared_ptr<ActivityListener>> gActivityListeners;
    int64_t gNextActivityListener = 1;

    int64_t activitySubscribe(void* ctx, void (*fn)(void*, int32_t, int32_t), rexc_drop_fn drop) {
      std::lock_guard<std::recursive_mutex> lock(gActivitiesLock);
      std::shared_ptr<ActivityListener> listener(new ActivityListener{ctx, fn, drop});
      const int64_t token = gNextActivityListener++;
      gActivityListeners.emplace(token, listener);
      for (const int32_t id: std::vector<int32_t>(gLiveActivities)) listener->fn(listener->ctx, id, 1);
      return token;
    }

    void activityUnsubscribe(int64_t token) {
      std::shared_ptr<ActivityListener> removed;
      {
        std::lock_guard<std::recursive_mutex> lock(gActivitiesLock);
        auto found = gActivityListeners.find(token);
        if (found == gActivityListeners.end()) return;
        removed = std::move(found->second);
        gActivityListeners.erase(found);
      }
      // `removed` drops here, or after the call running it ends (that call holds its own reference).
    }

    void reportActivity(int32_t id, bool created) {
      std::lock_guard<std::recursive_mutex> lock(gActivitiesLock);
      if (created) {
        gLiveActivities.push_back(id);
      } else {
        gLiveActivities.erase(std::remove(gLiveActivities.begin(), gLiveActivities.end(), id), gLiveActivities.end());
      }
      std::vector<std::shared_ptr<ActivityListener>> listeners;
      for (auto& [token, listener]: gActivityListeners) listeners.push_back(listener);
      for (auto& listener: listeners) listener->fn(listener->ctx, id, created ? 1 : 0);
    }

    jclass globalClass(JNIEnv* env, const char* name) {
      jclass local = env->FindClass(name);
      if (local == nullptr) {
        return nullptr;
      }
      auto global = static_cast<jclass>(env->NewGlobalRef(local));
      env->DeleteLocalRef(local);
      return global;
    }

    char* copyString(const std::string& value) {
      char* copy = static_cast<char*>(std::malloc(value.size() + 1));
      std::memcpy(copy, value.data(), value.size());
      copy[value.size()] = '\0';
      return copy;
    }

    rexc_error* makeError(const std::string& code, const std::string& message) {
      auto* error = static_cast<rexc_error*>(std::malloc(sizeof(rexc_error)));
      error->code = copyString(code);
      error->message = copyString(message);
      error->fields = nullptr;
      error->fields_len = 0;
      return error;
    }

    void setError(rexc_error** out, const std::string& code, const std::string& message) {
      if (out != nullptr) {
        *out = makeError(code, message);
      }
    }

    /**
     * Converts standard UTF-8 bytes into a Java String (`NewString` UTF-16).
     * Never passes non-ASCII or embedded-NUL bytes to `NewStringUTF`, which expects JNI Modified UTF-8
     * and aborts under CheckJNI (or corrupts 4-byte supplementary codepoints / emojis).
     */
    jstring newJStringFromUtf8Bytes(JNIEnv* env, const uint8_t* data, size_t len) {
      if (len == 0) {
        const jchar empty = 0;
        return env->NewString(&empty, 0);
      }
      bool simpleAscii = true;
      for (size_t i = 0; i < len; i++) {
        const uint8_t b = data[i];
        if (b == 0 || b >= 0x80) {
          simpleAscii = false;
          break;
        }
      }
      if (simpleAscii) {
        if (len < 256) {
          char buf[256];
          std::memcpy(buf, data, len);
          buf[len] = '\0';
          return env->NewStringUTF(buf);
        }
        std::string buf(reinterpret_cast<const char*>(data), len);
        return env->NewStringUTF(buf.c_str());
      }
      auto transcode = [&](jchar* out) -> jsize {
        jsize n = 0;
        size_t i = 0;
        while (i < len) {
          const uint8_t b0 = data[i++];
          if (b0 < 0x80) {
            out[n++] = static_cast<jchar>(b0);
          } else if ((b0 & 0xE0) == 0xC0 && i < len && (data[i] & 0xC0) == 0x80) {
            const uint8_t b1 = data[i++];
            const uint32_t cp = ((static_cast<uint32_t>(b0) & 0x1Fu) << 6) | (static_cast<uint32_t>(b1) & 0x3Fu);
            out[n++] = cp >= 0x80u ? static_cast<jchar>(cp) : static_cast<jchar>(0xFFFDu);
          } else if ((b0 & 0xF0) == 0xE0 && i + 1 < len && (data[i] & 0xC0) == 0x80 && (data[i + 1] & 0xC0) == 0x80) {
            const uint8_t b1 = data[i++];
            const uint8_t b2 = data[i++];
            const uint32_t cp = ((static_cast<uint32_t>(b0) & 0x0Fu) << 12) |
              ((static_cast<uint32_t>(b1) & 0x3Fu) << 6) |
              (static_cast<uint32_t>(b2) & 0x3Fu);
            out[n++] = (cp >= 0x800u && (cp < 0xD800u || cp > 0xDFFFu))
              ? static_cast<jchar>(cp)
              : static_cast<jchar>(0xFFFDu);
          } else if ((b0 & 0xF8) == 0xF0 && i + 2 < len &&
                     (data[i] & 0xC0) == 0x80 && (data[i + 1] & 0xC0) == 0x80 && (data[i + 2] & 0xC0) == 0x80) {
            const uint8_t b1 = data[i++];
            const uint8_t b2 = data[i++];
            const uint8_t b3 = data[i++];
            uint32_t cp = ((static_cast<uint32_t>(b0) & 0x07u) << 18) |
              ((static_cast<uint32_t>(b1) & 0x3Fu) << 12) |
              ((static_cast<uint32_t>(b2) & 0x3Fu) << 6) |
              (static_cast<uint32_t>(b3) & 0x3Fu);
            if (cp >= 0x10000u && cp <= 0x10FFFFu) {
              cp -= 0x10000u;
              out[n++] = static_cast<jchar>(0xD800u | (cp >> 10));
              out[n++] = static_cast<jchar>(0xDC00u | (cp & 0x3FFu));
            } else {
              out[n++] = 0xFFFD;
            }
          } else {
            out[n++] = 0xFFFD;
          }
        }
        return n;
      };
      if (len <= 256) {
        jchar stackUtf16[256];
        const jsize utf16Len = transcode(stackUtf16);
        return env->NewString(stackUtf16, utf16Len);
      }
      std::vector<jchar> heapUtf16(len);
      const jsize utf16Len = transcode(heapUtf16.data());
      return env->NewString(heapUtf16.data(), utf16Len);
    }

    jstring newJStringFromCStr(JNIEnv* env, const char* utf8) {
      if (utf8 == nullptr) {
        return nullptr;
      }
      return newJStringFromUtf8Bytes(env, reinterpret_cast<const uint8_t*>(utf8), std::strlen(utf8));
    }

    /**
     * Converts a Java `jstring` (UTF-16) into standard UTF-8 in `out` (not JNI Modified UTF-8, which
     * encodes supplementary codepoints as 6-byte CESU-8 surrogates and `\0` as `0xC0 0x80`).
     */
    void utf8FromJString(JNIEnv* env, jstring value, std::string& out) {
      out.clear();
      if (value == nullptr) {
        return;
      }
      const jsize utf16Len = env->GetStringLength(value);
      if (utf16Len <= 0) {
        return;
      }
      jchar stackUtf16[256];
      std::vector<jchar> heapUtf16;
      jchar* utf16 = stackUtf16;
      if (utf16Len > 256) {
        heapUtf16.resize(static_cast<size_t>(utf16Len));
        utf16 = heapUtf16.data();
      }
      env->GetStringRegion(value, 0, utf16Len, utf16);
      out.reserve(static_cast<size_t>(utf16Len) * 3);
      for (jsize i = 0; i < utf16Len;) {
        const uint32_t c = utf16[i++];
        if (c < 0x80u) {
          out.push_back(static_cast<char>(c));
        } else if (c < 0x800u) {
          out.push_back(static_cast<char>(0xC0u | (c >> 6)));
          out.push_back(static_cast<char>(0x80u | (c & 0x3Fu)));
        } else if (c >= 0xD800u && c <= 0xDBFFu) {
          if (i < utf16Len && utf16[i] >= 0xDC00u && utf16[i] <= 0xDFFFu) {
            const uint32_t c2 = utf16[i++];
            const uint32_t cp = 0x10000u + (((c - 0xD800u) << 10) | (c2 - 0xDC00u));
            out.push_back(static_cast<char>(0xF0u | (cp >> 18)));
            out.push_back(static_cast<char>(0x80u | ((cp >> 12) & 0x3Fu)));
            out.push_back(static_cast<char>(0x80u | ((cp >> 6) & 0x3Fu)));
            out.push_back(static_cast<char>(0x80u | (cp & 0x3Fu)));
          } else {
            out.append("\xEF\xBF\xBD", 3);
          }
        } else if (c >= 0xDC00u && c <= 0xDFFFu) {
          out.append("\xEF\xBF\xBD", 3);
        } else {
          out.push_back(static_cast<char>(0xE0u | (c >> 12)));
          out.push_back(static_cast<char>(0x80u | ((c >> 6) & 0x3Fu)));
          out.push_back(static_cast<char>(0x80u | (c & 0x3Fu)));
        }
      }
    }

    std::string toString(JNIEnv* env, jstring value) {
      std::string out;
      utf8FromJString(env, value, out);
      return out;
    }

    std::vector<uint8_t> fieldBytes(JNIEnv* env, jbyteArray array) {
      if (array == nullptr) return {};
      std::vector<uint8_t> bytes(env->GetArrayLength(array));
      if (!bytes.empty()) {
        env->GetByteArrayRegion(array, 0, bytes.size(), reinterpret_cast<jbyte*>(bytes.data()));
      }
      return bytes;
    }

    /**
     * If a Kotlin exception is pending: clears it and describes it the way Expo describes it to
     * JavaScript (`ThrowableHelper.describe`: code, message, stack).
     */
    bool takeException(JNIEnv* env, std::string& code, std::string& message, std::vector<uint8_t>& fields) {
      if (!env->ExceptionCheck()) [[likely]] {
        return false;
      }
      jthrowable throwable = env->ExceptionOccurred();
      env->ExceptionClear();
      auto description = static_cast<jobjectArray>(
        env->CallStaticObjectMethod(gClasses.throwableHelper, gClasses.describe, throwable)
      );
      if (env->ExceptionCheck() || description == nullptr) {
        env->ExceptionClear();
        code = "ERR_REXC_UNKNOWN";
        message = "a Kotlin exception could not be described";
      } else {
        auto jcode = static_cast<jstring>(env->GetObjectArrayElement(description, 0));
        auto jmessage = static_cast<jstring>(env->GetObjectArrayElement(description, 1));
        code = toString(env, jcode);
        message = toString(env, jmessage);
        env->DeleteLocalRef(jcode);
        env->DeleteLocalRef(jmessage);
        env->DeleteLocalRef(description);
      }
      auto payload = static_cast<jbyteArray>(env->CallStaticObjectMethod(gClasses.calls, gClasses.errorFields, throwable));
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
      } else if (payload != nullptr) {
        fields = fieldBytes(env, payload);
        env->DeleteLocalRef(payload);
      }
      env->DeleteLocalRef(throwable);
      return true;
    }

    bool takeException(JNIEnv* env, rexc_error** error) {
      std::string code;
      std::string message;
      std::vector<uint8_t> fields;
      if (!takeException(env, code, message, fields)) {
        return false;
      }
      setError(error, code, message);
      if (error != nullptr && !fields.empty()) {
        (*error)->fields = static_cast<uint8_t*>(std::malloc(fields.size()));
        if ((*error)->fields != nullptr) {
          std::memcpy((*error)->fields, fields.data(), fields.size());
          (*error)->fields_len = fields.size();
        }
      }
      return true;
    }

    /** Pops a JNI local frame on scope exit: Rust threads have no Java frame to free locals for them. */
    struct LocalFrame {
      JNIEnv* env;
      bool pushed;
      explicit LocalFrame(JNIEnv* env, jint capacity = 16)
        : env(env), pushed(env->PushLocalFrame(capacity) == JNI_OK) {}
      ~LocalFrame() {
        if (pushed) {
          env->PopLocalFrame(nullptr);
        }
      }
    };
  } // namespace
} // namespace rexc::android

using namespace rexc::android;

namespace rexc::android {
  /**
   * A Rust closure handed to a function-typed parameter. Rust's handle (rexc_closure) and every Kotlin
   * RustFunction (ClosureRef) share it; drop(ctx) runs when the last of them lets go. Revoking does
   * not free it: a call already running keeps using ctx, later calls fail.
   */
  struct Closure {
    void* ctx;
    rexc_closure_fn call;
    rexc_drop_fn drop;
    // The primitive path (closure_new_slots), or null for a closure made by closure_new.
    rexc_closure_slots_fn callSlots = nullptr;
    // An async closure (async_closure_new) has these instead of call.
    rexc_async_closure_fn start = nullptr;
    rexc_cancel_fn cancelCall = nullptr;
    std::atomic<bool> revoked{false};

    Closure(void* ctx, rexc_closure_fn call, rexc_drop_fn drop) : ctx(ctx), call(call), drop(drop) {}
    Closure(void* ctx, rexc_async_closure_fn start, rexc_cancel_fn cancel, rexc_drop_fn drop)
      : ctx(ctx), call(nullptr), drop(drop), start(start), cancelCall(cancel) {}
    ~Closure() {
      if (drop != nullptr) {
        drop(ctx);
      }
    }
  };

  /** What a Kotlin RustFunction points at: kolibri's cleaner deletes it when the object is collected. */
  struct ClosureRef final : expo::kolibri::JNativeObject {
    explicit ClosureRef(std::shared_ptr<Closure> closure) : closure(std::move(closure)) {}
    std::shared_ptr<Closure> closure;
  };
} // namespace rexc::android

struct rexc_closure {
  std::shared_ptr<rexc::android::Closure> closure;
};

// The versioning rule in rexc_android.h: every entry keeps its index; new ones are appended.
#define REXC_PIN(entry, index) static_assert(offsetof(rexc_api, entry) == 2 * sizeof(uint32_t) + (index) * sizeof(void*), "rexc_api." #entry " moved: entries are append-only (see rexc_android.h)")
REXC_PIN(module_bind, 0);
REXC_PIN(module_release, 1);
REXC_PIN(function_bind, 2);
REXC_PIN(getter_bind, 3);
REXC_PIN(setter_bind, 4);
REXC_PIN(buffer, 5);
REXC_PIN(call, 6);
REXC_PIN(call_async, 7);
REXC_PIN(cancel, 8);
REXC_PIN(subscribe, 9);
REXC_PIN(unsubscribe, 10);
REXC_PIN(string_free, 11);
REXC_PIN(error_free, 12);
REXC_PIN(is_library_loaded, 13);
REXC_PIN(closure_new, 14);
REXC_PIN(closure_release, 15);
REXC_PIN(error_new, 16);
REXC_PIN(overflow_arguments, 17);
REXC_PIN(current_env, 18);
REXC_PIN(call_on, 19);
REXC_PIN(async_closure_new, 20);
REXC_PIN(closure_settle, 21);
REXC_PIN(buffers, 22);
REXC_PIN(current_host, 23);
REXC_PIN(activity_subscribe, 24);
REXC_PIN(activity_unsubscribe, 25);
REXC_PIN(ref_new, 26);
REXC_PIN(ref_delete, 27);
REXC_PIN(closure_new_slots, 28);
REXC_PIN(result_release, 29);
static_assert(sizeof(rexc_api) == 2 * sizeof(uint32_t) + 30 * sizeof(void*), "rexc_api grew: pin the new entries above");
#undef REXC_PIN

struct rexc_function {
  // Hot fields packed into the first 32 bytes (1 cache line) for callOn/callAsync:
  jclass clazz;
  jobject instance;
  jmethodID method;
  char result;
  bool async;
  uint8_t hasSpecialSlots;
  uint8_t hasBufferSlots;
  int slots;
  // Cold metadata & rare slot tables:
  rexc_module* module;
  std::string name;
  std::string shape;
  // The slots that carry a Rust closure (`f`): converted to a RustFunction for the call.
  std::vector<int> closureSlots;
  // The slots that carry bytes (`B`): a rexc_bytes copied into a byte[] for the call.
  // Array slots (`B` byte[], `N` int[], `G` long[], `R` float[], `U` double[], `O` boolean[], `H` short[], `C` char[])
  // and their codes: Rust passes a rexc_bytes (data, element count), the core copies it into a JVM array.
  std::vector<std::pair<int, char>> arraySlots;
  // The slots that carry a Rexc buffer (`X`): a global reference, checked open before the call.
  std::vector<int> bufferSlots;
  // The slots that carry a platform object (`P`): Rust's reference to it, wrapped in a RexcSharedRef for the call.
  std::vector<int> refSlots;
  // The slots that carry a String (`S`): a rexc_bytes UTF-8 slice converted to a jstring (or null for None).
  std::vector<int> stringSlots;
};

struct rexc_module {
  Host* host;
  std::string name;
  jobject binding;   // global
  jobject instance;  // global
  jclass clazz;      // global (class of instance, for CallNonvirtual*MethodA)
  std::mutex lock;
  std::vector<std::unique_ptr<rexc_function>> functions;
};

namespace rexc::android {
  namespace {
    // --- Async calls -----------------------------------------------------------------------------

    struct Pending {
      rexc_complete_fn complete;
      rexc_drop_fn drop;
      void* ctx;
    };

    std::mutex gPendingLock;
    std::unordered_map<int64_t, Pending> gPending;
    std::atomic<int64_t> gNextCallId{1};

    bool takePending(int64_t id, Pending& out) {
      std::lock_guard lock(gPendingLock);
      auto it = gPending.find(id);
      if (it == gPending.end()) {
        return false;
      }
      out = it->second;
      gPending.erase(it);
      return true;
    }

    // --- Subscriptions ---------------------------------------------------------------------------

    struct Subscription {
      rexc_event_fn onEvent = nullptr;
      rexc_drop_fn drop = nullptr;
      void* ctx = nullptr;

      Subscription(rexc_event_fn onEvent, rexc_drop_fn drop, void* ctx) : onEvent(onEvent), drop(drop), ctx(ctx) {}
      Subscription(const Subscription&) = delete;
      Subscription& operator=(const Subscription&) = delete;

      ~Subscription() {
        if (drop != nullptr) {
          drop(ctx);
        }
      }
    };

    std::mutex gSubscriptionLock;
    std::unordered_map<int64_t, std::shared_ptr<Subscription>> gSubscriptions;
    std::atomic<int64_t> gNextSubscriptionId{1};

    // --- Members ---------------------------------------------------------------------------------

    /** Parses a shape (see RexcMember): async flag, slot count, result code. False if Rust can't call it. */
    bool parseShape(const std::string& shape, bool& async, int& slots, char& result, std::vector<int>& closureSlots, std::vector<std::pair<int, char>>& arraySlots, std::vector<int>& bufferSlots, std::vector<int>& refSlots, std::vector<int>& stringSlots) {
      size_t i = 0;
      async = !shape.empty() && shape[0] == 'a';
      if (async) {
        i++;
      }
      if (i >= shape.size() || shape[i] != '(') {
        return false;
      }
      i++;
      slots = 0;
      bool buffered = false;
      for (; i < shape.size() && shape[i] != ')'; i++) {
        switch (shape[i]) {
          case 'Z': case 'I': case 'J': case 'F': case 'D':
            slots++;
            break;
          case 'b':
            buffered = true;
            break;
          case 'f':
            closureSlots.push_back(slots);
            slots++;
            break;
          case 'B': case 'N': case 'G': case 'R': case 'U': case 'O':
            arraySlots.emplace_back(slots, shape[i]);
            slots++;
            break;
          case 'X':  // a Rexc buffer: Rust passes its global reference
            bufferSlots.push_back(slots);
            slots++;
            break;
          case 'P':  // a platform object: Rust passes its reference to the object, or null
            refSlots.push_back(slots);
            slots++;
            break;
          case 'S':  // a String: Rust passes a rexc_bytes UTF-8 slice, or null for None
            stringSlots.push_back(slots);
            slots++;
            break;
          default:
            return false;  // 'L' slot objects: not callable from Rust yet.
        }
      }
      if (i + 2 != shape.size()) {
        return false;
      }
      result = shape[i + 1];
      if (buffered) {
        slots++;
      }
      // The compiler plugin allows 8 arguments, so 9 slots with the payload length; an async call adds its handle.
      // A wider shape would overrun the call's slot array: refused at bind, never called.
      if (slots >= kMaxSlots) {
        return false;
      }
      return result != 'L';
    }

    const rexc_function* bindMember(
      rexc_module* module,
      jmethodID lookup,
      const char* name,
      const char* signature,
      rexc_error** error
    ) {
      JNIEnv* env = expo::kolibri::getEnv();
      LocalFrame frame(env);
      if (!frame.pushed) {
        takeException(env, error);
        return nullptr;
      }
      jstring jname = newJStringFromCStr(env, name);
      jstring jsig = env->ExceptionCheck() ? nullptr : newJStringFromCStr(env, signature);
      if (takeException(env, error)) {
        return nullptr;
      }
      // Kotlin looks the member up and checks `signature` (`shape#fingerprint`) against it, throwing a
      // coded RexcBindException that names the member on any drift.
      jobject member = env->CallObjectMethod(module->binding, lookup, jname, jsig);
      if (takeException(env, error)) {
        return nullptr;
      }
      const std::string shape = toString(env, static_cast<jstring>(env->GetObjectField(member, gClasses.memberShape)));

      auto function = std::make_unique<rexc_function>();
      function->clazz = module->clazz;
      function->instance = module->instance;
      function->module = module;
      function->name = name;
      function->shape = shape;
      if (!parseShape(shape, function->async, function->slots, function->result, function->closureSlots, function->arraySlots, function->bufferSlots, function->refSlots, function->stringSlots)) {
        setError(error, "ERR_REXC_UNSUPPORTED_SHAPE", module->name + "." + name + " has the shape " + shape + ", which Rust cannot call yet");
        return nullptr;
      }
      function->hasSpecialSlots = (!function->closureSlots.empty() || !function->arraySlots.empty() || !function->refSlots.empty() || !function->stringSlots.empty()) ? 1 : 0;
      function->hasBufferSlots = !function->bufferSlots.empty() ? 1 : 0;
      // The method by the JVM name and descriptor the compiler plugin stamped: no reflection.
      const std::string methodName = toString(env, static_cast<jstring>(env->GetObjectField(member, gClasses.memberMethodName)));
      const std::string descriptor = toString(env, static_cast<jstring>(env->GetObjectField(member, gClasses.memberDescriptor)));
      function->method = env->GetMethodID(module->clazz, methodName.c_str(), descriptor.c_str());
      if (function->method == nullptr) {
        env->ExceptionClear();
        setError(error, "ERR_REXC_NO_MEMBER", module->name + "." + name + ": no method " + methodName + descriptor);
        return nullptr;
      }
      std::lock_guard lock(module->lock);
      module->functions.push_back(std::move(function));
      return module->functions.back().get();
    }

    // --- The table ----------------------------------------------------------------------------

    rexc_module* moduleBind(void* host, const char* name, rexc_error** error) {
      auto* nativeHost = static_cast<Host*>(host);
      JNIEnv* env = expo::kolibri::getEnv();
      LocalFrame frame(env);
      if (!frame.pushed) {
        takeException(env, error);
        return nullptr;
      }
      jstring jname = newJStringFromCStr(env, name);
      if (takeException(env, error)) {
        return nullptr;
      }
      jobject binding = env->CallObjectMethod(nativeHost->object, gClasses.hostBind, jname);
      if (takeException(env, error)) {
        return nullptr;
      }
      if (binding == nullptr) {
        setError(error, "ERR_REXC_NO_MODULE", std::string("no module named '") + name + "' is registered");
        return nullptr;
      }
      auto* module = new rexc_module();
      module->host = nativeHost;
      module->name = name;
      module->binding = env->NewGlobalRef(binding);
      jobject localInstance = env->GetObjectField(binding, gClasses.bindingInstance);
      module->instance = env->NewGlobalRef(localInstance);
      module->clazz = static_cast<jclass>(env->NewGlobalRef(env->GetObjectClass(localInstance)));
      return module;
    }

    void moduleRelease(rexc_module* module) {
      if (module == nullptr) {
        return;
      }
      JNIEnv* env = expo::kolibri::getEnv();
      env->DeleteGlobalRef(module->binding);
      env->DeleteGlobalRef(module->instance);
      env->DeleteGlobalRef(module->clazz);
      delete module;
    }

    const rexc_function* functionBind(rexc_module* module, const char* name, const char* signature, rexc_error** error) {
      return bindMember(module, gClasses.bindingFunction, name, signature, error);
    }

    const rexc_function* getterBind(rexc_module* module, const char* name, const char* signature, rexc_error** error) {
      return bindMember(module, gClasses.bindingGetter, name, signature, error);
    }

    const rexc_function* setterBind(rexc_module* module, const char* name, const char* signature, rexc_error** error) {
      return bindMember(module, gClasses.bindingSetter, name, signature, error);
    }

    uint8_t* buffer(size_t* capacity) {
      if (capacity != nullptr) {
        *capacity = expo::kolibri::binary::kBufferCapacity;
      }
      return expo::kolibri::binary::BinaryBuffer::shared().data();
    }

    /**
     * A Kotlin RustFunction for a closure Rust passed in a function slot: what the trampoline's
     * FunctionConverter turns into the lambda the parameter declares (a local reference).
     */
    /** A byte[] holding a copy of the bytes Rust passed in a `B` slot (a local reference). */
    /** A JVM primitive array of the slot's [code] from Rust's elements (`len` counts elements). */
    jobject newArray(JNIEnv* env, const rexc_bytes* elements, char code) {
      if (elements == nullptr) {
        return nullptr;
      }
      const auto n = static_cast<jsize>(elements->len);
#define REXC_ARRAY(New, Set, T) { auto a = env->New(n); if (a != nullptr && n > 0) env->Set(a, 0, n, reinterpret_cast<const T*>(elements->data)); return a; }
      switch (code) {
        case 'B': REXC_ARRAY(NewByteArray, SetByteArrayRegion, jbyte)
        case 'N': REXC_ARRAY(NewIntArray, SetIntArrayRegion, jint)
        case 'G': REXC_ARRAY(NewLongArray, SetLongArrayRegion, jlong)
        case 'R': REXC_ARRAY(NewFloatArray, SetFloatArrayRegion, jfloat)
        case 'U': REXC_ARRAY(NewDoubleArray, SetDoubleArrayRegion, jdouble)
        case 'O': REXC_ARRAY(NewBooleanArray, SetBooleanArrayRegion, jboolean)
        default: return nullptr;
      }
#undef REXC_ARRAY
    }

    /** What a thread's scratch memory may keep between calls (Rust's Writer::with_tls_scratch keeps as much). */
    constexpr size_t kKeptScratch = 64 * 1024;

    /**
     * What this thread's last result points into when that is not its binary buffer. Rust reads a result before it
     * makes another call on the thread, and calls result_release once it has read a large one, so a thread keeps at
     * most kKeptScratch bytes of each between calls.
     */
    struct ResultMemory {
      // Global: the direct buffer of a result over 256 KiB. Deleted by result_release; one that Rust built before
      // that entry never releases stays until the thread's next, and is not freed at thread exit (JNI may be
      // detached by then).
      jobject overflow = nullptr;
      std::string text;            // a String result, in UTF-8
      std::vector<uint8_t> bytes;  // a ByteArray result

      void release(JNIEnv* env) {
        if (overflow != nullptr) {
          env->DeleteGlobalRef(overflow);
          overflow = nullptr;
        }
        if (text.capacity() > kKeptScratch) {
          std::string().swap(text);
        }
        if (bytes.capacity() > kKeptScratch) {
          std::vector<uint8_t>().swap(bytes);
        }
      }
    };

    ResultMemory& resultMemory() {
      thread_local ResultMemory memory;
      return memory;
    }

    void resultRelease() {
      resultMemory().release(expo::kolibri::getEnv());
    }

    /**
     * A thread's scratch vector for one use, with room for [size] elements: taken out of [kept] for as long as this
     * lives, so a nested use on the same thread takes its own instead of resizing this one, and put back unless it is
     * too large to keep.
     */
    template <typename T>
    struct Scratch {
      std::vector<T>& kept;
      std::vector<T> own;

      Scratch(std::vector<T>& kept, size_t size) : kept(kept), own(std::move(kept)) {
        kept.clear();
        own.resize(size);
      }
      Scratch(const Scratch&) = delete;
      Scratch& operator=(const Scratch&) = delete;
      ~Scratch() {
        if (own.capacity() * sizeof(T) <= kKeptScratch) {
          kept = std::move(own);
        }
      }
    };

    /**
     * A buffered result over the buffer's capacity: the trampoline took Expo's overflow route
     * (returned -1 and kept the value), and Kotlin re-encodes it into a direct buffer big enough.
     */
    bool overflowResult(JNIEnv* env, const rexc_function* function, rexc_result* out, rexc_error** error) {
      jstring name = newJStringFromUtf8Bytes(
        env, reinterpret_cast<const uint8_t*>(function->name.data()), function->name.size()
      );
      if (takeException(env, error)) {
        return false;
      }
      jobject buffer = env->CallObjectMethod(function->module->binding, gClasses.bindingOverflowResult, name);
      env->DeleteLocalRef(name);
      if (takeException(env, error)) {
        return false;
      }
      if (buffer == nullptr) {
        setError(error, "ERR_REXC_OVERFLOW", "overflowResult returned null");
        return false;
      }
      const auto* data = static_cast<const uint8_t*>(env->GetDirectBufferAddress(buffer));
      const jint len = env->CallIntMethod(buffer, gClasses.bufferPosition);
      if (takeException(env, error)) {
        env->DeleteLocalRef(buffer);
        return false;
      }
      if (data == nullptr && len > 0) {
        env->DeleteLocalRef(buffer);
        setError(error, "ERR_REXC_OVERFLOW", "overflowResult returned a non-direct ByteBuffer");
        return false;
      }
      ResultMemory& memory = resultMemory();
      memory.release(env);
      memory.overflow = env->NewGlobalRef(buffer);
      out->data = data;
      out->len = len;
      env->DeleteLocalRef(buffer);
      return !takeException(env, error);
    }

    int32_t overflowArguments(const rexc_function* function, const uint8_t* data, int64_t len, rexc_error** error) {
      JNIEnv* env = expo::kolibri::getEnv();
      LocalFrame frame(env);
      if (!frame.pushed) {
        takeException(env, error);
        return -1;
      }
      jobject buffer = env->CallObjectMethod(function->module->binding, gClasses.bindingOverflowBuffer, static_cast<jint>(len));
      if (takeException(env, error)) {
        return -1;
      }
      if (buffer == nullptr) {
        setError(error, "ERR_REXC_OVERFLOW", "overflowBuffer returned null");
        return -1;
      }
      void* dst = env->GetDirectBufferAddress(buffer);
      if (dst == nullptr && len > 0) {
        setError(error, "ERR_REXC_OVERFLOW", "overflowBuffer returned a non-direct ByteBuffer");
        return -1;
      }
      if (len > 0) {
        std::memcpy(dst, data, static_cast<size_t>(len));
      }
      jstring jname = newJStringFromUtf8Bytes(
        env, reinterpret_cast<const uint8_t*>(function->name.data()), function->name.size()
      );
      jstring jshape = env->ExceptionCheck() ? nullptr : newJStringFromUtf8Bytes(
        env, reinterpret_cast<const uint8_t*>(function->shape.data()), function->shape.size()
      );
      if (takeException(env, error)) {
        return -1;
      }
      env->CallVoidMethod(
        function->module->binding, gClasses.bindingOverflowArguments,
        jname, jshape, buffer
      );
      return takeException(env, error) ? -1 : 0;
    }

    jobject newRustFunction(JNIEnv* env, const rexc_closure* closure) {
      if (closure == nullptr) {
        return nullptr;
      }
      auto* ref = new ClosureRef(closure->closure);
      jobject object = env->NewObject(gClasses.rustFunction, gClasses.rustFunctionInit, reinterpret_cast<jlong>(ref));
      if (object == nullptr) {
        delete ref;
      }
      return object;
    }

    /** A RexcSharedRef carrying the object Rust passed in a `P` slot (a local reference), or null for null. */
    jobject newSharedRef(JNIEnv* env, jobject object) {
      if (object == nullptr) {
        return nullptr;
      }
      return env->NewObject(gClasses.rexcSharedRef, gClasses.rexcSharedRefInit, object);
    }

    /** A jstring from the UTF-8 slice Rust passed in an `S` slot, or null for None. */
    jstring newStringFromUtf8(JNIEnv* env, const rexc_bytes* utf8) {
      if (utf8 == nullptr) {
        return nullptr;
      }
      return newJStringFromUtf8Bytes(env, utf8->data, static_cast<size_t>(utf8->len));
    }

    /** The slots of one call with each special slot converted to its JNI object; frees locals after. */
    struct ClosureArgs {
      JNIEnv* env;
      const rexc_function* function;
      jvalue values[kMaxSlots + 1];
      bool ok = true;

      ClosureArgs(JNIEnv* env, const rexc_function* function, const rexc_jvalue* slots) : env(env), function(function) {
        std::memcpy(values, slots, sizeof(jvalue) * static_cast<size_t>(function->slots));
        // Clear special slots first so an early abort on JNI exception never passes raw C pointers or
        // Rust's global refs to DeleteLocalRef in ~ClosureArgs().
        for (const int index: function->closureSlots) values[index].l = nullptr;
        for (const auto& [index, _]: function->arraySlots) values[index].l = nullptr;
        for (const int index: function->refSlots) values[index].l = nullptr;
        for (const int index: function->stringSlots) values[index].l = nullptr;

        for (const int index: function->closureSlots) {
          values[index].l = newRustFunction(env, static_cast<const rexc_closure*>(slots[index].l));
          if (env->ExceptionCheck()) [[unlikely]] { ok = false; return; }
        }
        for (const auto& [index, code]: function->arraySlots) {
          values[index].l = newArray(env, static_cast<const rexc_bytes*>(slots[index].l), code);
          if (env->ExceptionCheck()) [[unlikely]] { ok = false; return; }
        }
        for (const int index: function->refSlots) {
          values[index].l = newSharedRef(env, static_cast<jobject>(slots[index].l));
          if (env->ExceptionCheck()) [[unlikely]] { ok = false; return; }
        }
        for (const int index: function->stringSlots) {
          values[index].l = newStringFromUtf8(env, static_cast<const rexc_bytes*>(slots[index].l));
          if (env->ExceptionCheck()) [[unlikely]] { ok = false; return; }
        }
      }
      ~ClosureArgs() {
        for (const int index: function->closureSlots) {
          if (values[index].l != nullptr) {
            env->DeleteLocalRef(values[index].l);
          }
        }
        for (const auto& slot: function->arraySlots) {
          if (values[slot.first].l != nullptr) {
            env->DeleteLocalRef(values[slot.first].l);
          }
        }
        for (const int index: function->refSlots) {
          if (values[index].l != nullptr) {
            env->DeleteLocalRef(values[index].l);
          }
        }
        for (const int index: function->stringSlots) {
          if (values[index].l != nullptr) {
            env->DeleteLocalRef(values[index].l);
          }
        }
      }
    };

    int32_t callOn(void* envPointer, const rexc_function* function, const rexc_jvalue* slots, rexc_result* out, rexc_error** error) {
      JNIEnv* env = static_cast<JNIEnv*>(envPointer);
      // Rexc buffers: a closed buffer is never handed over (DESIGN.md, "Buffers").
      if (function->hasBufferSlots) [[unlikely]] {
        for (const int slot : function->bufferSlots) {
          if (buffers::isClosed(env, static_cast<jobject>(slots[slot].l))) {
            setError(error, "ERR_REXC_BUFFER_CLOSED", "the buffer passed to " + function->name + " is closed");
            return -1;
          }
        }
      }
      const auto* args = reinterpret_cast<const jvalue*>(slots);
      std::optional<ClosureArgs> closures;
      if (function->hasSpecialSlots) [[unlikely]] {
        closures.emplace(env, function, slots);
        if (!closures->ok) [[unlikely]] {
          takeException(env, error);
          return -1;
        }
        args = closures->values;
      }
      jobject receiver = function->instance;
      jclass clazz = function->clazz;
      jmethodID method = function->method;
      out->is_null = 0;
      out->data = nullptr;
      out->len = 0;

      switch (function->result) {
        case 'V':
          env->CallNonvirtualVoidMethodA(receiver, clazz, method, args);
          break;
        case 'Z':
          out->value.z = env->CallNonvirtualBooleanMethodA(receiver, clazz, method, args);
          break;
        case 'I':
          out->value.i = env->CallNonvirtualIntMethodA(receiver, clazz, method, args);
          break;
        case 'J':
          out->value.j = env->CallNonvirtualLongMethodA(receiver, clazz, method, args);
          break;
        case 'F':
          out->value.f = env->CallNonvirtualFloatMethodA(receiver, clazz, method, args);
          break;
        case 'D':
          out->value.d = env->CallNonvirtualDoubleMethodA(receiver, clazz, method, args);
          break;
        case 'b': {
          const jint written = env->CallNonvirtualIntMethodA(receiver, clazz, method, args);
          if (env->ExceptionCheck()) [[unlikely]] {
            break;
          }
          if (written < 0) [[unlikely]] {
            // Expo's OVERFLOW_RESULT: the value did not fit the 256 KiB buffer.
            if (!overflowResult(env, function, out, error)) {
              return -1;
            }
            break;
          }
          out->data = expo::kolibri::binary::BinaryBuffer::shared().data();
          out->len = written;
          break;
        }
        case 'S': {
          auto result = static_cast<jstring>(env->CallNonvirtualObjectMethodA(receiver, clazz, method, args));
          if (result == nullptr) {
            if (!env->ExceptionCheck()) [[likely]] {
              out->is_null = 1;
            }
            break;
          }
          std::string& text = resultMemory().text;
          utf8FromJString(env, result, text);
          env->DeleteLocalRef(result);
          out->data = reinterpret_cast<const uint8_t*>(text.data());
          out->len = static_cast<int64_t>(text.size());
          break;
        }
        case 'B': {
          auto result = static_cast<jbyteArray>(env->CallNonvirtualObjectMethodA(receiver, clazz, method, args));
          if (result == nullptr) {
            if (!env->ExceptionCheck()) [[likely]] {
              out->is_null = 1;
            }
            break;
          }
          std::vector<uint8_t>& bytes = resultMemory().bytes;
          bytes.resize(static_cast<size_t>(env->GetArrayLength(result)));
          env->GetByteArrayRegion(result, 0, static_cast<jsize>(bytes.size()), reinterpret_cast<jbyte*>(bytes.data()));
          env->DeleteLocalRef(result);
          out->data = bytes.data();
          out->len = static_cast<int64_t>(bytes.size());
          break;
        }
        case 'P': {  // a platform object: Rust owns a new global reference to the object the SharedRef carries
          jobject result = env->CallNonvirtualObjectMethodA(receiver, clazz, method, args);
          if (result == nullptr) {
            if (!env->ExceptionCheck()) [[likely]] {
              out->is_null = 1;
            }
            break;
          }
          jobject object = env->CallObjectMethod(result, gClasses.sharedRefGet);
          env->DeleteLocalRef(result);
          if (env->ExceptionCheck()) [[unlikely]] {
            break;
          }
          out->value.l = env->NewGlobalRef(object);
          env->DeleteLocalRef(object);
          break;
        }
        case 'X': {  // a Rexc buffer: Rust takes an owning global reference and the memory's address
          jobject result = env->CallNonvirtualObjectMethodA(receiver, clazz, method, args);
          if (result == nullptr) {
            if (!env->ExceptionCheck()) [[likely]] {
              out->is_null = 1;
            }
            break;
          }
          rexc_buffer_ref ref;
          const int32_t status = buffers::adoptOn(env, result, &ref, error);
          env->DeleteLocalRef(result);
          if (status != 0) {
            return -1;
          }
          out->value.l = ref.ref;
          out->data = ref.data;
          out->len = ref.len;
          break;
        }
        default:
          setError(error, "ERR_REXC_UNSUPPORTED_SHAPE", function->shape);
          return -1;
      }
      return takeException(env, error) ? -1 : 0;
    }

    int32_t call(const rexc_function* function, const rexc_jvalue* slots, rexc_result* out, rexc_error** error) {
      return callOn(expo::kolibri::getEnv(), function, slots, out, error);
    }

    void* currentEnv() {
      return expo::kolibri::getEnv();
    }

    int64_t callAsync(
      const rexc_function* function,
      const rexc_jvalue* slots,
      rexc_complete_fn complete,
      rexc_drop_fn drop,
      void* ctx,
      rexc_error** error
    ) {
      if (!function->async) {
        setError(error, "ERR_REXC_NOT_ASYNC", function->name + " is not async");
        return 0;
      }
      JNIEnv* env = expo::kolibri::getEnv();
      // Rexc buffers: a closed buffer is never handed over, on the async path as on the sync one.
      for (const int slot : function->bufferSlots) {
        if (buffers::isClosed(env, static_cast<jobject>(slots[slot].l))) {
          setError(error, "ERR_REXC_BUFFER_CLOSED", "the buffer passed to " + function->name + " is closed");
          return 0;
        }
      }
      LocalFrame frame(env);
      if (!frame.pushed) {
        takeException(env, error);
        return 0;
      }
      ClosureArgs closureArgs(env, function, slots);
      if (!closureArgs.ok) {
        takeException(env, error);
        return 0;
      }
      const int64_t id = gNextCallId.fetch_add(1);
      {
        std::lock_guard lock(gPendingLock);
        gPending.emplace(id, Pending{complete, drop, ctx});
      }

      jobject handle = env->CallStaticObjectMethod(gClasses.calls, gClasses.callsHandle, static_cast<jlong>(id));
      if (env->ExceptionCheck()) {
        Pending unused{};
        takePending(id, unused);
        takeException(env, error);
        return 0;
      }

      closureArgs.values[function->slots].l = handle;
      env->CallNonvirtualVoidMethodA(function->instance, function->clazz, function->method, closureArgs.values);

      std::string code;
      std::string message;
      std::vector<uint8_t> fields;
      if (takeException(env, code, message, fields)) {
        // The trampoline threw before a coroutine took over (an argument that did not decode):
        // settle the call with that error, as JavaScript's promise would be rejected.
        env->CallStaticVoidMethod(gClasses.calls, gClasses.callsForget, static_cast<jlong>(id));
        env->ExceptionClear();
        Pending pending{};
        if (takePending(id, pending)) {
          pending.complete(pending.ctx, 0, fields.data(), fields.size(), code.c_str(), message.c_str());
        }
      }
      return id;
    }

    void cancel(int64_t id) {
      Pending pending{};
      if (!takePending(id, pending)) {
        return;
      }
      if (pending.drop != nullptr) {
        pending.drop(pending.ctx);
      }
      JNIEnv* env = expo::kolibri::getEnv();
      env->CallStaticVoidMethod(gClasses.calls, gClasses.callsCancel, static_cast<jlong>(id));
      env->ExceptionClear();
    }

    int64_t subscribe(rexc_module* module, const char* event, const char* signature, rexc_event_fn onEvent, rexc_drop_fn drop, void* ctx, rexc_error** error) {
      JNIEnv* env = expo::kolibri::getEnv();
      LocalFrame frame(env);
      if (!frame.pushed) {
        takeException(env, error);
        return 0;
      }
      jstring jevent = newJStringFromCStr(env, event);
      jstring jsig = env->ExceptionCheck() ? nullptr : newJStringFromCStr(env, signature);
      if (takeException(env, error)) {
        return 0;
      }
      const int64_t id = gNextSubscriptionId.fetch_add(1);
      {
        std::lock_guard lock(gSubscriptionLock);
        gSubscriptions.emplace(id, std::make_shared<Subscription>(onEvent, drop, ctx));
      }
      const jboolean found = env->CallBooleanMethod(module->binding, gClasses.bindingSubscribe, jevent, jsig, static_cast<jlong>(id));
      const bool failed = takeException(env, error);
      if (failed || !found) {
        std::shared_ptr<Subscription> removed;
        {
          std::lock_guard lock(gSubscriptionLock);
          auto it = gSubscriptions.find(id);
          removed = std::move(it->second);
          gSubscriptions.erase(it);
        }
        removed->drop = nullptr;  // The caller keeps ctx when subscribing fails.
        if (!failed) {
          setError(error, "ERR_REXC_NO_EVENT", std::string("module '") + module->name + "' has no event '" + event + "'");
        }
        return 0;
      }
      return id;
    }

    void unsubscribe(rexc_module* module, int64_t id) {
      // Null once the host is closed: it let go of every subscription then, and only the entry below is left.
      if (module->host->object != nullptr) {
        JNIEnv* env = expo::kolibri::getEnv();
        env->CallVoidMethod(module->host->object, gClasses.hostUnsubscribe, static_cast<jlong>(id));
        env->ExceptionClear();
      }
      std::shared_ptr<Subscription> removed;
      {
        std::lock_guard lock(gSubscriptionLock);
        auto it = gSubscriptions.find(id);
        if (it != gSubscriptions.end()) {
          removed = std::move(it->second);
          gSubscriptions.erase(it);
        }
      }
      // `removed` goes out of scope here; drop(ctx) runs now or after an in-flight emit.
    }

    void stringFree(char* string) {
      std::free(string);
    }

    void errorFree(rexc_error* error) {
      if (error == nullptr) {
        return;
      }
      std::free(error->code);
      std::free(error->message);
      std::free(error->fields);
      std::free(error);
    }

    // Whether the file name in `path` contains `name`: not the directories, which can carry any name (a checkout
    // under `expo-modules-v2-android/` holds librexc-core too).
    bool fileNameContains(const char* path, const char* name) {
      const char* slash = std::strrchr(path, '/');
      return std::strstr(slash != nullptr ? slash + 1 : path, name) != nullptr;
    }

    int32_t isLibraryLoaded(const char* name) {
#if defined(__APPLE__)
      const uint32_t count = _dyld_image_count();
      for (uint32_t i = 0; i < count; i++) {
        const char* image = _dyld_get_image_name(i);
        if (image != nullptr && fileNameContains(image, name)) {
          return 1;
        }
      }
      return 0;
#else
      struct Search {
        const char* name;
        bool found;
      } search{name, false};
      dl_iterate_phdr(
        [](dl_phdr_info* info, size_t, void* data) -> int {
          auto* s = static_cast<Search*>(data);
          if (info->dlpi_name != nullptr && fileNameContains(info->dlpi_name, s->name)) {
            s->found = true;
            return 1;
          }
          return 0;
        },
        &search
      );
      return search.found ? 1 : 0;
#endif
    }

    // --- Closures --------------------------------------------------------------------------------

    rexc_closure* closureNew(void* ctx, rexc_closure_fn call, rexc_drop_fn drop) {
      return new rexc_closure{std::make_shared<Closure>(ctx, call, drop)};
    }

    rexc_closure* closureNewSlots(void* ctx, rexc_closure_fn call, rexc_closure_slots_fn slots, rexc_drop_fn drop) {
      auto closure = std::make_shared<Closure>(ctx, call, drop);
      closure->callSlots = slots;
      return new rexc_closure{std::move(closure)};
    }

    rexc_closure* asyncClosureNew(void* ctx, rexc_async_closure_fn start, rexc_cancel_fn cancel, rexc_drop_fn drop) {
      return new rexc_closure{std::make_shared<Closure>(ctx, start, cancel, drop)};
    }

    /**
     * Ends the call [call] in Kotlin with the result in [buffer], or with an error. Every settle gets here, whatever
     * failed on the way: a call that is never settled keeps its coroutine, and all it holds, forever.
     */
    void settleClosureCall(JNIEnv* env, int64_t call, jobject buffer, const char* code, const char* message) {
      jstring jcode = nullptr;
      jstring jmessage = nullptr;
      if (buffer == nullptr) {
        // A string that can't be made (no memory) is null: Kotlin has a code and a message for that.
        jcode = newJStringFromCStr(env, code != nullptr ? code : "ERR_REXC_CLOSURE");
        env->ExceptionClear();
        jmessage = newJStringFromCStr(env, message != nullptr ? message : "");
        env->ExceptionClear();
      }
      env->CallStaticVoidMethod(gClasses.closureCalls, gClasses.closureCallsSettle, static_cast<jlong>(call), buffer, jcode, jmessage);
      env->ExceptionClear();  // A resumed coroutine threw: Kotlin's problem, not the settling thread's.
      if (jcode != nullptr) env->DeleteLocalRef(jcode);
      if (jmessage != nullptr) env->DeleteLocalRef(jmessage);
    }

    /**
     * Rust settled a pending async closure call, on whichever thread woke its future (attached if it
     * is not a JVM thread). The result is copied into a buffer Kotlin decodes before this returns.
     */
    void closureSettle(int64_t call, int32_t ok, const uint8_t* data, size_t len, const char* code, const char* message) {
      JNIEnv* env = expo::kolibri::getEnv();
      if (ok == 0) {
        settleClosureCall(env, call, nullptr, code, message);
        return;
      }
      jobject buffer = env->CallStaticObjectMethod(gClasses.closureCalls, gClasses.closureCallsBuffer, static_cast<jint>(len));
      rexc_error* error = nullptr;
      if (takeException(env, &error)) {
        settleClosureCall(env, call, nullptr, error->code, error->message);
        errorFree(error);
        return;
      }
      void* dst = buffer != nullptr ? env->GetDirectBufferAddress(buffer) : nullptr;
      if (dst == nullptr) {
        settleClosureCall(env, call, nullptr, "ERR_REXC_OVERFLOW", "Kotlin gave no direct buffer for the closure's result");
      } else {
        if (len > 0) {
          std::memcpy(dst, data, len);
        }
        settleClosureCall(env, call, buffer, nullptr, nullptr);
      }
      if (buffer != nullptr) env->DeleteLocalRef(buffer);
    }

    void closureRelease(rexc_closure* closure, int32_t revoke) {
      if (closure == nullptr) {
        return;
      }
      if (revoke != 0) {
        closure->closure->revoked.store(true, std::memory_order_release);
      }
      delete closure;  // drop(ctx) runs now, or when the last Kotlin lambda holding it is collected.
    }

    // --- Platform objects (DESIGN.md, "Platform objects") ------------------------------------------------------

    void* refNew(void* object, int32_t deleteLocal) {
      if (object == nullptr) {
        return nullptr;
      }
      JNIEnv* env = expo::kolibri::getEnv();
      jobject global = env->NewGlobalRef(static_cast<jobject>(object));
      if (deleteLocal != 0) {
        env->DeleteLocalRef(static_cast<jobject>(object));
      }
      return global;
    }

    void refDelete(void* global) {
      if (global != nullptr) {
        expo::kolibri::getEnv()->DeleteGlobalRef(static_cast<jobject>(global));
      }
    }

    rexc_error* errorNew(const char* code, const char* message) {
      return makeError(code != nullptr ? code : "ERR_REXC_CLOSURE", message != nullptr ? message : "");
    }

    void throwCallException(JNIEnv* env, const char* code, const char* message) {
      if (env->ExceptionCheck()) {
        return;
      }
      jstring jcode = newJStringFromCStr(env, code != nullptr ? code : "ERR_REXC_CLOSURE");
      if (env->ExceptionCheck()) {
        return;
      }
      jstring jmessage = newJStringFromCStr(env, message != nullptr ? message : "");
      if (env->ExceptionCheck()) {
        if (jcode != nullptr) env->DeleteLocalRef(jcode);
        return;
      }
      auto exception = static_cast<jthrowable>(
        env->NewObject(gClasses.callException, gClasses.callExceptionInit, jcode, jmessage)
      );
      if (!env->ExceptionCheck() && exception != nullptr) {
        env->Throw(exception);
        env->DeleteLocalRef(exception);
      }
      if (jcode != nullptr) env->DeleteLocalRef(jcode);
      if (jmessage != nullptr) env->DeleteLocalRef(jmessage);
    }

    const rexc_api gApi = {
      .abi_version = REXC_ANDROID_ABI_VERSION,
      .size = sizeof(rexc_api),
      .module_bind = moduleBind,
      .module_release = moduleRelease,
      .function_bind = functionBind,
      .getter_bind = getterBind,
      .setter_bind = setterBind,
      .buffer = buffer,
      .call = call,
      .call_async = callAsync,
      .cancel = cancel,
      .subscribe = subscribe,
      .unsubscribe = unsubscribe,
      .string_free = stringFree,
      .error_free = errorFree,
      .is_library_loaded = isLibraryLoaded,
      .closure_new = closureNew,
      .closure_release = closureRelease,
      .error_new = errorNew,
      .overflow_arguments = overflowArguments,
      .current_env = currentEnv,
      .call_on = callOn,
      .async_closure_new = asyncClosureNew,
      .closure_settle = closureSettle,
      .buffers = buffers::api,
      .current_host = currentHost,
      .activity_subscribe = activitySubscribe,
      .activity_unsubscribe = activityUnsubscribe,
      .ref_new = refNew,
      .ref_delete = refDelete,
      .closure_new_slots = closureNewSlots,
      .result_release = resultRelease,
    };

    // --- Natives of dev.improve.rexc.RexcNatives ---------------------------------------------------------
    // On Android ART, @CriticalNative omits (JNIEnv*, jclass); on desktop JVM (HotSpot), @CriticalNative
    // is ignored so JNI still passes (JNIEnv*, jclass).
#ifdef __ANDROID__
    jlong nativeApi() {
      return reinterpret_cast<jlong>(&gApi);
    }
#else
    jlong nativeApi(JNIEnv*, jclass) {
      return reinterpret_cast<jlong>(&gApi);
    }
#endif

    jlong nativeCreateHost(JNIEnv* env, jclass, jobject host) {
      auto* created = new Host{env->NewGlobalRef(host)};
      gCurrentHost.store(created, std::memory_order_release);
      return reinterpret_cast<jlong>(created);
    }

    void nativeDestroyHost(JNIEnv* env, jclass, jlong pointer) {
      auto* host = reinterpret_cast<Host*>(pointer);
      if (host != nullptr) {
        Host* current = host;
        gCurrentHost.compare_exchange_strong(current, nullptr, std::memory_order_acq_rel);
        env->DeleteGlobalRef(host->object);
        host->object = nullptr;
        // The struct itself is kept (8 bytes per closed host): a host's address is then its identity for the life of
        // the process, which Rust's rexc::android::HostCache compares to tell a new host from the one it bound.
      }
    }

    void nativeComplete(JNIEnv* env, jclass, jlong id, jboolean ok, jint length, jstring code, jstring message, jbyteArray fields) {
      Pending pending{};
      if (!takePending(id, pending)) {
        return;  // Cancelled: Rust is no longer waiting.
      }
      if (ok) {
        pending.complete(pending.ctx, 1, expo::kolibri::binary::BinaryBuffer::shared().data(), static_cast<size_t>(length), nullptr, nullptr);
      } else {
        const std::string c = toString(env, code);
        const std::string m = toString(env, message);
        const auto bytes = fieldBytes(env, fields);
        pending.complete(pending.ctx, 0, bytes.data(), bytes.size(), c.c_str(), m.c_str());
      }
    }

    void nativeActivity(JNIEnv*, jclass, jint id, jboolean created) {
      reportActivity(id, created == JNI_TRUE);
    }

    void nativeEmit(JNIEnv* env, jclass, jlongArray ids, jint length) {
      const jsize count = env->GetArrayLength(ids);
      jlong stackIds[8];
      thread_local std::vector<jlong> keptIds;
      std::optional<Scratch<jlong>> heapIds;
      jlong* targetIds = stackIds;
      if (count > 8) [[unlikely]] {
        targetIds = heapIds.emplace(keptIds, static_cast<size_t>(count)).own.data();
      }
      env->GetLongArrayRegion(ids, 0, count, targetIds);

      // Copied: a subscriber may call into Kotlin, which reuses this thread's buffer.
      const uint8_t* source = expo::kolibri::binary::BinaryBuffer::shared().data();
      uint8_t stackPayload[512];
      thread_local std::vector<uint8_t> keptPayload;
      std::optional<Scratch<uint8_t>> heapPayload;  // Its own while subscribers run: one may emit again on this thread.
      uint8_t* payloadData = stackPayload;
      const auto payloadLen = static_cast<size_t>(length);
      if (payloadLen > sizeof(stackPayload)) [[unlikely]] {
        payloadData = heapPayload.emplace(keptPayload, payloadLen).own.data();
      }
      if (payloadLen > 0) {
        std::memcpy(payloadData, source, payloadLen);
      }

      for (jsize i = 0; i < count; ++i) {
        const jlong id = targetIds[i];
        std::shared_ptr<Subscription> subscription;
        {
          std::lock_guard lock(gSubscriptionLock);
          auto it = gSubscriptions.find(id);
          if (it == gSubscriptions.end()) {
            continue;
          }
          subscription = it->second;
        }
        subscription->onEvent(subscription->ctx, payloadData, payloadLen);
      }
    }

    /**
     * Kotlin invoked a lambda that stands for a Rust closure, with its arguments at [arguments]. Runs the
     * closure inline; returns the result's length on this thread's buffer, or throws RexcCallException.
     * The caller's RustFunction keeps [pointer] alive.
     */
    jint callClosure(JNIEnv* env, jlong pointer, const uint8_t* arguments, jint length) {
      if (pointer == 0) [[unlikely]] {
        throwCallException(env, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure behind this lambda was closed");
        return -1;
      }
      const Closure& closure = *reinterpret_cast<ClosureRef*>(pointer)->closure;
      if (closure.call == nullptr) [[unlikely]] {
        throwCallException(env, "ERR_REXC_CLOSURE", "an async Rust closure was handed to a lambda that is neither suspend nor Promise-returning");
        return -1;
      }
      if (closure.revoked.load(std::memory_order_acquire)) [[unlikely]] {
        throwCallException(env, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure behind this lambda was dropped");
        return -1;
      }
      rexc_error* error = nullptr;
      const int64_t written = closure.call(
        closure.ctx, arguments, static_cast<size_t>(length), &error
      );
      if (written < 0) [[unlikely]] {
        throwCallException(env, error != nullptr ? error->code : "ERR_REXC_CLOSURE", error != nullptr ? error->message : "the Rust closure failed");
        errorFree(error);
        return -1;
      }
      return static_cast<jint>(written);
    }

    jint nativeCallClosureFast(JNIEnv* env, jclass, jobject function, jlong pointer, jint length) {
      (void) function;
      return callClosure(env, pointer, expo::kolibri::binary::BinaryBuffer::shared().data(), length);
    }

    /**
     * Kotlin invoked a lambda of a primitive `fun interface` that stands for a Rust closure: its arguments in eight
     * 64-bit slots (rexc_closure_slots_fn), nothing on the buffer, nothing boxed. Returns the result's slot, or throws
     * RexcCallException. The caller's RustFunction keeps [pointer] alive.
     */
    jlong nativeCallSlots(
      JNIEnv* env, jclass, jobject function, jlong pointer,
      jlong a0, jlong a1, jlong a2, jlong a3, jlong a4, jlong a5, jlong a6, jlong a7
    ) {
      (void) function;
      if (pointer == 0) [[unlikely]] {
        throwCallException(env, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure behind this lambda was closed");
        return 0;
      }
      const Closure& closure = *reinterpret_cast<ClosureRef*>(pointer)->closure;
      if (closure.callSlots == nullptr) [[unlikely]] {
        throwCallException(env, "ERR_REXC_CLOSURE", "this Rust closure has no primitive path: it is async, or its crate predates it");
        return 0;
      }
      if (closure.revoked.load(std::memory_order_acquire)) [[unlikely]] {
        throwCallException(env, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure behind this lambda was dropped");
        return 0;
      }
      const int64_t slots[8] = {a0, a1, a2, a3, a4, a5, a6, a7};
      int64_t out = 0;
      rexc_error* error = nullptr;
      if (closure.callSlots(closure.ctx, slots, &out, &error) != 0) [[unlikely]] {
        throwCallException(env, error != nullptr ? error->code : "ERR_REXC_CLOSURE", error != nullptr ? error->message : "the Rust closure failed");
        errorFree(error);
        return 0;
      }
      return out;
    }

    /** [nativeCallClosureFast] with arguments too large for the thread's buffer, in a direct buffer. */
    jint nativeCallClosureBuffer(JNIEnv* env, jclass, jobject function, jlong pointer, jobject arguments, jint length) {
      (void) function;
      if (arguments == nullptr) [[unlikely]] {
        throwCallException(env, "ERR_REXC_CLOSURE", "closure arguments buffer was null");
        return -1;
      }
      const auto* data = static_cast<const uint8_t*>(env->GetDirectBufferAddress(arguments));
      if (data == nullptr && length > 0) [[unlikely]] {
        throwCallException(env, "ERR_REXC_CLOSURE", "closure arguments buffer is not a direct ByteBuffer");
        return -1;
      }
      return callClosure(env, pointer, data, length);
    }

    /**
     * Starts the async closure behind [function] for the call [id]. A plain closure handed to a suspend
     * parameter runs inline and counts as ready.
     */
    jint nativeStartClosure(JNIEnv* env, jclass, jobject function, jlong pointer, jobject arguments, jint length, jlong id) {
      (void) function;
      if (pointer == 0) [[unlikely]] {
        throwCallException(env, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure behind this lambda was closed");
        return -1;
      }
      const uint8_t* data = nullptr;
      if (arguments != nullptr) {
        data = static_cast<const uint8_t*>(env->GetDirectBufferAddress(arguments));
        if (data == nullptr && length > 0) [[unlikely]] {
          throwCallException(env, "ERR_REXC_CLOSURE", "closure arguments buffer is not a direct ByteBuffer");
          return -1;
        }
      } else {
        data = expo::kolibri::binary::BinaryBuffer::shared().data();
      }
      const Closure& closure = *reinterpret_cast<ClosureRef*>(pointer)->closure;
      if (closure.start == nullptr) {
        return callClosure(env, pointer, data, length);
      }
      if (closure.revoked.load(std::memory_order_acquire)) {
        throwCallException(env, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure behind this lambda was dropped");
        return -1;
      }
      rexc_error* error = nullptr;
      const int64_t written = closure.start(closure.ctx, data, static_cast<size_t>(length), id, &error);
      if (written == -1) {
        throwCallException(env, error != nullptr ? error->code : "ERR_REXC_CLOSURE", error != nullptr ? error->message : "the Rust closure failed");
        errorFree(error);
        return -1;
      }
      return static_cast<jint>(written);
    }

    void nativeCancelClosureFast(JNIEnv*, jclass, jobject function, jlong pointer, jlong id) {
      (void) function;
      if (pointer == 0) [[unlikely]] {
        return;
      }
      const Closure& closure = *reinterpret_cast<ClosureRef*>(pointer)->closure;
      if (closure.cancelCall != nullptr) {
        closure.cancelCall(closure.ctx, id);
      }
    }

    // --- Natives of dev.improve.rexc.RexcRefs: a platform object's handle in the binary buffer --------------------

    /** A global reference to [object], lent to Rust for one call or emit (RexcRefs deletes it after). */
    jlong nativeRefLend(JNIEnv* env, jclass, jobject object) {
      return reinterpret_cast<jlong>(env->NewGlobalRef(object));
    }

    void nativeRefRelease(JNIEnv* env, jclass, jlong handle) {
      env->DeleteGlobalRef(reinterpret_cast<jobject>(handle));
    }

    /** The object behind a global reference Rust gave (a closure's result), which this deletes. */
    jobject nativeRefTake(JNIEnv* env, jclass, jlong handle) {
      auto global = reinterpret_cast<jobject>(handle);
      jobject local = env->NewLocalRef(global);
      env->DeleteGlobalRef(global);
      return local;
    }

    jboolean nativeIsLoaded(JNIEnv* env, jclass, jstring name) {
      return isLibraryLoaded(toString(env, name).c_str()) != 0 ? JNI_TRUE : JNI_FALSE;
    }
  } // namespace

  bool registerNatives(JNIEnv* env) {
    Classes& c = gClasses;
    c.host = globalClass(env, "dev/improve/rexc/RexcHost");
    c.binding = globalClass(env, "dev/improve/rexc/RexcModuleBinding");
    c.member = globalClass(env, "dev/improve/rexc/RexcMember");
    c.calls = globalClass(env, "dev/improve/rexc/RexcCalls");
    c.throwableHelper = globalClass(env, "io/github/expo/modules/v2/errors/ThrowableHelper");
    jclass natives = env->FindClass("dev/improve/rexc/RexcNatives");
    if (c.host == nullptr || c.binding == nullptr || c.member == nullptr || c.calls == nullptr ||
        c.throwableHelper == nullptr || natives == nullptr) {
      return false;
    }
    c.hostBind = env->GetMethodID(c.host, "bind", "(Ljava/lang/String;)Ldev/improve/rexc/RexcModuleBinding;");
    c.hostUnsubscribe = env->GetMethodID(c.host, "unsubscribe", "(J)V");
    c.bindingFunction = env->GetMethodID(c.binding, "function", "(Ljava/lang/String;Ljava/lang/String;)Ldev/improve/rexc/RexcMember;");
    c.bindingGetter = env->GetMethodID(c.binding, "getter", "(Ljava/lang/String;Ljava/lang/String;)Ldev/improve/rexc/RexcMember;");
    c.bindingSetter = env->GetMethodID(c.binding, "setter", "(Ljava/lang/String;Ljava/lang/String;)Ldev/improve/rexc/RexcMember;");
    c.bindingSubscribe = env->GetMethodID(c.binding, "subscribe", "(Ljava/lang/String;Ljava/lang/String;J)Z");
    c.bindingInstance = env->GetFieldID(c.binding, "instance", "Lio/github/expo/modules/v2/Module;");
    c.memberMethodName = env->GetFieldID(c.member, "methodName", "Ljava/lang/String;");
    c.memberDescriptor = env->GetFieldID(c.member, "descriptor", "Ljava/lang/String;");
    c.memberShape = env->GetFieldID(c.member, "shape", "Ljava/lang/String;");
    c.callsHandle = env->GetStaticMethodID(c.calls, "handle", "(J)Lio/github/expo/modules/v2/async/PromiseHandle;");
    c.callsCancel = env->GetStaticMethodID(c.calls, "cancel", "(J)V");
    c.callsForget = env->GetStaticMethodID(c.calls, "forget", "(J)V");
    c.errorFields = env->GetStaticMethodID(c.calls, "errorFields", "(Ljava/lang/Throwable;)[B");
    c.describe = env->GetStaticMethodID(c.throwableHelper, "describe", "(Ljava/lang/Throwable;)[Ljava/lang/String;");
    c.bindingOverflowBuffer = env->GetMethodID(c.binding, "overflowBuffer", "(I)Ljava/nio/ByteBuffer;");
    c.bindingOverflowArguments = env->GetMethodID(c.binding, "overflowArguments", "(Ljava/lang/String;Ljava/lang/String;Ljava/nio/ByteBuffer;)V");
    c.bindingOverflowResult = env->GetMethodID(c.binding, "overflowResult", "(Ljava/lang/String;)Ljava/nio/ByteBuffer;");
    {
      jclass bufferClass = env->FindClass("java/nio/Buffer");
      c.bufferPosition = env->GetMethodID(bufferClass, "position", "()I");
      env->DeleteLocalRef(bufferClass);
    }
    c.rustFunction = globalClass(env, "dev/improve/rexc/RustFunction");
    c.callException = globalClass(env, "dev/improve/rexc/RexcCallException");
    if (c.rustFunction == nullptr || c.callException == nullptr) {
      return false;
    }
    c.rustFunctionInit = env->GetMethodID(c.rustFunction, "<init>", "(J)V");
    c.callExceptionInit = env->GetMethodID(c.callException, "<init>", "(Ljava/lang/String;Ljava/lang/String;)V");
    c.closureCalls = globalClass(env, "dev/improve/rexc/RexcClosureCalls");
    if (c.closureCalls == nullptr) {
      return false;
    }
    c.closureCallsBuffer = env->GetStaticMethodID(c.closureCalls, "buffer", "(I)Ljava/nio/ByteBuffer;");
    c.closureCallsSettle = env->GetStaticMethodID(c.closureCalls, "settle", "(JLjava/nio/ByteBuffer;Ljava/lang/String;Ljava/lang/String;)V");
    if (env->ExceptionCheck()) {
      return false;
    }

    const JNINativeMethod methods[] = {
      {const_cast<char*>("nativeApi"), const_cast<char*>("()J"), reinterpret_cast<void*>(nativeApi)},
      {const_cast<char*>("nativeCreateHost"), const_cast<char*>("(Ldev/improve/rexc/RexcHost;)J"), reinterpret_cast<void*>(nativeCreateHost)},
      {const_cast<char*>("nativeDestroyHost"), const_cast<char*>("(J)V"), reinterpret_cast<void*>(nativeDestroyHost)},
      {const_cast<char*>("nativeComplete"), const_cast<char*>("(JZILjava/lang/String;Ljava/lang/String;[B)V"), reinterpret_cast<void*>(nativeComplete)},
      {const_cast<char*>("nativeEmit"), const_cast<char*>("([JI)V"), reinterpret_cast<void*>(nativeEmit)},
      {const_cast<char*>("nativeIsLoaded"), const_cast<char*>("(Ljava/lang/String;)Z"), reinterpret_cast<void*>(nativeIsLoaded)},
      {const_cast<char*>("nativeCallClosureFast"), const_cast<char*>("(Ldev/improve/rexc/RustFunction;JI)I"), reinterpret_cast<void*>(nativeCallClosureFast)},
      {const_cast<char*>("nativeCallSlots"), const_cast<char*>("(Ldev/improve/rexc/RustFunction;JJJJJJJJJ)J"), reinterpret_cast<void*>(nativeCallSlots)},
      {const_cast<char*>("nativeCallClosureBuffer"), const_cast<char*>("(Ldev/improve/rexc/RustFunction;JLjava/nio/ByteBuffer;I)I"), reinterpret_cast<void*>(nativeCallClosureBuffer)},
      {const_cast<char*>("nativeStartClosure"), const_cast<char*>("(Ldev/improve/rexc/RustFunction;JLjava/nio/ByteBuffer;IJ)I"), reinterpret_cast<void*>(nativeStartClosure)},
      {const_cast<char*>("nativeCancelClosureFast"), const_cast<char*>("(Ldev/improve/rexc/RustFunction;JJ)V"), reinterpret_cast<void*>(nativeCancelClosureFast)},
      {const_cast<char*>("nativeActivity"), const_cast<char*>("(IZ)V"), reinterpret_cast<void*>(nativeActivity)},
    };
    const jint result = env->RegisterNatives(natives, methods, sizeof(methods) / sizeof(methods[0]));
    env->DeleteLocalRef(natives);
    if (result != JNI_OK) {
      return false;
    }

    // Platform objects: RexcSharedRef wraps what Rust passes in a `P` slot; RexcRefs encodes handles in the buffer.
    c.rexcSharedRef = globalClass(env, "dev/improve/rexc/RexcSharedRef");
    jclass sharedRef = env->FindClass("io/github/expo/modules/v2/SharedRef");
    jclass refs = env->FindClass("dev/improve/rexc/RexcRefs");
    if (c.rexcSharedRef == nullptr || sharedRef == nullptr || refs == nullptr) {
      return false;
    }
    c.rexcSharedRefInit = env->GetMethodID(c.rexcSharedRef, "<init>", "(Ljava/lang/Object;)V");
    c.sharedRefGet = env->GetMethodID(sharedRef, "getRef", "()Ljava/lang/Object;");
    env->DeleteLocalRef(sharedRef);
    const JNINativeMethod refMethods[] = {
      {const_cast<char*>("nativeRefLend"), const_cast<char*>("(Ljava/lang/Object;)J"), reinterpret_cast<void*>(nativeRefLend)},
      {const_cast<char*>("nativeRefRelease"), const_cast<char*>("(J)V"), reinterpret_cast<void*>(nativeRefRelease)},
      {const_cast<char*>("nativeRefTake"), const_cast<char*>("(J)Ljava/lang/Object;"), reinterpret_cast<void*>(nativeRefTake)},
    };
    const jint refResult = env->RegisterNatives(refs, refMethods, sizeof(refMethods) / sizeof(refMethods[0]));
    env->DeleteLocalRef(refs);
    return refResult == JNI_OK && !env->ExceptionCheck();
  }
} // namespace rexc::android

extern "C" __attribute__((visibility("default"))) const rexc_api* rexc_android_api(void) {
  return &rexc::android::gApi;
}

JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM* vm, void*) {
  expo::kolibri::initVM(vm);
  JNIEnv* env = expo::kolibri::getEnv();
  // The Kotlin classes and this library can come from different Rexc builds (see rexc_android.h).
  {
    jclass abi = env->FindClass("dev/improve/rexc/RexcAbi");
    jfieldID field = abi != nullptr ? env->GetStaticFieldID(abi, "VERSION", "I") : nullptr;
    const jint kotlinVersion = field != nullptr ? env->GetStaticIntField(abi, field) : -1;
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
    }
    if (kotlinVersion != REXC_ANDROID_ABI_VERSION) {
      const std::string message = "librexc-core speaks Rexc ABI " + std::to_string(REXC_ANDROID_ABI_VERSION) +
        " but the dev.improve.rexc Kotlin classes speak " + (kotlinVersion < 0 ? std::string("none (no dev.improve.rexc.RexcAbi)") : std::to_string(kotlinVersion)) +
        ": build both from the same Rexc version";
      jclass error = env->FindClass("java/lang/UnsatisfiedLinkError");
      if (error != nullptr) {
        env->ThrowNew(error, message.c_str());
      }
      return JNI_ERR;
    }
    env->DeleteLocalRef(abi);
  }
  // This library carries the process's one copy of kolibri, so it registers kolibri's natives
  // whether or not Expo's JSI bridge is ever loaded on top of it.
  expo::kolibri::JNativeObject::registerNatives(env);
  expo::kolibri::binary::BinaryBuffer::registerNatives(env);
  if (!rexc::android::buffers::registerNatives(env)) {
    return JNI_ERR;
  }
  if (!rexc::android::registerNatives(env)) {
    return JNI_ERR;
  }
  return JNI_VERSION_1_6;
}
