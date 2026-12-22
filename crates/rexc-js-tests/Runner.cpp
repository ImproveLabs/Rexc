#include <hermes/hermes.h>
#include <rexc-jsi/Modules.h>
#include <rexc-jsi/Registry.h>

#include <algorithm>
#include <chrono>
#include <jsi/instrumentation.h>
#include <rexc-jsi/Scope.h>
#include "EventLoop.h"

extern "C" bool check_lifetimes();

namespace rexc::js {
struct Inspect {
  static std::shared_ptr<Scope> scope(Modules& m) { return m.scope_; }
  static void verify(Scope& s) {
    std::lock_guard lock(s.queue->mutex);
    if (!s.closed || !s.queue->pending.empty() || !s.listeners.empty() || !s.promises.empty() ||
        !s.wrappers.empty())
      throw std::runtime_error("live JSI resources after close");
  }
  static size_t queued(Scope& s) {
    std::lock_guard lock(s.queue->mutex);
    return s.queue->pending.size();
  }
  static size_t scratch(Scope& s) { return std::max(s.scratch.capacity(), s.wide.capacity()); }
  static size_t expected(Scope& s, const std::string& type) { return s.expected[type].size(); }
};
}  // namespace rexc::js

#include <fstream>
#include <iostream>
#include <iterator>

extern "C" bool register_fixture();
using namespace facebook::jsi;
#ifdef REXC_CHECK_ALLOCATIONS
void checkAllocations(Runtime&, const Object&);
#endif

namespace {
struct Instance {
  std::unique_ptr<facebook::hermes::HermesRuntime> runtime = facebook::hermes::makeHermesRuntime(
      ::hermes::vm::RuntimeConfig::Builder().withMicrotaskQueue(true).build());
  rexc::js::Modules bridge;

  std::shared_ptr<EventLoop> loop = std::make_shared<EventLoop>();
  bool done = false, failed = false;
  // A host whose runtime will run nothing more: it discards what it is given.
  std::shared_ptr<bool> discarding = std::make_shared<bool>(false);
  int errors = 0;
  ~Instance() { bridge.close(*runtime); }
  void close() {
    auto scope = rexc::js::Inspect::scope(bridge);
    if (scope->listeners.empty() || scope->promises.empty() || scope->wrappers.empty())
      throw std::runtime_error("gate setup missing");
    bridge.close(*runtime);
    while (loop->runOne(false)) {
    }
    rexc::js::Inspect::verify(*scope);
    if (errors != 1 ||
        !runtime->global().getPropertyAsObject(*runtime, "end").getProperty(*runtime, "handler").isNull())
      throw std::runtime_error("stale listener or abort handler");
  }
  Instance(int generation = 0) {
    auto& rt = *runtime;
    bridge.attach(rt, {.post =
                           [loop = loop, discarding = discarding](std::function<void()> task) {
                             if (!*discarding) loop->post(std::move(task));
                           },
                       .report =
                           [this](Runtime&, const JSError& error) {
                             ++errors;
                             if (error.getMessage().find("listener sentinel") == std::string::npos) {
                               failed = true;
                               std::cerr << error.what() << std::endl;
                             }
                           }});
    rt.global().setProperty(rt, "generation", generation);
    auto install = [&](const char* name, HostFunctionType fn) {
      rt.global().setProperty(
          rt, name, Function::createFromHostFunction(rt, PropNameID::forAscii(rt, name), 0, std::move(fn)));
    };
    install("held", [this](Runtime&, const Value&, const Value*, size_t) {
      return Value(double(rexc::js::Inspect::scope(bridge)->listeners.size()));
    });
    install("queued", [this](Runtime&, const Value&, const Value*, size_t) {
      return Value(double(rexc::js::Inspect::queued(*rexc::js::Inspect::scope(bridge))));
    });
    install("scratch", [this](Runtime&, const Value&, const Value*, size_t) {
      return Value(double(rexc::js::Inspect::scratch(*rexc::js::Inspect::scope(bridge))));
    });
    install("expected", [this](Runtime& rt, const Value&, const Value* args, size_t) {
      auto type = args[0].asString(rt).utf8(rt);
      return Value(double(rexc::js::Inspect::expected(*rexc::js::Inspect::scope(bridge), type)));
    });
    install("discard", [this](Runtime&, const Value&, const Value*, size_t) {
      *discarding = true;
      return Value::undefined();
    });
    install("reports", [this](Runtime&, const Value&, const Value*, size_t) { return Value(errors); });
    install("finish", [this](Runtime&, const Value&, const Value* args, size_t) {
      done = true;
      failed |= args[0].getBool();
      return Value::undefined();
    });
    install("collect", [](Runtime& rt, const Value&, const Value*, size_t) {
      rt.instrumentation().collectGarbage("lifetime test");
      return Value::undefined();
    });
    Object expo(rt), modules(rt);
    for (const auto& name : rexc::js::names()) {
      modules.setProperty(rt, name.c_str(), std::move(bridge.get(rt, name).value()));
    }
#ifdef REXC_CHECK_ALLOCATIONS
    checkAllocations(rt, modules);
#endif
    expo.setProperty(rt, "modules", std::move(modules));
    rt.global().setProperty(rt, "expo", std::move(expo));
    auto start = std::chrono::steady_clock::now();
    rt.global().setProperty(
        rt, "now",
        Function::createFromHostFunction(
            rt, PropNameID::forAscii(rt, "now"), 0, [start](Runtime&, const Value&, const Value*, size_t) {
              return Value(
                  std::chrono::duration<double, std::nano>(std::chrono::steady_clock::now() - start).count());
            }));
    rt.global().setProperty(
        rt, "log",
        Function::createFromHostFunction(rt, PropNameID::forAscii(rt, "log"), 1,
                                         [](Runtime& rt, const Value&, const Value* args, size_t count) {
                                           if (count) std::cout << args[0].toString(rt).utf8(rt) << std::endl;
                                           return Value::undefined();
                                         }));
  }

