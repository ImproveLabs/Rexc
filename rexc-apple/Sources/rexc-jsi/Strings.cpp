#include "Strings.h"
#include "Scope.h"

namespace rexc::js {
using namespace facebook::jsi;
namespace {
inline void appendUtf8(std::string& out, uint32_t cp) {
  if (cp < 0x80) {
    out.push_back(static_cast<char>(cp));
  } else if (cp < 0x800) {
    out.push_back(static_cast<char>(0xC0 | (cp >> 6)));
    out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
  } else if (cp < 0x10000) {
    out.push_back(static_cast<char>(0xE0 | (cp >> 12)));
    out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
    out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
  } else {
    out.push_back(static_cast<char>(0xF0 | (cp >> 18)));
    out.push_back(static_cast<char>(0x80 | ((cp >> 12) & 0x3F)));
    out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
    out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
  }
}

// Empties a scratch string for reuse, without the memory of one large string kept for good.
template <typename Text>
void recycle(Text& text) {
  if (text.capacity() > Scope::kScratchLimit) {
    Text().swap(text);
  } else {
    text.clear();
  }
}

// How many units from `data` are ASCII, counted in whole blocks, which the compiler checks with vector instructions.
template <typename Unit>
size_t asciiRun(const Unit* data, size_t len) {
  constexpr size_t block = 16;
  size_t run = 0;
  while (run + block <= len) {
    Unit bits = 0;
    for (size_t i = 0; i < block; ++i) bits |= data[run + i];
    if (bits >= 0x80) break;
    run += block;
  }
  return run;
}

// Appends the ASCII run at `data`, whose length it returns: most text is one, and unit by unit it costs far more.
template <typename Unit, typename Out>
size_t appendAsciiRun(const Unit* data, size_t len, Out& out) {
  const size_t run = asciiRun(data, len);
  if (run) {
    const size_t at = out.size();
    out.resize(at + run);
    auto* to = out.data() + at;
    for (size_t i = 0; i < run; ++i) to[i] = static_cast<typename Out::value_type>(data[i]);
  }
  return run;
}

void utf8ToUtf16(const uint8_t* data, size_t len, std::u16string& out) {
  recycle(out);
  out.reserve(len);
  size_t i = 0;
  while (i < len) {
    uint8_t b0 = data[i];
    if (b0 < 0x80) {
      if (size_t run = appendAsciiRun(data + i, len - i, out)) {
        i += run;
        continue;
      }
      out.push_back(static_cast<char16_t>(b0));
      ++i;
    } else if ((b0 & 0xE0) == 0xC0 && i + 1 < len) {
      uint32_t cp = ((b0 & 0x1F) << 6) | (data[i + 1] & 0x3F);
      out.push_back(static_cast<char16_t>(cp));
      i += 2;
    } else if ((b0 & 0xF0) == 0xE0 && i + 2 < len) {
      uint32_t cp = ((b0 & 0x0F) << 12) | ((data[i + 1] & 0x3F) << 6) | (data[i + 2] & 0x3F);
      out.push_back(static_cast<char16_t>(cp));
      i += 3;
    } else if ((b0 & 0xF8) == 0xF0 && i + 3 < len) {
      uint32_t cp = ((b0 & 0x07) << 18) | ((data[i + 1] & 0x3F) << 12) |
                    ((data[i + 2] & 0x3F) << 6) | (data[i + 3] & 0x3F);
      cp -= 0x10000;
      out.push_back(static_cast<char16_t>(0xD800 | (cp >> 10)));
      out.push_back(static_cast<char16_t>(0xDC00 | (cp & 0x3FF)));
      i += 4;
    } else {
      out.push_back(0xFFFD);
      ++i;
    }
  }
}
}  // namespace

bool readString(RexcJsCall* c, RexcJsHandle h, RexcJsSpan* out, bool* wide) {
  if (!value(h).isString()) return false;
  auto s = value(h).getString(c->rt);
  auto& storage = c->scope.scratch;
  recycle(storage);
  char16_t pending_high = 0;
  auto copy = [&](bool narrow, const void* data, size_t count) {
    if (narrow) {
      if (pending_high) {
        appendUtf8(storage, 0xFFFD);
        pending_high = 0;
      }
      storage.append(static_cast<const char*>(data), count);
      return;
    }
    const auto* units = static_cast<const char16_t*>(data);
    storage.reserve(storage.size() + count);
    for (size_t i = 0; i < count; ++i) {
      char16_t u = units[i];
      if (pending_high) {
        if (u >= 0xDC00 && u <= 0xDFFF) {
          uint32_t cp = 0x10000 + ((static_cast<uint32_t>(pending_high - 0xD800) << 10) |
                                   static_cast<uint32_t>(u - 0xDC00));
          appendUtf8(storage, cp);
          pending_high = 0;
          continue;
        }
        appendUtf8(storage, 0xFFFD);
        pending_high = 0;
      }
      if (u < 0x80) {
        if (size_t run = appendAsciiRun(units + i, count - i, storage)) {
          i += run - 1;
          continue;
        }
        storage.push_back(static_cast<char>(u));
      } else if (u >= 0xD800 && u <= 0xDBFF) {
        pending_high = u;
      } else if (u >= 0xDC00 && u <= 0xDFFF) {
        appendUtf8(storage, 0xFFFD);
      } else {
        appendUtf8(storage, u);
      }
    }
  };
  s.getStringData(c->rt, copy);
  if (pending_high) appendUtf8(storage, 0xFFFD);
  *wide = false;
  *out = {reinterpret_cast<const uint8_t*>(storage.data()), storage.size()};
  return true;
}

RexcJsHandle makeString(RexcJsCall* c, RexcJsSpan s, bool ascii) {
  if (ascii) {
    return c->keep(String::createFromAscii(c->rt, reinterpret_cast<const char*>(s.data), s.len));
  }
  auto& wide = c->scope.wide;
  utf8ToUtf16(s.data, s.len, wide);
  return c->keep(String::createFromUtf16(c->rt, wide.data(), wide.size()));
}

}  // namespace rexc::js
