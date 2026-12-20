#include "Keys.h"

#include <mutex>
#include <unordered_map>

#include "Registry.h"

namespace rexc::js {
namespace {
std::mutex mutex;
std::unordered_map<std::string, size_t> slots;
std::vector<std::string> spellings;
}  // namespace

size_t Keys::intern(RexcJsSpan name) {
  std::lock_guard guard(mutex);
  auto key = text(name);
  if (auto it = slots.find(key); it != slots.end()) return it->second;
  spellings.push_back(key);
  return slots.emplace(std::move(key), spellings.size()).first->second;
}

const facebook::jsi::PropNameID& Keys::resolve(facebook::jsi::Runtime& rt, size_t index) {
  std::string name;
  {
    std::lock_guard guard(mutex);
    name = spellings.at(index - 1);
  }
  if (index >= keys_.size()) keys_.resize(index + 1);
  using facebook::jsi::PropNameID;
  return keys_[index].emplace(PropNameID::forUtf8(rt, name));
}
}  // namespace rexc::js