  void run(const std::shared_ptr<StringBuffer>& code, const char* path, bool pump = false) {
    try {
      runtime->evaluateJavaScript(code, path);
      if (pump) {
        auto limit = std::chrono::steady_clock::now() + std::chrono::seconds(90);
        while (!done && !failed) {
          runtime->drainMicrotasks();
          if (done || failed) break;
          if (std::chrono::steady_clock::now() > limit) throw std::runtime_error("JS timeout");
          loop->runOne(true);
        }
        if (failed) throw std::runtime_error("JS failed");
      }
    } catch (const JSError& error) {
      // Keep engine-owned exception handles inside the runtime's lifetime.
      throw std::runtime_error(error.what());
    }
  }
};
}  // namespace

int main(int argc, char** argv) try {
  if (argc < 2) throw std::runtime_error("usage: runner file.hbc [--reload]");
  if (!register_fixture()) throw std::runtime_error("registration failed");
  std::ifstream file(argv[1], std::ios::binary);
  std::string bytes{std::istreambuf_iterator<char>(file), {}};
  if (bytes.compare(0, 8, "\xc6\x1f\xbc\x03\xc1\x03\x19\x1f", 8) != 0)
    throw std::runtime_error("expected Hermes bytecode");
  auto code = std::make_shared<StringBuffer>(std::move(bytes));
  std::string mode = argc > 2 ? argv[2] : "";
  if (mode == "--gate") {
    {
      Instance a(101), b(102);
      a.run(code, argv[1], true);
      b.run(code, argv[1], true);
      b.close();
      a.close();
    }
    if (!check_lifetimes()) return 1;
    for (int i = 0; i < 100; i++) {
      {
        Instance instance(i);
        instance.run(code, argv[1], true);
        instance.close();
      }
      if (!check_lifetimes()) return 1;
    }
    std::cout << "2 simultaneous + 100 reloads passed, zero live objects, futures, producers, held functions "
                 "or queued calls"
              << std::endl;
    return 0;
  }
  Instance first;
  first.run(code, argv[1], mode == "--async");
  if (argc > 2 && std::string(argv[2]) == "--reload") {
    {
      Instance second;
      second.run(code, argv[1]);
      first.run(code, argv[1]);
    }
    Instance reopened;
    reopened.run(code, argv[1]);
    first.run(code, argv[1]);
  }
  return 0;
} catch (const std::exception& e) {
  std::cerr << e.what() << '\n';
  return 1;
}
