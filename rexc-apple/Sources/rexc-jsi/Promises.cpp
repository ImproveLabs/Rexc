#include "Scope.h"
namespace rexc::js {
using namespace facebook::jsi;
void Deferred::detach(Runtime& rt) {
  cancel.reset();
  if (handler) {
    try {
      signal->getPropertyAsFunction(rt, "removeEventListener").callWithThis(rt, *signal, "abort", *handler);
    } catch (const JSError&) { /* A broken signal cannot prevent teardown. */
    }
  }
}
void Scope::settle(uint64_t id, const Value& v, bool reject) {
  auto node = promises.extract(id);
  if (node.empty()) return;
  auto& p = node.mapped();
  p.detach(rt);
  (reject ? p.reject : p.resolve)->call(rt, v);
}
void Scope::abort(uint64_t id) {
  if (closed) return;
  auto node = promises.extract(id);
  if (node.empty()) return;
  auto& p = node.mapped();
  p.cancel.reset();
  Value reason;
  try {
    reason = p.signal->getProperty(rt, "reason");
    if (reason.isUndefined()) {
      reason = rt.global().getPropertyAsFunction(rt, "Error").callAsConstructor(rt, "Aborted");
      reason.asObject(rt).setProperty(rt, "name", "AbortError");
    }
  } catch (const JSError& e) {
    reason = Value(rt, e.value());
  }
  p.detach(rt);
  p.reject->call(rt, reason);
}
Value Scope::begin(const RexcJsMember* member, RexcJsCall& call) {
  auto id = call.target = next++;
  if (!promiseConstructor) {
    promiseConstructor.emplace(rt.global().getPropertyAsFunction(rt, "Promise"));
  }
  // With no signal to inspect, let the worker poll while JSI constructs
  // the promise. Delivery always waits for a later JavaScript turn.
  auto& deferred = promises.try_emplace(id).first->second;
  const bool options = call.count > member->arity && !call.args[member->arity].isUndefined();
  auto result = !options && queue->attached ? member->invoke(&api, &call) : nullptr;
  // Fast path: if the future resolved synchronously on the JS thread without
  // calling start(), settle immediately via cached Promise.resolve / Promise.reject.
  if (!options && queue->attached && !call.started) {
    promises.erase(id);
    if (call.exception) {
      try {
        std::rethrow_exception(call.exception);
      } catch (const JSError& e) {
        return getPromiseReject().callWithThis(rt, *promiseConstructor, e.value());
      } catch (const std::exception& e) {
        // An engine or host failure is not a JSError. An async member still reports it through its promise.
        return getPromiseReject().callWithThis(rt, *promiseConstructor, JSError(rt, e.what()).value());
      }
    }
    if (!result) {
      return getPromiseReject().callWithThis(
          rt, *promiseConstructor,
          rt.global().getPropertyAsFunction(rt, "Error").callAsConstructor(rt, "invalid Rexc future"));
    }
    return getPromiseResolve().callWithThis(rt, *promiseConstructor, value(result));
  }
  if (!deferredName) {
    deferredName.emplace(PropNameID::forAscii(rt, "deferred"));
  }
  auto executor = Function::createFromHostFunction(
      rt, *deferredName, 2,
      [weak = weak_from_this(), id](Runtime& rt, const Value&, const Value* args, size_t n) {
        if (auto s = weak.lock(); s && !s->closed && n >= 2) {
          auto it = s->promises.find(id);
          if (it != s->promises.end()) {
            auto& deferred = it->second;
            if (deferred.resolve) throw JSError(rt, "Promise executor already initialized");
            auto resolve = args[0].asObject(rt).asFunction(rt);
            auto reject = args[1].asObject(rt).asFunction(rt);
            deferred.resolve.emplace(std::move(resolve));
            deferred.reject.emplace(std::move(reject));
          }
        }
        return Value::undefined();
      });
  Value promise;
  try {
    promise = promiseConstructor->callAsConstructor(rt, std::move(executor));
  } catch (...) {
    promises.erase(id);
    throw;
  }
  if (!deferred.resolve || !deferred.reject) {
    promises.erase(id);
    throw JSError(rt, "Promise did not initialize");
  }
  try {
    if (!queue->attached) throw JSError(rt, "Rexc host not attached");
    if (options) {
      auto input = call.args[member->arity].asObject(rt).getProperty(rt, "signal");
      if (!input.isUndefined()) {
        auto signal = input.asObject(rt);
        promises.at(id).signal.emplace(Value(rt, input).asObject(rt));
        if (signal.getProperty(rt, "aborted").asBool()) {
          abort(id);
          return promise;
        }
        auto handler = Function::createFromHostFunction(
            rt, PropNameID::forAscii(rt, "abort"), 0,
            [weak = weak_from_this(), id](Runtime&, const Value&, const Value*, size_t) {
              if (auto owner = weak.lock()) owner->abort(id);
              return Value::undefined();
            });
        promises.at(id).handler.emplace(Value(rt, handler).asObject(rt).asFunction(rt));
        signal.getPropertyAsFunction(rt, "addEventListener")
            .callWithThis(rt, signal, "abort", std::move(handler));
      }
    }
    if (promises.count(id)) {
      if (options) result = member->invoke(&api, &call);
      if (call.exception) std::rethrow_exception(call.exception);
      if (!result) throw JSError(rt, "invalid Rexc future");
    }
  } catch (const JSError& e) {
    settle(id, e.value(), true);
  } catch (const std::exception& e) {
    settle(id, JSError(rt, e.what()).value(), true);
  }
  return promise;
}
void* start(RexcJsCall* c, RexcJsOwned cancel) {
  c->started = true;
  auto owned = take(cancel);
  auto& s = c->scope;
  auto it = s.promises.find(c->target);
  if (it == s.promises.end()) return nullptr;
  it->second.cancel = std::move(owned);
  return new Ticket{s.queue, c->target, false};
}
}  // namespace rexc::js
