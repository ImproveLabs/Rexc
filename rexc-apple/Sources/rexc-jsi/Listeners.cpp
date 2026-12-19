#include "Registry.h"
#include "Scope.h"
namespace rexc::js {
using namespace facebook::jsi;
void* listen(RexcJsCall* c, RexcJsHandle handle, const RexcJsSpan* names, size_t count) {
  auto& rt = c->rt;
  auto& s = c->scope;
  if (!s.queue->schedule || !value(handle).isObject()) return nullptr;
  Callback callback;
  auto obj = value(handle).getObject(rt);
  if (count == 1) {
    if (!obj.isFunction(rt)) return nullptr;
    callback.methods.push_back(std::move(obj).getFunction(rt));
  } else {
    for (size_t i = 0; i < count; i++) {
      auto fn = obj.getProperty(rt, PropNameID::forUtf8(rt, text(names[i])));
      if (!fn.isObject() || !fn.getObject(rt).isFunction(rt)) return nullptr;
      callback.methods.push_back(std::move(fn).getObject(rt).getFunction(rt));
    }
    callback.receiver.emplace(std::move(obj));
  }
  auto id = s.next++;
  s.listeners.emplace(id, std::move(callback));
  return new Ticket{s.queue, id, true};
}
bool notify(RexcJsCall* c, const RexcJsHandle* handles, size_t n) {
  auto& cb = c->scope.listeners.at(c->target);
  auto& fn = cb.methods.at(c->method);
  if (n == 0) {
    if (cb.receiver)
      fn.callWithThis(c->rt, *cb.receiver);
    else
      fn.call(c->rt);
    return true;
  }
  if (n == 1) {
    Value arg = c->takeResult(handles[0]);
    const Value* ptr = &arg;
    if (cb.receiver)
      fn.callWithThis(c->rt, *cb.receiver, ptr, size_t{1});
    else
      fn.call(c->rt, ptr, size_t{1});
    return true;
  }
  Value small[8];
  std::unique_ptr<Value[]> heap;
  if (n > 8) heap = std::make_unique<Value[]>(n);
  auto args = heap ? heap.get() : small;
  for (size_t i = 0; i < n; i++) args[i] = Value(c->rt, value(handles[i]));
  auto values = static_cast<const Value*>(args);
  if (cb.receiver)
    fn.callWithThis(c->rt, *cb.receiver, values, n);
  else
    fn.call(c->rt, values, n);
  return true;
}
}  // namespace rexc::js
