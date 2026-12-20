#include "rexc_expo_jsi.h"

#include "Host.h"
#include "Modules.h"
#include "Registry.h"

#include <atomic>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <functional>
#include <jsi/jsi.h>
#include <memory>
#include <mutex>
#include <string>
#include <string_view>
#include <unordered_map>

namespace {

struct StringHash {
  using is_transparent = void;
  size_t operator()(std::string_view sv) const noexcept {
    return std::hash<std::string_view>{}(sv);
  }
};

using MaterializedMap = std::unordered_map<std::string, facebook::jsi::Object, StringHash, std::equal_to<>>;

}  // namespace

struct RexcExpoJsBridge {
  std::mutex mutex;
  std::atomic<bool> closed{false};
  facebook::jsi::Runtime* runtime = nullptr;
  rexc::js::Modules modules;
  MaterializedMap materialized;
};

namespace {

char* duplicateCString(const char* text) {
  if (!text) {
    return nullptr;
  }
  const size_t len = std::strlen(text);
  char* copy = static_cast<char*>(std::malloc(len + 1));
  if (copy) {
    std::memcpy(copy, text, len + 1);
  }
  return copy;
}

void setError(char** outError, const char* message) {
  if (outError) {
    *outError = duplicateCString(message ? message : "Unknown C++ error");
  }
}

void runTask(void* ctx) {
  std::unique_ptr<std::function<void()>> task(static_cast<std::function<void()>*>(ctx));
  if (task && *task) {
    (*task)();
  }
}

void destroyTask(void* ctx) {
  std::unique_ptr<std::function<void()>> task(static_cast<std::function<void()>*>(ctx));
}

struct HostBox {
  RexcExpoJsHost host;
  explicit HostBox(RexcExpoJsHost value) : host(value) {}
  HostBox(const HostBox&) = delete;
  HostBox& operator=(const HostBox&) = delete;
  ~HostBox() {
    if (host.release && host.context) {
      host.release(host.context);
    }
  }
};

}  // namespace

RexcExpoJsBridge* rexc_expo_js_create(void) {
  return new RexcExpoJsBridge();
}

bool rexc_expo_js_attach(
    RexcExpoJsBridge* bridge,
    void* runtimePointer,
    RexcExpoJsHost host,
    char** outError) {
  if (outError) {
    *outError = nullptr;
  }
  auto box = std::make_shared<HostBox>(host);
  if (!bridge || !runtimePointer) {
    setError(outError, "Invalid RexcExpoJsBridge or runtime");
    return false;
  }
  if (!box->host.post || !box->host.report) {
    setError(outError, "RexcExpoJsHost requires both post and report callbacks");
    return false;
  }
  try {
    auto* rt = static_cast<facebook::jsi::Runtime*>(runtimePointer);
    rexc::js::Host cxxHost;
    if (box->host.post) {
      cxxHost.post = [box](std::function<void()> fn) {
        auto* raw = new std::function<void()>(std::move(fn));
        box->host.post(box->host.context, &runTask, raw, &destroyTask);
      };
    }
    if (box->host.report) {
      cxxHost.report = [box](facebook::jsi::Runtime& rtRef, const facebook::jsi::JSError& err) {
        box->host.report(box->host.context, &rtRef, &err);
      };
    }
    std::lock_guard lock(bridge->mutex);
    if (bridge->closed) {
      setError(outError, "RexcExpoJsBridge already closed");
      return false;
    }
    bridge->runtime = rt;
    bridge->modules.attach(*rt, std::move(cxxHost));
    return true;
  } catch (const facebook::jsi::JSError& error) {
    setError(outError, error.getMessage().c_str());
    return false;
  } catch (const std::exception& error) {
    setError(outError, error.what());
    return false;
  } catch (...) {
    setError(outError, "Unknown error attaching Rexc Rust modules");
    return false;
  }
}

bool rexc_expo_js_attach_callbacks(
    RexcExpoJsBridge* bridge,
    void* runtimePointer,
    void* context,
    RexcExpoJsPostFn post,
    RexcExpoJsReportFn report,
    RexcExpoJsReleaseHostFn release,
    char** outError) {
  return rexc_expo_js_attach(bridge, runtimePointer, RexcExpoJsHost{context, post, report, release}, outError);
}

bool rexc_expo_js_get(
    RexcExpoJsBridge* bridge,
    void* runtimePointer,
    const char* name,
    void* outObjectPointer,
    char** outError) {
  if (outError) {
    *outError = nullptr;
  }
  if (!bridge || !runtimePointer || !name || !outObjectPointer) {
    return false;
  }
  try {
    auto& rt = *static_cast<facebook::jsi::Runtime*>(runtimePointer);
    auto* out = static_cast<facebook::jsi::Object*>(outObjectPointer);
    std::string_view key(name);
    std::lock_guard lock(bridge->mutex);
    if (bridge->closed.load(std::memory_order_acquire)) {
      return false;
    }
    if (const auto cached = bridge->materialized.find(key); cached != bridge->materialized.end()) {
      *out = facebook::jsi::Value(rt, cached->second).asObject(rt);
      return true;
    }
    std::string ownedKey(key);
    if (auto obj = bridge->modules.get(rt, ownedKey)) {
      auto [it, _] = bridge->materialized.emplace(std::move(ownedKey), std::move(*obj));
      *out = facebook::jsi::Value(rt, it->second).asObject(rt);
      return true;
    }
    return false;
  } catch (const facebook::jsi::JSError& error) {
    setError(outError, error.getMessage().c_str());
    return false;
  } catch (const std::exception& error) {
    setError(outError, error.what());
    return false;
  } catch (...) {
    setError(outError, "Unknown error materializing Rust module");
    return false;
  }
}

bool rexc_expo_js_has_module(const char* name) {
  if (!name) {
    return false;
  }
  return rexc::js::find(name) != nullptr;
}

size_t rexc_expo_js_module_names(const char*** outNames) {
  if (!outNames) {
    return 0;
  }
  *outNames = nullptr;
  std::vector<std::string> list = rexc::js::names();
  if (list.empty()) {
    return 0;
  }
  const char** array = static_cast<const char**>(std::malloc(sizeof(char*) * list.size()));
  if (!array) {
    return 0;
  }
  for (size_t i = 0; i < list.size(); ++i) {
    array[i] = duplicateCString(list[i].c_str());
  }
  *outNames = array;
  return list.size();
}

void rexc_expo_js_free_module_names(const char** names, size_t count) {
  if (!names) {
    return;
  }
  for (size_t i = 0; i < count; ++i) {
    std::free(const_cast<char*>(names[i]));
  }
  std::free(names);
}

void rexc_expo_js_close(RexcExpoJsBridge* bridge) {
  if (!bridge) {
    return;
  }
  facebook::jsi::Runtime* rt = nullptr;
  MaterializedMap materialized;
  {
    std::lock_guard lock(bridge->mutex);
    if (bridge->closed.exchange(true)) {
      return;
    }
    rt = bridge->runtime;
    bridge->runtime = nullptr;
    materialized.swap(bridge->materialized);
  }
  materialized.clear();
  if (rt != nullptr) {
    bridge->modules.close(*rt);
  }
}

void rexc_expo_js_destroy(RexcExpoJsBridge* bridge) {
  delete bridge;
}

void rexc_expo_js_free_string(char* str) {
  std::free(str);
}
