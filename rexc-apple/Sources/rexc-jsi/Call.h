#pragma once
#include <deque>
#include <exception>
#include <optional>

#include "Keys.h"

namespace rexc::js {
struct Scope;
}
// Argument pointers already live through the call. Keep temporaries stable as
// the tree grows. Scalar calls need only the inline storage. No runtime handles
// escape this frame.
struct RexcJsCall {
  using Value = facebook::jsi::Value;
  facebook::jsi::Runtime& rt;
  rexc::js::Keys& keys;
  rexc::js::Scope& scope;
  const Value* receiver = nullptr;
  uint64_t target = 0;
  uint32_t method = 0;
  const Value* args;
  size_t count;
  std::exception_ptr exception;
  bool started = false;

  RexcJsCall(facebook::jsi::Runtime& rt, rexc::js::Keys& keys, rexc::js::Scope& scope, const Value* args,
            size_t count)
      : rt(rt), keys(keys), scope(scope), args(args), count(count) {}

  RexcJsHandle keep(Value value) {
    if (inline_count < kInlineCapacity) {
      inline_handles[inline_count] = std::move(value);
      return &inline_handles[inline_count++];
    }
    if (!overflow) overflow.emplace();
    return &overflow->emplace_back(std::move(value));
  }

  Value takeResult(RexcJsHandle h) {
    const auto* ptr = static_cast<const Value*>(h);
    if (ptr >= inline_handles && ptr < inline_handles + inline_count) {
      return std::move(*const_cast<Value*>(ptr));
    }
    if (overflow && !overflow->empty() && ptr == &overflow->back()) {
      return std::move(overflow->back());
    }
    return Value(rt, *ptr);
  }

  void reset(const Value* new_args = nullptr, size_t new_count = 0) {
    receiver = nullptr;
    target = 0;
    method = 0;
    args = new_args;
    count = new_count;
    exception = nullptr;
    started = false;
    for (size_t i = 0; i < inline_count; ++i) inline_handles[i] = Value::undefined();
    inline_count = 0;
    if (overflow) overflow->clear();
  }

 private:
  static constexpr size_t kInlineCapacity = 16;
  Value inline_handles[kInlineCapacity];
  size_t inline_count = 0;
  std::optional<std::deque<Value>> overflow;
};

namespace rexc::js {
inline const facebook::jsi::Value& value(RexcJsHandle h) {
  return *static_cast<const facebook::jsi::Value*>(h);
}
extern const RexcJsApi api;
}  // namespace rexc::js
