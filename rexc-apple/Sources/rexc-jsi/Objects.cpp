#include <algorithm>
#include "Registry.h"
#include "Scope.h"
namespace rexc::js {
using namespace facebook::jsi;
namespace {
std::shared_ptr<State> stateOf(Runtime& rt, const Value& v) {
  if (!v.isObject()) return {};
  auto obj = v.getObject(rt);
  if (!obj.hasNativeState(rt)) return {};
  // Another library's object may carry native state of its own.
  return std::dynamic_pointer_cast<State>(obj.getNativeState(rt));
}
void getter(Runtime& rt, const Object& proto, const std::string& name, Function fn) {
  Object descriptor(rt);
  descriptor.setProperty(rt, "get", std::move(fn));
  rt.global()
      .getPropertyAsObject(rt, "Object")
      .getPropertyAsFunction(rt, "defineProperty")
      .call(rt, proto, String::createFromUtf8(rt, name), std::move(descriptor));
}
void missing(Runtime& rt, const Object& proto, const std::string& type,
             const std::vector<std::string>& names) {
  for (auto& name : names) {
    if (proto.hasProperty(rt, name.c_str())) continue;
    getter(rt, proto, name,
           Function::createFromHostFunction(
               rt, PropNameID::forUtf8(rt, name), 0,
               [message = type + "." + name + " is missing from the installed app. Rebuild the app."](
                   Runtime& rt, const Value&, const Value*, size_t) -> Value {
                 auto e = rt.global()
                              .getPropertyAsFunction(rt, "Error")
                              .callAsConstructor(rt, String::createFromUtf8(rt, message));
                 e.asObject(rt).setProperty(rt, "code", "ERR_REXC_DRIFT");
                 throw JSError(rt, std::move(e));
               }));
  }
}
}  // namespace
void Scope::expect(const Object& object) {
  auto names = object.getPropertyNames(rt);
  for (size_t i = 0; i < names.size(rt); i++) {
    auto name = names.getValueAtIndex(rt, i).asString(rt);
    auto members = object.getProperty(rt, name).asObject(rt).asArray(rt);
    auto type = name.utf8(rt);
    auto& list = expected[type];
    for (size_t j = 0; j < members.size(rt); j++) {
      auto member = members.getValueAtIndex(rt, j).asString(rt).utf8(rt);
      // Every evaluation of a generated file names its members again.
      if (std::find(list.begin(), list.end(), member) == list.end()) list.push_back(std::move(member));
    }
    // Defining a getter can run JavaScript and re-enter expect or create prototypes.
    auto snapshot = list;
    std::vector<Object> matching;
    for (auto& [desc, proto] : prototypes)
      if (text(desc->name) == type) matching.push_back(Value(rt, proto).getObject(rt));
    for (auto& proto : matching) missing(rt, proto, type, snapshot);
  }
}
Object& Scope::prototype(const RexcJsModule* type) {
  auto found = prototypes.find(type);
  if (found != prototypes.end()) return found->second;
  Object proto(rt);
  for (size_t i = 0; i < type->count; i++) {
    auto member = type->members + i;
    if (member->flags & 2)
      getter(rt, proto, text(member->name), function(member));
    else
      proto.setProperty(rt, PropNameID::forUtf8(rt, text(member->name)), function(member));
  }
  auto dispose = Function::createFromHostFunction(
      rt, PropNameID::forAscii(rt, "dispose"), 0,
      [type](Runtime& rt, const Value& receiver, const Value*, size_t) {
        auto state = stateOf(rt, receiver);
        if (!state || state->type != type) {
          auto error = rt.global()
                           .getPropertyAsFunction(rt, "Error")
                           .callAsConstructor(rt, String::createFromUtf8(rt, "expected " + text(type->name)));
          error.asObject(rt).setProperty(rt, "code", "ERR_REXC_ARGUMENT");
          throw JSError(rt, std::move(error));
        }
        state->object.reset();
        return Value::undefined();
      });
  // Hermes has no Symbol.dispose yet. `using`, as Babel and Bun lower it, falls back to
  // Symbol.for("Symbol.dispose"), so Rexc defines that symbol when the engine lacks it.
  auto symbols = rt.global().getPropertyAsObject(rt, "Symbol");
  auto symbol = symbols.getProperty(rt, "dispose");
  if (!symbol.isSymbol()) {
    symbol = symbols.getPropertyAsFunction(rt, "for").call(rt, String::createFromAscii(rt, "Symbol.dispose"));
    symbols.setProperty(rt, "dispose", symbol);
  }
  proto.setProperty(rt, PropNameID::forSymbol(rt, symbol.getSymbol(rt)), dispose);
  proto.setProperty(rt, "dispose", std::move(dispose));
  auto name = text(type->name);
  if (auto it = expected.find(name); it != expected.end()) {
    auto snapshot = it->second;
    missing(rt, proto, name, snapshot);
  }
  return prototypes.try_emplace(type, std::move(proto)).first->second;
}
Function& Scope::constructor(const RexcJsModule* type) {
  auto found = constructors.find(type);
  if (found != constructors.end()) return found->second;
  auto& proto = prototype(type);
  auto fn = rt.global()
                .getPropertyAsFunction(rt, "Function")
                .callAsConstructor(rt, String::createFromAscii(rt, "return function RexcObject() {}"))
                .asObject(rt)
                .asFunction(rt)
                .call(rt)
                .asObject(rt)
                .asFunction(rt);
  fn.setProperty(rt, "prototype", Value(rt, proto));
  return constructors.try_emplace(type, std::move(fn)).first->second;
}
RexcJsHandle wrap(RexcJsCall* c, const RexcJsModule* type, RexcJsOwned data) {
  auto owned = take(data);
  auto& rt = c->rt;
  auto& s = c->scope;
  auto& map = s.wrappers;
  auto& ctor = s.constructor(type);
  if (auto it = map.find(data.data); it != map.end()) {
    auto value = it->second.weak.lock(rt);
    auto state = it->second.state.lock();
    if (value.isObject() && state && state->object) return c->keep(std::move(value));
  }
  if (map.size() >= s.sweepAt) {
    std::erase_if(map, [](auto& item) { return item.second.state.expired(); });
    s.sweepAt = map.size() * 2 + 64;
  }
  Object result = ctor.callAsConstructor(rt).getObject(rt);
  auto state = std::make_shared<State>(type, std::move(owned));
  result.setNativeState(rt, state);
  map.insert_or_assign(data.data, Wrapper{WeakObject(rt, result), state});
  return c->keep(std::move(result));
}
void* unwrap(RexcJsCall* c, RexcJsHandle handle, const RexcJsModule* type, bool* disposed) {
  const auto& v = value(handle);
  if (!v.isObject()) return nullptr;
  auto& rt = c->rt;
  auto obj = v.getObject(rt);
  if (!obj.hasNativeState(rt)) return nullptr;
  auto ns = obj.getNativeState(rt);
  auto* state = dynamic_cast<State*>(ns.get());
  if (!state || state->type != type) return nullptr;
  *disposed = !state->object;
  return state->object.get();
}
}  // namespace rexc::js
