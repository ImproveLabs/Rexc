#include "Strings.h"
#include "Scope.h"

namespace rexc::js {
using namespace facebook::jsi;
bool readString(RexcJsCall* c, RexcJsHandle h, RexcJsSpan* out, bool* wide) {
  if (!value(h).isString()) return false;
  auto s = value(h).getString(c->rt);
  auto& storage = c->scope.scratch;
  auto& wideBuf = c->scope.wide;
  storage.clear();
  bool ascii = true;
  auto copy = [&](bool narrow, const void* data, size_t count) {
    if (narrow) {
      const auto* bytes = static_cast<const char*>(data);
      if (ascii) {
        storage.append(bytes, count);
      } else {
        size_t base = wideBuf.size();
        wideBuf.resize(base + count);
        for (size_t i = 0; i < count; ++i) wideBuf[base + i] = static_cast<unsigned char>(bytes[i]);
      }
      return;
    }
    // Hermes may store plain ASCII in wide strings, e.g. after repeat(). Narrow in
    // one vectorizable pass, switching to single-pass UTF-16 accumulation if any code unit >= 128.
    const auto* units = static_cast<const char16_t*>(data);
    if (ascii) {
      if (count == 0) return;
      if (units[0] < 128) {
        size_t base = storage.size();
        storage.resize(base + count);
        char16_t bits = 0;
        for (size_t i = 0; i < count; ++i) {
          bits |= units[i];
          storage[base + i] = static_cast<char>(units[i]);
        }
        if (bits < 128) return;
        storage.resize(base);
      }
      ascii = false;
      wideBuf.clear();
      wideBuf.reserve(storage.size() + count);
      for (unsigned char ch : storage) wideBuf.push_back(ch);
    }
    wideBuf.append(units, count);
  };
  s.getStringData(c->rt, copy);
  *wide = !ascii;
  if (!ascii) {
    *out = {reinterpret_cast<const uint8_t*>(wideBuf.data()), wideBuf.size()};
    return true;
  }
  *out = {reinterpret_cast<const uint8_t*>(storage.data()), storage.size()};
  return true;
}

RexcJsHandle makeString(RexcJsCall* c, RexcJsSpan s, bool ascii) {
  return c->keep(ascii ? String::createFromAscii(c->rt, reinterpret_cast<const char*>(s.data), s.len)
                       : String::createFromUtf8(c->rt, s.data, s.len));
}

}  // namespace rexc::js
