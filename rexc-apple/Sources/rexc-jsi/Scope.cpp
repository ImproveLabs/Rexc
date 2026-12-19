#include "Scope.h"
#include "Registry.h"
namespace rexc::js {
using namespace facebook::jsi;
void Scope::close() {
  if (std::exchange(closed, true)) return;
  queue->close();
  listeners.clear();
  for (auto& [id, p] : promises) p.detach(rt);
  promises.clear();
  promiseConstructor.reset();
  deferredName.reset();
  dateConstructor.reset();
  objectKeys.reset();
  for (auto& [ptr, w] : wrappers)
    if (auto state = w.state.lock()) state->object.reset();
  wrappers.clear();
  prototypes.clear();
  keys = Keys();
  report = {};
}
Function& Scope::dateCtor() {
  if (!dateConstructor) dateConstructor.emplace(rt.global().getPropertyAsFunction(rt, "Date"));
  return *dateConstructor;
}
Function& Scope::objectKeysFn() {
  if (!objectKeys) objectKeys.emplace(rt.global().getPropertyAsObject(rt, "Object").getPropertyAsFunction(rt, "keys"));
  return *objectKeys;
}
Function Scope::function(const RexcJsMember* member) {
  return Function::createFromHostFunction(
      rt, PropNameID::forUtf8(rt, text(member->name)), member->arity,
      [member, owner = shared_from_this()](Runtime& runtime, const Value& receiver, const Value* args,
                                           size_t n) {
        if (owner->closed) throw JSError(runtime, "Rexc runtime closed");
        RexcJsCall call(runtime, owner->keys, *owner, args, n);
        call.receiver = &receiver;
        if (member->flags & 1) return owner->begin(member, call);
        auto result = member->invoke(&api, &call);
        if (call.exception) std::rethrow_exception(call.exception);
        if (!result) throw JSError(runtime, "incompatible Rexc JS table");
        return call.takeResult(result);
      });
}
void Scope::deliver(Event& event) {
  if (!event.job.run) {
    listeners.erase(event.id);
    return;
  }
  if (!event.listener && !promises.count(event.id)) return;
  RexcJsCall call(rt, keys, *this, nullptr, 0);
  call.target = event.id;
  call.method = event.method;
  auto job = std::exchange(event.job, {});
  try {
    auto result = job.run(job.payload.data, &api, &call);
    if (call.exception) std::rethrow_exception(call.exception);
    if (!result) throw JSError(rt, "invalid Rexc result");
    if (!event.listener) settle(event.id, value(result), false);
  } catch (const JSError& e) {
    fail(event, e);
  } catch (const std::exception& e) {
    // An engine or host failure is not a JSError. The events behind this one still have to arrive.
    fail(event, JSError(rt, e.what()));
  }
}
void Scope::fail(const Event& event, const JSError& error) {
  if (!event.listener)
    settle(event.id, error.value(), true);
  else if (report)
    report(rt, error);
}
}  // namespace rexc::js
