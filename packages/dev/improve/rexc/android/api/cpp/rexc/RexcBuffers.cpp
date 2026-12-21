// Rexc buffers on Android (rexc_buffers.h): the table Rust uses to allocate, adopt and release
// dev.improve.rexc.RexcBuffer objects. JSI-free, like the rest of librexc-core.

#include "rexc_buffers.h"

#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

#include <kolibri/env.h>

namespace rexc::android::buffers {
  namespace {
    struct Classes {
      jclass buffer = nullptr;            // dev/improve/rexc/RexcBuffer (global)
      jmethodID allocate = nullptr;       // static RexcBuffer allocate(int)
      jmethodID close = nullptr;          // void close()
      jmethodID recordLayout = nullptr;   // String recordLayout(String)
      jfieldID io = nullptr;              // ByteBuffer io
      jfieldID closed = nullptr;          // volatile boolean closed
      jfieldID rustLayoutKey = nullptr;   // volatile long rustLayoutKey
      jfieldID address = nullptr;         // long address: the memory's address once a hand-over looked it up
      jfieldID size = nullptr;            // int size
      jclass throwableHelper = nullptr;   // io/github/expo/modules/v2/errors/ThrowableHelper (global)
      jmethodID describe = nullptr;
    };

    // Filled in JNI_OnLoad, where FindClass sees the app's class loader (see RexcCore.cpp).
    Classes gClasses;

    char* copyString(const std::string& value) {
      char* copy = static_cast<char*>(std::malloc(value.size() + 1));
      std::memcpy(copy, value.data(), value.size());
      copy[value.size()] = '\0';
      return copy;
    }

    void setError(rexc_error** out, const std::string& code, const std::string& message) {
      if (out == nullptr) {
        return;
      }
      auto* error = static_cast<rexc_error*>(std::malloc(sizeof(rexc_error)));
      error->code = copyString(code);
      error->message = copyString(message);
      // Rust's Error::take copies fields_len bytes from fields: unset, they are whatever malloc left there.
      error->fields = nullptr;
      error->fields_len = 0;
      *out = error;
    }

    jstring newJStringFromCStr(JNIEnv* env, const char* utf8) {
      if (utf8 == nullptr) {
        return nullptr;
      }
      const size_t len = std::strlen(utf8);
      if (len == 0) {
        const jchar empty = 0;
        return env->NewString(&empty, 0);
      }
      const auto* data = reinterpret_cast<const uint8_t*>(utf8);
      bool simpleAscii = true;
      for (size_t i = 0; i < len; i++) {
        if (data[i] >= 0x80) {
          simpleAscii = false;
          break;
        }
      }
      if (simpleAscii) {
        return env->NewStringUTF(utf8);
      }
      std::vector<jchar> utf16(len);
      jsize n = 0;
      for (size_t i = 0; i < len;) {
        const uint8_t b0 = data[i++];
        if (b0 < 0x80) {
          utf16[n++] = static_cast<jchar>(b0);
        } else if ((b0 & 0xE0) == 0xC0 && i < len && (data[i] & 0xC0) == 0x80) {
          const uint32_t cp = ((static_cast<uint32_t>(b0) & 0x1Fu) << 6) | (static_cast<uint32_t>(data[i++]) & 0x3Fu);
          utf16[n++] = cp >= 0x80u ? static_cast<jchar>(cp) : static_cast<jchar>(0xFFFDu);
        } else if ((b0 & 0xF0) == 0xE0 && i + 1 < len && (data[i] & 0xC0) == 0x80 && (data[i + 1] & 0xC0) == 0x80) {
          const uint8_t b1 = data[i++];
          const uint8_t b2 = data[i++];
          const uint32_t cp = ((static_cast<uint32_t>(b0) & 0x0Fu) << 12) |
            ((static_cast<uint32_t>(b1) & 0x3Fu) << 6) |
            (static_cast<uint32_t>(b2) & 0x3Fu);
          utf16[n++] = (cp >= 0x800u && (cp < 0xD800u || cp > 0xDFFFu))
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
            utf16[n++] = static_cast<jchar>(0xD800u | (cp >> 10));
            utf16[n++] = static_cast<jchar>(0xDC00u | (cp & 0x3FFu));
          } else {
            utf16[n++] = 0xFFFD;
          }
        } else {
          utf16[n++] = 0xFFFD;
        }
      }
      return env->NewString(utf16.data(), n);
    }

