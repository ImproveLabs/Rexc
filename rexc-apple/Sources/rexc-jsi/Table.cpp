#include "Bytes.h"
#include "Call.h"
#include "Scope.h"
#include "Strings.h"

namespace rexc::js {
using namespace facebook::jsi;
namespace {
using Handle = RexcJsHandle;
using Span = RexcJsSpan;
using Call = RexcJsCall;

// A getter, proxy, allocation, or other runtime operation can throw. Preserve
// the original exception for the host function, returning an ordinary failure
// through Rust.
template <auto function, typename R, typename... A>
constexpr auto guard(R (*)(Call*, A...)) {
  return +[](Call* c, A... args) noexcept -> R {
    try {
      return function(c, args...);
    } catch (...) {
      if (!c->exception) c->exception = std::current_exception();
      return R();
    }
  };
}
template <auto fn>
constexpr auto safe = guard<fn>(fn);

Handle argument(Call* c, size_t i) { return i < c->count ? &c->args[i] : c->keep(Value::undefined()); }
uint8_t kind(Call*, Handle h) noexcept {
  const auto& v = value(h);
  if (v.isUndefined()) return 0;
  if (v.isNull()) return 1;
  if (v.isBool()) return 2;
  if (v.isNumber()) return 3;
  if (v.isString()) return 4;
  if (v.isBigInt()) return 5;
  if (v.isObject()) return 6;
  return 7;
}
bool number(Call*, Handle h, double* result) noexcept {
  if (!value(h).isNumber()) return false;
  *result = value(h).getNumber();
  return true;
}
bool boolean(Call*, Handle h, bool* result) noexcept {
  if (!value(h).isBool()) return false;
  *result = value(h).getBool();
  return true;
}
bool bigint(Call* c, Handle h, uint64_t* result) {
  if (!value(h).isBigInt()) return false;
  auto n = value(h).getBigInt(c->rt);
  if (!n.isUint64(c->rt)) return false;
  *result = n.getUint64(c->rt);
  return true;
}
bool date(Call* c, Handle h, double* result) {
  if (!value(h).isObject()) return false;
  auto& rt = c->rt;
  auto obj = value(h).getObject(rt);
  if (!obj.instanceOf(rt, c->scope.dateCtor())) return false;
  *result = obj.getPropertyAsFunction(rt, "getTime").callWithThis(rt, obj).asNumber();
  return true;
}
bool object(Call* c, Handle h) {
  if (!value(h).isObject()) return false;
  auto obj = value(h).getObject(c->rt);
  return !obj.isArray(c->rt) && !obj.isFunction(c->rt);
}
bool length(Call* c, Handle h, size_t* len) {
  if (!value(h).isObject()) return false;
  auto array = value(h).getObject(c->rt);
  if (!array.isArray(c->rt)) return false;
  *len = std::move(array).getArray(c->rt).size(c->rt);
  return true;
}
bool numbers(Call* c, Handle h, double* dest, size_t len, Handle* invalid) {
  auto array = value(h).getObject(c->rt).getArray(c->rt);
  for (size_t i = 0; i < len; ++i) {
    auto item = array.getValueAtIndex(c->rt, i);
    if (!item.isNumber()) {
      *invalid = c->keep(std::move(item));
      return false;
    }
    dest[i] = item.getNumber();
  }
  return true;
}
Handle item(Call* c, Handle h, size_t i) {
  return c->keep(c->arrayOf(h).getValueAtIndex(c->rt, i));
}
size_t intern(Call*, Span name) { return Keys::intern(name); }
Handle get(Call* c, Handle h, size_t i) {
  if (!value(h).isObject()) return nullptr;
  return c->keep(c->objectOf(h).getProperty(c->rt, c->keys.get(c->rt, i)));
}
Handle keys(Call* c, Handle h) {
  return c->keep(c->scope.objectKeysFn().call(c->rt, value(h)));
}
Handle lookup(Call* c, Handle h, Span key) {
  return c->keep(
      value(h).getObject(c->rt).getProperty(c->rt, String::createFromUtf8(c->rt, key.data, key.len)));
}

Handle undefined(Call* c) { return c->keep(Value::undefined()); }
Handle null_value(Call* c) { return c->keep(Value::null()); }
Handle make_number(Call* c, double n) { return c->keep(n); }
Handle make_boolean(Call* c, bool n) { return c->keep(n); }
Handle make_bigint(Call* c, uint64_t n) { return c->keep(BigInt::fromUint64(c->rt, n)); }
Handle make_date(Call* c, double ms) {
  return c->keep(c->scope.dateCtor().callAsConstructor(c->rt, ms));
}
Handle make_object(Call* c) { return c->keep(Object(c->rt)); }
Handle make_list(Call* c, size_t len) { return c->keep(Array(c->rt, len)); }
bool set_item(Call* c, Handle h, size_t i, Handle child) {
  c->arrayOf(h).setValueAtIndex(c->rt, i, value(child));
  return true;
}
bool set(Call* c, Handle h, size_t i, Handle child) {
  if (!value(h).isObject()) return false;
  c->objectOf(h).setProperty(c->rt, c->keys.get(c->rt, i), value(child));
  return true;
}
bool insert(Call* c, Handle h, Span key, Handle child) {
  auto& rt = c->rt;
  // Define an own data property, including when the input has a "__proto__"
  // key.
  Object descriptor(rt);
  descriptor.setProperty(rt, "value", value(child));
  descriptor.setProperty(rt, "writable", true);
  descriptor.setProperty(rt, "enumerable", true);
  descriptor.setProperty(rt, "configurable", true);
  rt.global()
      .getPropertyAsObject(rt, "Object")
      .getPropertyAsFunction(rt, "defineProperty")
      .call(rt, value(h), String::createFromUtf8(rt, key.data, key.len), std::move(descriptor));
  return true;
}
void raise(Call* c, Span code, Span message, Handle fields) {
  if (c->exception) return;
  auto& rt = c->rt;
  auto error = rt.global()
                   .getPropertyAsFunction(rt, "Error")
                   .callAsConstructor(rt, String::createFromUtf8(rt, message.data, message.len));
  error.asObject(rt).setProperty(rt, "code", String::createFromUtf8(rt, code.data, code.len));
  if (fields) {
    auto object = value(fields).asObject(rt);
    auto names = object.getPropertyNames(rt);
    auto target = c->keep(Value(rt, error));
    for (size_t i = 0; i < names.size(rt); ++i) {
      auto key = names.getValueAtIndex(rt, i).asString(rt);
      auto name = key.utf8(rt);
      insert(c, target, {reinterpret_cast<const uint8_t*>(name.data()), name.size()},
             c->keep(object.getProperty(rt, key)));
    }
  }
  throw JSError(rt, std::move(error));
}
}  // namespace

const RexcJsApi api = {
    .size = sizeof(RexcJsApi),
    .version = REXC_JS_VERSION,
    .argument = safe<argument>,
    .kind = kind,
    .number = number,
    .boolean = boolean,
    .bigint = safe<bigint>,
    .string = safe<readString>,
    .date = safe<date>,
    .bytes = safe<bytes>,
    .object = safe<object>,
    .length = safe<length>,
    .numbers = safe<numbers>,
    .item = safe<item>,
    .intern = safe<intern>,
    .get = safe<get>,
    .keys = safe<keys>,
    .lookup = safe<lookup>,
    .undefined = safe<undefined>,
    .null_value = safe<null_value>,
    .make_number = safe<make_number>,
    .make_boolean = safe<make_boolean>,
    .make_bigint = safe<make_bigint>,
    .make_string = safe<makeString>,
    .make_date = safe<make_date>,
    .make_bytes = safe<makeBytes>,
    .make_object = safe<make_object>,
    .make_list = safe<make_list>,
    .set_item = safe<set_item>,
    .set = safe<set>,
    .insert = safe<insert>,
    .raise = safe<raise>,
    .receiver = [](Call* c) -> Handle { return c->receiver; },
    .wrap = safe<wrap>,
    .unwrap = safe<unwrap>,
    .listen = safe<listen>,
    .notify = safe<notify>,
    .start = safe<start>,
    .post = post,
    .release = release,
};
}  // namespace rexc::js
