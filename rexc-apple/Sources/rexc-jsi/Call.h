#pragma once
#include <cstdint>
#include <deque>
#include <exception>
#include <memory>
#include <new>
#include <utility>

#include "Keys.h"

namespace rexc::js {
struct Scope;
}
// Argument pointers already live through the call. Keep temporaries stable as
// the tree grows. Scalar and small-object calls use inline uninitialized storage
// (zero heap allocations and zero Value ctor/dtor overhead for unused slots).
// No runtime handles escape this frame except via takeResult.
struct RexcJsCall {
  using Value = facebook::jsi::Value;
  static constexpr size_t kInlineValues = 24;

  facebook::jsi::Runtime& rt;
  rexc::js::Keys& keys;
  rexc::js::Scope& scope;
  const Value* receiver = nullptr;
  uint64_t target = 0;
  uint32_t method = 0;
  const Value* args;
  size_t count;
  std::exception_ptr exception;

  // 1-slot cached Object / Array handles to avoid repeated Value::getObject(rt)
  // cloneObject calls when reading/writing multiple fields or elements of the same container.
  RexcJsHandle cachedObjHandle = nullptr;
  alignas(facebook::jsi::Object) unsigned char cachedObjStorage_[sizeof(facebook::jsi::Object)];
  RexcJsHandle cachedArrHandle = nullptr;
  alignas(facebook::jsi::Array) unsigned char cachedArrStorage_[sizeof(facebook::jsi::Array)];

  RexcJsCall(facebook::jsi::Runtime& rt, rexc::js::Keys& keys, rexc::js::Scope& scope, const Value* args,
            size_t count)
      : rt(rt), keys(keys), scope(scope), args(args), count(count) {}

  ~RexcJsCall() {
    if (cachedArrHandle) {
      std::launder(reinterpret_cast<facebook::jsi::Array*>(cachedArrStorage_))->~Array();
    }
    if (cachedObjHandle) {
      std::launder(reinterpret_cast<facebook::jsi::Object*>(cachedObjStorage_))->~Object();
    }
    auto* base = inlineBase();
    for (uint8_t i = 0; i < inlineCount_; ++i) {
      base[i].~Value();
    }
  }

  RexcJsCall(const RexcJsCall&) = delete;
  RexcJsCall& operator=(const RexcJsCall&) = delete;

  facebook::jsi::Object& objectOf(RexcJsHandle h) {
    auto* slot = std::launder(reinterpret_cast<facebook::jsi::Object*>(cachedObjStorage_));
    if (cachedObjHandle == h) return *slot;
    auto obj = static_cast<const Value*>(h)->getObject(rt);
    if (cachedObjHandle) {
      *slot = std::move(obj);
    } else {
      ::new (cachedObjStorage_) facebook::jsi::Object(std::move(obj));
    }
    cachedObjHandle = h;
    return *std::launder(reinterpret_cast<facebook::jsi::Object*>(cachedObjStorage_));
  }

  facebook::jsi::Array& arrayOf(RexcJsHandle h) {
    auto* slot = std::launder(reinterpret_cast<facebook::jsi::Array*>(cachedArrStorage_));
    if (cachedArrHandle == h) return *slot;
    auto arr = static_cast<const Value*>(h)->getObject(rt).getArray(rt);
    if (cachedArrHandle) {
      *slot = std::move(arr);
    } else {
      ::new (cachedArrStorage_) facebook::jsi::Array(std::move(arr));
    }
    cachedArrHandle = h;
    return *std::launder(reinterpret_cast<facebook::jsi::Array*>(cachedArrStorage_));
  }

  RexcJsHandle keep(Value value) {
    if (inlineCount_ < kInlineValues) {
      return ::new (inlineBase() + inlineCount_++) Value(std::move(value));
    }
    if (!overflow_) overflow_ = std::make_unique<std::deque<Value>>();
    return &overflow_->emplace_back(std::move(value));
  }

  // Moves `h` out when it lives in this call's own storage, avoiding a JSI clone
  // (e.g. cloneObject/cloneString) on the return value of every host function.
  Value takeResult(RexcJsHandle h) {
    const auto* ptr = static_cast<const Value*>(h);
    auto* base = inlineBase();
    if (ptr >= base && ptr < base + inlineCount_) {
      return std::move(*const_cast<Value*>(ptr));
    }
    if (overflow_ && !overflow_->empty() && ptr == &overflow_->back()) {
      return std::move(overflow_->back());
    }
    return Value(rt, *ptr);
  }

 private:
  Value* inlineBase() noexcept { return std::launder(reinterpret_cast<Value*>(inlineStorage_)); }

  alignas(Value) unsigned char inlineStorage_[kInlineValues * sizeof(Value)];
  uint8_t inlineCount_ = 0;
  std::unique_ptr<std::deque<Value>> overflow_;
};

namespace rexc::js {
inline const facebook::jsi::Value& value(RexcJsHandle h) {
  return *static_cast<const facebook::jsi::Value*>(h);
}
extern const RexcJsApi api;
}  // namespace rexc::js
