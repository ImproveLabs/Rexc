#pragma once
#include <jsi/jsi.h>

#include <deque>
#include <optional>

#include "rexc_js.h"

namespace rexc::js {
class Keys {
 public:
  static size_t intern(RexcJsSpan name);
  const facebook::jsi::PropNameID& get(facebook::jsi::Runtime& rt, size_t index) {
    if (index < keys_.size() && keys_[index]) return *keys_[index];
    return resolve(rt, index);
  }

 private:
  const facebook::jsi::PropNameID& resolve(facebook::jsi::Runtime&, size_t);
  // std::deque keeps element references stable across growth without per-key heap allocations.
  std::deque<std::optional<facebook::jsi::PropNameID>> keys_;
};
}  // namespace rexc::js
