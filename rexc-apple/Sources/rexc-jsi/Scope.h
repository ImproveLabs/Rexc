#pragma once
#include "Call.h"
#include "Queue.h"
#include <unordered_map>
namespace rexc::js {
namespace jsi = facebook::jsi;
using Owned = std::unique_ptr<void, void (*)(void*)>;
inline Owned take(RexcJsOwned data) { return {data.data, data.release}; }
struct State : jsi::NativeState {
  const RexcJsModule* type;
  Owned object;
  State(const RexcJsModule* type, Owned object) : type(type), object(std::move(object)) {}
};
struct Wrapper {
  jsi::WeakObject weak;
  std::weak_ptr<State> state;
};
struct Callback {
  std::optional<jsi::Object> receiver;
  std::vector<jsi::Function> methods;
};
struct Deferred {
  std::optional<jsi::Function> resolve, reject;
  std::optional<jsi::Object> signal;
  std::optional<jsi::Function> handler;
  Owned cancel{nullptr, nullptr};
  void detach(jsi::Runtime&);
};

// JS thread only. close breaks all edges back into the engine before
// invalidation.
struct Scope : std::enable_shared_from_this<Scope> {
  explicit Scope(jsi::Runtime& rt) : rt(rt) {}
  jsi::Runtime& rt;
  Keys keys;
  std::shared_ptr<Queue> queue = std::make_shared<Queue>();
  decltype(Host::report) report;
  bool closed = false;
  uint64_t next = 1;
  // For converting strings. One that outgrew `kScratchLimit` is let go before the next conversion.
  static constexpr size_t kScratchLimit = 64 * 1024;
  std::string scratch;
  std::u16string wide;
  std::optional<jsi::Function> promiseConstructor;
  std::optional<jsi::PropNameID> deferredName;
  std::optional<jsi::Function> promiseResolve;
  std::optional<jsi::Function> promiseReject;
  std::optional<jsi::Function> dateConstructor;
  std::optional<jsi::Function> objectKeys;
  std::unordered_map<uint64_t, Callback> listeners;
  std::unordered_map<uint64_t, Deferred> promises;
  std::unordered_map<void*, Wrapper> wrappers;
  size_t sweepAt = 64;
  std::unordered_map<const RexcJsModule*, jsi::Object> prototypes;
  std::unordered_map<const RexcJsModule*, jsi::Function> constructors;
  std::unordered_map<std::string, std::vector<std::string>> expected;
  std::unordered_map<size_t, jsi::Function> recordFactories;
  void close();
  void deliver(Event&, RexcJsCall&);
  void fail(const Event&, const jsi::JSError&);
  jsi::Function function(const RexcJsMember*);
  jsi::Value begin(const RexcJsMember*, RexcJsCall&);
  void settle(uint64_t, const jsi::Value&, bool);
  void abort(uint64_t);
  void expect(const jsi::Object&);
  jsi::Object& prototype(const RexcJsModule*);
  jsi::Function& constructor(const RexcJsModule*);
  jsi::Function& getDateConstructor();
  jsi::Function& getObjectKeys();
  jsi::Function& getPromiseResolve();
  jsi::Function& getPromiseReject();
};
RexcJsHandle wrap(RexcJsCall*, const RexcJsModule*, RexcJsOwned);
void* unwrap(RexcJsCall*, RexcJsHandle, const RexcJsModule*, bool*);
void* listen(RexcJsCall*, RexcJsHandle, const RexcJsSpan*, size_t);
bool notify(RexcJsCall*, const RexcJsHandle*, size_t);
void* start(RexcJsCall*, RexcJsOwned);
}  // namespace rexc::js