    std::string jstringToUtf8(JNIEnv* env, jstring value) {
      if (value == nullptr) {
        return {};
      }
      const jsize utf16Len = env->GetStringLength(value);
      if (utf16Len <= 0) {
        return {};
      }
      std::vector<jchar> utf16(static_cast<size_t>(utf16Len));
      env->GetStringRegion(value, 0, utf16Len, utf16.data());
      std::string out;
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
      return out;
    }

    /** Turns a pending Kotlin exception into *error (code and message as Expo describes them). */
    bool takeException(JNIEnv* env, rexc_error** error) {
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
        setError(error, "ERR_REXC_UNKNOWN", "a Kotlin exception could not be described");
      } else {
        auto code = static_cast<jstring>(env->GetObjectArrayElement(description, 0));
        auto message = static_cast<jstring>(env->GetObjectArrayElement(description, 1));
        setError(error, jstringToUtf8(env, code), jstringToUtf8(env, message));
        env->DeleteLocalRef(code);
        env->DeleteLocalRef(message);
        env->DeleteLocalRef(description);
      }
      env->DeleteLocalRef(throwable);
      return true;
    }

    int32_t allocate(int64_t len, rexc_buffer_ref* out, rexc_error** error) {
      if (len < 0 || len > INT32_MAX) {
        setError(error, "ERR_REXC_BUFFER_RANGE", std::to_string(len) + " bytes is outside 0..2147483647");
        return -1;
      }
      JNIEnv* env = expo::kolibri::getEnv();
      jobject local = env->CallStaticObjectMethod(gClasses.buffer, gClasses.allocate, static_cast<jint>(len));
      if (takeException(env, error)) {
        return -1;
      }
      const int32_t status = adoptOn(env, local, out, error);
      env->DeleteLocalRef(local);
      return status;
    }

    int32_t adopt(void* object, rexc_buffer_ref* out, rexc_error** error) {
      return adoptOn(expo::kolibri::getEnv(), static_cast<jobject>(object), out, error);
    }

    void* retain(void* ref) {
      return expo::kolibri::getEnv()->NewGlobalRef(static_cast<jobject>(ref));
    }

    void release(void* ref) {
      if (ref != nullptr) {
        expo::kolibri::getEnv()->DeleteGlobalRef(static_cast<jobject>(ref));
      }
    }

    void close(void* ref) {
      JNIEnv* env = expo::kolibri::getEnv();
      env->CallVoidMethod(static_cast<jobject>(ref), gClasses.close);
      env->ExceptionClear();
    }

    int32_t isClosedEntry(void* ref) {
      return isClosed(expo::kolibri::getEnv(), static_cast<jobject>(ref)) ? 1 : 0;
    }

    int32_t recordLayout(void* ref, const char* canonical, char** recorded) {
      JNIEnv* env = expo::kolibri::getEnv();
      if (isClosed(env, static_cast<jobject>(ref))) {
        return 1;
      }
      jstring text = newJStringFromCStr(env, canonical);
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        if (recorded != nullptr) {
          *recorded = copyString("(the Kotlin side could not record a layout)");
        }
        return 2;
      }
      auto other = static_cast<jstring>(env->CallObjectMethod(static_cast<jobject>(ref), gClasses.recordLayout, text));
      if (text != nullptr) {
        env->DeleteLocalRef(text);
      }
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        if (recorded != nullptr) {
          *recorded = copyString("(the Kotlin side could not record a layout)");
        }
        return 2;
      }
      if (other == nullptr) {
        return 0;
      }
      if (recorded != nullptr) {
        *recorded = copyString(jstringToUtf8(env, other));
      }
      env->DeleteLocalRef(other);
      return 2;
    }

    int32_t layoutKnown(void* ref, int64_t key) {
      JNIEnv* env = expo::kolibri::getEnv();
      const auto object = static_cast<jobject>(ref);
      if (isClosed(env, object)) {
        return 1;
      }
      return key != 0 && env->GetLongField(object, gClasses.rustLayoutKey) == key ? 0 : 2;
    }

    void layoutRemember(void* ref, int64_t key) {
      expo::kolibri::getEnv()->SetLongField(static_cast<jobject>(ref), gClasses.rustLayoutKey, key);
    }

    const rexc_buffer_api gApi = {
      .version = REXC_BUFFER_API_VERSION,
      .size = sizeof(rexc_buffer_api),
      .allocate = allocate,
      .adopt = adopt,
      .retain = retain,
      .release = release,
      .close = close,
      .is_closed = isClosedEntry,
      .record_layout = recordLayout,
      .layout_known = layoutKnown,
      .layout_remember = layoutRemember,
    };
  } // namespace

  const rexc_buffer_api* api() {
    return &gApi;
  }

  bool isClosed(JNIEnv* env, jobject buffer) {
    return env->GetBooleanField(buffer, gClasses.closed) != JNI_FALSE;
  }

  int32_t adoptOn(JNIEnv* env, jobject object, rexc_buffer_ref* out, rexc_error** error) {
    if (object == nullptr) {
      setError(error, "ERR_REXC_NULL", "a RexcBuffer was null");
      return -1;
    }
    if (isClosed(env, object)) {
      setError(error, "ERR_REXC_BUFFER_CLOSED", "the buffer is closed: it can no longer be handed over");
      return -1;
    }
    // The memory never moves, so its address is looked up once per buffer and kept in it: a buffer handed over
    // every frame then costs two field reads here instead of a field, a local reference and two buffer queries.
    auto* data = reinterpret_cast<uint8_t*>(env->GetLongField(object, gClasses.address));
    const jlong len = env->GetIntField(object, gClasses.size);
    if (data == nullptr && len != 0) {
      jobject io = env->GetObjectField(object, gClasses.io);
      data = static_cast<uint8_t*>(env->GetDirectBufferAddress(io));
      env->DeleteLocalRef(io);
      env->SetLongField(object, gClasses.address, reinterpret_cast<jlong>(data));
    }
    if (data == nullptr && len != 0) {
      setError(error, "ERR_REXC_BUFFER_NOT_DIRECT", "the buffer's memory is not a direct ByteBuffer");
      return -1;
    }
    if (reinterpret_cast<uintptr_t>(data) % 8 != 0) {
      setError(error, "ERR_REXC_BUFFER_MISALIGNED", "the buffer's memory is not 8-byte aligned");
      return -1;
    }
    out->ref = env->NewGlobalRef(object);
    out->data = data;
    out->len = len;
    return 0;
  }

  bool registerNatives(JNIEnv* env) {
    Classes& c = gClasses;
    jclass buffer = env->FindClass("dev/improve/rexc/RexcBuffer");
    jclass helper = env->FindClass("io/github/expo/modules/v2/errors/ThrowableHelper");
    if (buffer == nullptr || helper == nullptr) {
      return false;
    }
    c.buffer = static_cast<jclass>(env->NewGlobalRef(buffer));
    c.throwableHelper = static_cast<jclass>(env->NewGlobalRef(helper));
    env->DeleteLocalRef(buffer);
    env->DeleteLocalRef(helper);
    c.allocate = env->GetStaticMethodID(c.buffer, "allocate", "(I)Ldev/improve/rexc/RexcBuffer;");
    c.close = env->GetMethodID(c.buffer, "close", "()V");
    c.recordLayout = env->GetMethodID(c.buffer, "recordLayout", "(Ljava/lang/String;)Ljava/lang/String;");
    c.io = env->GetFieldID(c.buffer, "io", "Ljava/nio/ByteBuffer;");
    c.closed = env->GetFieldID(c.buffer, "closed", "Z");
    c.rustLayoutKey = env->GetFieldID(c.buffer, "rustLayoutKey", "J");
    c.address = env->GetFieldID(c.buffer, "address", "J");
    c.size = env->GetFieldID(c.buffer, "size", "I");
    c.describe = env->GetStaticMethodID(c.throwableHelper, "describe", "(Ljava/lang/Throwable;)[Ljava/lang/String;");
    return !env->ExceptionCheck();
  }
} // namespace rexc::android::buffers
