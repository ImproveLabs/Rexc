#pragma once
#include <cstddef>
#include <cstdint>
#include <deque>
#include <exception>
#include <new>
#include <optional>
#include <utility>

#include "Keys.h"

namespace rexc::js {
struct Scope;

// The objects behind the last two handles used. JSI clones an object each time it is taken out of a Value, so
// reading or writing the fields of one record would clone it once per field. Two entries let a record and the
// record nested in it alternate without either being cloned again.
template <typename T>
class HandleCache {
 public:
  template <typename Make>
  T& get(RexcJsHandle handle, Make make) {
    if (entries_[latest_].handle == handle) return *entries_[latest_].object;
    latest_ ^= 1;
    auto& entry = entries_[latest_];
    if (entry.handle != handle) {
      entry.handle = nullptr;
      entry.object.emplace(make());
      entry.handle = handle;
    }
    return *entry.object;
  }

  // A handle is the address of a stored value, so it means another value once the storage is reused.
  void clear() {
    for (auto& entry : entries_) {
      entry.handle = nullptr;
      entry.object.reset();
    }
  }

 private:
  struct Entry {
    RexcJsHandle handle = nullptr;
    std::optional<T> object;
  };
  Entry entries_[2];
  uint8_t latest_ = 0;
};
}  // namespace rexc::js

// Argument pointers already live through the call. Keep temporaries stable as
// the tree grows. Small calls need only the inline storage, whose unused slots
// are never constructed. No runtime handles escape this frame except through takeResult.
struct RexcJsCall {
  using Value = facebook::jsi::Value;
  using Object = facebook::jsi::Object;
  using Array = facebook::jsi::Array;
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
  RexcJsCall(const RexcJsCall&) = delete;
  RexcJsCall& operator=(const RexcJsCall&) = delete;
  ~RexcJsCall() { destroyInline(); }

  // `handle` must hold an object.
  Object& objectOf(RexcJsHandle handle) {
    return objects_.get(handle, [&] { return static_cast<const Value*>(handle)->getObject(rt); });
  }

  // `handle` must hold an array.
  Array& arrayOf(RexcJsHandle handle) {
    return arrays_.get(handle, [&] { return static_cast<const Value*>(handle)->getObject(rt).getArray(rt); });
  }

  RexcJsHandle keep(Value value) {
    if (inlineCount_ < kInlineCapacity) {
      auto* slot = ::new (static_cast<void*>(inlineStorage_ + inlineCount_ * sizeof(Value))) Value(std::move(value));
      ++inlineCount_;
      return slot;
    }
    if (!overflow_) overflow_.emplace();
    return &overflow_->emplace_back(std::move(value));
  }

  // The value of `handle`, which must not be used again: moved out of this call's own storage, or cloned
  // when it lives elsewhere, as an argument does.
  Value takeResult(RexcJsHandle handle) {
    const auto* value = static_cast<const Value*>(handle);
    const auto* first = inlineValues();
    if (value >= first && value < first + inlineCount_) return std::move(*const_cast<Value*>(value));
    if (overflow_ && !overflow_->empty() && value == &overflow_->back()) return std::move(overflow_->back());
    return Value(rt, *value);
  }

  void reset(const Value* new_args = nullptr, size_t new_count = 0) {
    receiver = nullptr;
    target = 0;
    method = 0;
    args = new_args;
    count = new_count;
    exception = nullptr;
    started = false;
    objects_.clear();
    arrays_.clear();
    destroyInline();
    if (overflow_) overflow_->clear();
  }

 private:
  static constexpr size_t kInlineCapacity = 24;

  Value* inlineValues() noexcept { return std::launder(reinterpret_cast<Value*>(inlineStorage_)); }

  void destroyInline() noexcept {
    auto* values = inlineValues();
    for (size_t i = 0; i < inlineCount_; ++i) values[i].~Value();
    inlineCount_ = 0;
  }

  alignas(Value) unsigned char inlineStorage_[kInlineCapacity * sizeof(Value)];
  size_t inlineCount_ = 0;
  std::optional<std::deque<Value>> overflow_;
  rexc::js::HandleCache<Object> objects_;
  rexc::js::HandleCache<Array> arrays_;
};

namespace rexc::js {
inline const facebook::jsi::Value& value(RexcJsHandle h) {
  return *static_cast<const facebook::jsi::Value*>(h);
}
extern const RexcJsApi api;
}  // namespace rexc::js
