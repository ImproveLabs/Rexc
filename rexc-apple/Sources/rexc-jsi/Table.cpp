#include "Bytes.h"
#include "Call.h"
#include "Scope.h"
#include "Strings.h"
#include <atomic>
#include <cstring>
#include <mutex>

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
uint8_t kind(Call*, Handle h) {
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
bool number(Call*, Handle h, double* result) {
  if (!value(h).isNumber()) return false;
  *result = value(h).getNumber();
  return true;
}
bool boolean(Call*, Handle h, bool* result) {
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
  if (!obj.instanceOf(rt, c->scope.getDateConstructor())) return false;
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
  return c->keep(value(h).getObject(c->rt).getArray(c->rt).getValueAtIndex(c->rt, i));
}
size_t intern(Call*, Span name) { return Keys::intern(name); }
Handle get(Call* c, Handle h, size_t i) {
  if (!value(h).isObject()) return nullptr;
  return c->keep(value(h).getObject(c->rt).getProperty(c->rt, c->keys.get(c->rt, i)));
}
Handle keys(Call* c, Handle h) {
  auto& rt = c->rt;
  return c->keep(
      rt.global().getPropertyAsObject(rt, "Object").getPropertyAsFunction(rt, "keys").call(rt, value(h)));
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
  return c->keep(c->scope.getDateConstructor().callAsConstructor(c->rt, ms));
}
Handle make_numbers(Call* c, const double* src, size_t len) {
  Array array(c->rt, len);
  for (size_t i = 0; i < len; ++i) {
    array.setValueAtIndex(c->rt, i, src[i]);
  }
  return c->keep(std::move(array));
}
namespace {
void appendEscapedKey(std::string& out, Span key) {
  out.push_back('"');
  for (size_t i = 0; i < key.len; ++i) {
    char ch = static_cast<char>(key.data[i]);
    switch (ch) {
      case '\\': out.append("\\\\"); break;
      case '"': out.append("\\\""); break;
      case '\n': out.append("\\n"); break;
      case '\r': out.append("\\r"); break;
      case '\t': out.append("\\t"); break;
      default: out.push_back(ch); break;
    }
  }
  out.push_back('"');
}
}  // namespace
Handle make_record(Call* c, size_t* slot, const Span* keySpans, size_t keysLen, const Handle* values,
                   size_t len) {
  auto& rt = c->rt;
  if (keysLen == 0) return c->keep(Object(rt));
  std::atomic_ref<size_t> slotRef(*slot);
  size_t id = slotRef.load(std::memory_order_relaxed);
  if (id == 0) {
    static std::atomic<size_t> nextRecordSlot{1};
    size_t candidate = nextRecordSlot.fetch_add(1, std::memory_order_relaxed);
    size_t expected = 0;
    if (slotRef.compare_exchange_strong(expected, candidate, std::memory_order_relaxed)) {
      id = candidate;
    } else {
      id = expected;
    }
  }
  auto& factories = c->scope.recordFactories;
  auto it = factories.find(id);
  if (it == factories.end()) {
    std::string source;
    source.reserve(keysLen * 16 + 16);
    source.push_back('(');
    for (size_t i = 0; i < keysLen; ++i) {
      if (i > 0) source.push_back(',');
      source.push_back('f');
      source.append(std::to_string(i));
    }
    source.append(")=>({");
    for (size_t i = 0; i < keysLen; ++i) {
      if (i > 0) source.push_back(',');
      appendEscapedKey(source, keySpans[i]);
      source.append(":f");
      source.append(std::to_string(i));
    }
    source.append("})");
    auto fn = rt.evaluateJavaScript(std::make_shared<StringBuffer>(std::move(source)), "rexc-record")
                  .asObject(rt)
                  .asFunction(rt);
    it = factories.emplace(id, std::move(fn)).first;
  }
  auto& factory = it->second;
  if (len <= 16) {
    Value stackArgs[16];
    for (size_t i = 0; i < len; ++i) {
      stackArgs[i] = Value(rt, value(values[i]));
    }
    return c->keep(factory.call(rt, static_cast<const Value*>(stackArgs), len));
  }
  std::vector<Value> heapArgs(len);
  for (size_t i = 0; i < len; ++i) {
    heapArgs[i] = Value(rt, value(values[i]));
  }
  return c->keep(factory.call(rt, static_cast<const Value*>(heapArgs.data()), len));
}
Handle make_object(Call* c) { return c->keep(Object(c->rt)); }
Handle make_list(Call* c, size_t len) { return c->keep(Array(c->rt, len)); }
bool set_item(Call* c, Handle h, size_t i, Handle child) {
  value(h).getObject(c->rt).getArray(c->rt).setValueAtIndex(c->rt, i, value(child));
  return true;
}
bool set(Call* c, Handle h, size_t i, Handle child) {
  if (!value(h).isObject()) return false;
  value(h).getObject(c->rt).setProperty(c->rt, c->keys.get(c->rt, i), value(child));
  return true;
}
bool insert(Call* c, Handle h, Span key, Handle child) {
  auto& rt = c->rt;
  if (!(key.len == 9 && std::memcmp(key.data, "__proto__", 9) == 0)) {
    value(h).getObject(rt).setProperty(rt, String::createFromUtf8(rt, key.data, key.len), value(child));
    return true;
  }
  // Define an own data property when the input has a "__proto__" key.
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
    .kind = safe<kind>,
    .number = safe<number>,
    .boolean = safe<boolean>,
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
    .make_numbers = safe<make_numbers>,
    .make_record = safe<make_record>,
};
}  // namespace rexc::js
