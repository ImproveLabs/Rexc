import Foundation
import RexcCore
import Testing

/// Rexc's Apple codec uses native UTF-8 strings (Int32 byte length + UTF-8 bytes) alongside Expo's little-endian scalar/collection layout.
let appleGolden =
  "0700000005000000706c61696e01000000000000f83f00000000000000c00a00000068c3a96c6c6f20e29c93"
  + "020000000100000000000000feffffffffffffff000100000000000000000008400000000000001040010000803e"

func bytes(hex: String) -> [UInt8] {
  var result: [UInt8] = []
  var index = hex.startIndex
  while index < hex.endIndex {
    let next = hex.index(index, offsetBy: 2)
    result.append(UInt8(hex[index..<next], radix: 16)!)
    index = next
  }
  return result
}

func encodeExpected() -> [UInt8] {
  var writer = RexcWriter()
  Int32(7).rexcEncode(into: &writer)
  "plain".rexcEncode(into: &writer)
  true.rexcEncode(into: &writer)
  1.5.rexcEncode(into: &writer)
  (-2.0).rexcEncode(into: &writer)
  "héllo ✓".rexcEncode(into: &writer)
  [Int64(1), -2].rexcEncode(into: &writer)
  String?.none.rexcEncode(into: &writer)
  Int32(1).rexcEncode(into: &writer)
  3.0.rexcEncode(into: &writer)
  4.0.rexcEncode(into: &writer)
  true.rexcEncode(into: &writer)
  Float(0.25).rexcEncode(into: &writer)
  var buffer = rexc_buf()
  writer.finish(into: &buffer)
  defer { free(buffer.ptr) }
  return Array(UnsafeBufferPointer(start: buffer.ptr, count: buffer.len))
}

@Test func swiftWritesTheBytesOfTheAppleCodec() {
  #expect(encodeExpected() == bytes(hex: appleGolden))
}

@Test func swiftReadsTheBytesOfTheAppleCodec() throws {
  let golden = bytes(hex: appleGolden)
  try golden.withUnsafeBytes { (raw: UnsafeRawBufferPointer) throws -> Void in
    var reader = RexcReader(raw.baseAddress, raw.count)
    let count = try Int32(rexcFrom: &reader)
    let label = try String(rexcFrom: &reader)
    let hasPoint = try Bool(rexcFrom: &reader)
    let x = try Double(rexcFrom: &reader)
    let y = try Double(rexcFrom: &reader)
    let accented = try String(rexcFrom: &reader)
    let longs = try [Int64](rexcFrom: &reader)
    let missing = try String?(rexcFrom: &reader)
    let member = try Int32(rexcFrom: &reader)
    let atX = try Double(rexcFrom: &reader)
    let atY = try Double(rexcFrom: &reader)
    let flag = try Bool(rexcFrom: &reader)
    let quarter = try Float(rexcFrom: &reader)
    #expect(count == 7 && label == "plain" && hasPoint && x == 1.5 && y == -2)
    #expect(accented == "héllo ✓")
    #expect(longs == [1, -2] && missing == nil)
    #expect(member == 1 && atX == 3 && atY == 4 && flag && quarter == 0.25)
    var ended = false
    do { _ = try Int32(rexcFrom: &reader) } catch { ended = true }
    #expect(ended)
  }
}

/// The cases where Rexc's old Apple layout (LEB128 counts, UTF-8 strings) and Expo's differ, byte for byte.
@Test func countsAndStringsUseExposPrefixes() {
  func encoded(_ encode: (inout RexcWriter) -> Void) -> [UInt8] {
    var writer = RexcWriter()
    encode(&writer)
    var buffer = rexc_buf()
    writer.finish(into: &buffer)
    defer { free(buffer.ptr) }
    return Array(UnsafeBufferPointer(start: buffer.ptr, count: buffer.len))
  }
  #expect(encoded { "Rex".rexcEncode(into: &$0) } == [3, 0, 0, 0, 0x52, 0x65, 0x78])
  #expect(encoded { "é".rexcEncode(into: &$0) } == [2, 0, 0, 0, 0xc3, 0xa9])
  #expect(encoded { Data([1, 2]).rexcEncode(into: &$0) } == [2, 0, 0, 0, 1, 2])
  #expect(encoded { [Int32(5)].rexcEncode(into: &$0) } == [1, 0, 0, 0, 5, 0, 0, 0])
  #expect(encoded { ["k": true].rexcEncode(into: &$0) } == [1, 0, 0, 0, 1, 0, 0, 0, 0x6b, 1])
}

@Test func aCountLargerThanTheBytesLeftIsAnErrorNotAnAllocation() {
  let bytes: [UInt8] = [0xff, 0xff, 0xff, 0x7f, 1]
  var failed = false
  bytes.withUnsafeBytes { raw in
    var reader = RexcReader(raw.baseAddress, raw.count)
    do { _ = try [UInt8](rexcFrom: &reader) } catch { failed = true }
  }
  #expect(failed)
}

@Test func contiguousArraysLargeDataAndStackScratchRoundTrip() throws {
  let ints: [Int32] = [1, -2, 3, 1024, -999999]
  let doubles: [Double] = [0.0, 1.5, -42.25, .pi]
  let largeData = Data((0..<5000).map { UInt8($0 & 0xff) })
  let ascii = "hello_rexc_fast_path"
  let unicode = "héllo 🚀 世界"

  var out = rexc_buf()
  withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 256) { scratch in
    var writer = RexcWriter(stackScratch: scratch)
    ints.rexcEncode(into: &writer)
    doubles.rexcEncode(into: &writer)
    ascii.rexcEncode(into: &writer)
    unicode.rexcEncode(into: &writer)
    largeData.rexcEncode(into: &writer)
    writer.finish(into: &out)
  }
  defer { free(out.ptr) }

  var reader = RexcReader(out.ptr, out.len)
  #expect(try [Int32](rexcFrom: &reader) == ints)
  #expect(try [Double](rexcFrom: &reader) == doubles)
  #expect(try String(rexcFrom: &reader) == ascii)
  #expect(try String(rexcFrom: &reader) == unicode)
  #expect(try Data(rexcFrom: &reader) == largeData)
}

@Test func jsOptionOrderedMapAndJsonValueRoundTrip() throws {
  func roundTrip<T: RexcCodable & Equatable>(_ value: T) throws -> (T, [UInt8]) {
    var writer = RexcWriter()
    value.rexcEncode(into: &writer)
    var buffer = rexc_buf()
    writer.finish(into: &buffer)
    defer { free(buffer.ptr) }
    let encoded = Array(UnsafeBufferPointer(start: buffer.ptr, count: buffer.len))
    var reader = RexcReader(buffer.ptr, buffer.len)
    return (try T(rexcFrom: &reader), encoded)
  }

  let (u, uBytes) = try roundTrip(JsOption<Int32>.undefined)
  let (n, nBytes) = try roundTrip(JsOption<Int32>.null)
  let (v, vBytes) = try roundTrip(JsOption<Int32>.value(42))
  #expect(u == .undefined && uBytes == [0])
  #expect(n == .null && nBytes == [1])
  #expect(v == .value(42) && vBytes == [2, 42, 0, 0, 0])

  var badTag = false
  [UInt8(9)].withUnsafeBytes { raw in
    var reader = RexcReader(raw.baseAddress, raw.count)
    do { _ = try JsOption<Int32>(rexcFrom: &reader) } catch { badTag = true }
  }
  #expect(badTag)

  let ordered = OrderedMap<Int32>([
    (key: "z", value: 1),
    (key: "__proto__", value: 20),
    (key: "0", value: 3),
    (key: "a", value: 4),
  ])
  let (decodedMap, _) = try roundTrip(ordered)
  #expect(decodedMap == ordered)
  #expect(decodedMap.entries.map(\.key) == ["z", "__proto__", "0", "a"])

  let json: JsonValue = .object(
    OrderedMap([
      (key: "u", value: .undefined),
      (key: "n", value: .null),
      (key: "__proto__", value: .bool(true)),
      (key: "x", value: .number(1.5)),
      (key: "s", value: .string("hi")),
      (key: "arr", value: .array([.undefined, .null])),
    ]))
  let (decodedJson, _) = try roundTrip(json)
  #expect(decodedJson == json)
}

@Test func invalidUTF8IsRepairedNotKept() throws {
  // Longer than a small string (15 bytes), and as one.
  for text in ["ab", "abcdefghijklmnopqrstuvwxyz"] {
    let encoded = [UInt8(text.utf8.count + 2), 0, 0, 0] + Array(text.utf8) + [0xff, 0xc3]
    let decoded = try encoded.withUnsafeBytes { raw throws -> String in
      var reader = RexcReader(raw.baseAddress, raw.count)
      return try String(rexcFrom: &reader)
    }
    #expect(decoded == text + "\u{fffd}\u{fffd}")
    #expect(String(validating: decoded.utf8, as: UTF8.self) != nil)
  }
}

/// SplitMix64, so that a failure's seed makes the same bytes again.
struct SeededGenerator: RandomNumberGenerator {
  var state: UInt64
  mutating func next() -> UInt64 {
    state &+= 0x9e37_79b9_7f4a_7c15
    var z = state
    z = (z ^ (z >> 30)) &* 0xbf58_476d_1ce4_e5b9
    z = (z ^ (z >> 27)) &* 0x94d0_49bb_1331_11eb
    return z ^ (z >> 31)
  }
}

func randomJson(_ random: inout SeededGenerator, depth: Int = 0) -> JsonValue {
  func text() -> String {
    String((0..<Int.random(in: 0...20, using: &random)).map { _ in "aZ0é漢🚀\0\n".randomElement(using: &random)! })
  }
  switch Int.random(in: 0...(depth < 4 ? 6 : 4), using: &random) {
  case 0: return .undefined
  case 1: return .null
  case 2: return .bool(Bool.random(using: &random))
  case 3: return .number(Double.random(in: -1e9...1e9, using: &random))
  case 4: return .string(text())
  case 5: return .array((0..<Int.random(in: 0...4, using: &random)).map { _ in randomJson(&random, depth: depth + 1) })
  default:
    return .object(
      OrderedMap(
        (0..<Int.random(in: 0...4, using: &random)).map { _ in
          (key: text(), value: randomJson(&random, depth: depth + 1))
        }))
  }
}

/// Random values come back as they were, and cut or damaged bytes are an error or another value, never a crash.
@Test(arguments: UInt64(0)..<300)
func randomAndDamagedBytesNeverCrashTheReader(seed: UInt64) throws {
  func decode<T: RexcDecodable>(_: T.Type, _ encoded: [UInt8]) throws -> T {
    // An exact allocation, so that a sanitizer sees a read past the end.
    let copy = UnsafeMutableRawBufferPointer.allocate(byteCount: encoded.count, alignment: 1)
    defer { copy.deallocate() }
    copy.copyBytes(from: encoded)
    var reader = RexcReader(copy.baseAddress, copy.count)
    return try T(rexcFrom: &reader)
  }
  var random = SeededGenerator(state: seed)
  let value = randomJson(&random)
  var writer = RexcWriter()
  value.rexcEncode(into: &writer)
  var buffer = rexc_buf()
  writer.finish(into: &buffer)
  defer { free(buffer.ptr) }
  let encoded = Array(UnsafeBufferPointer(start: buffer.ptr, count: buffer.len))
  #expect(try decode(JsonValue.self, encoded) == value)

  for end in 0..<encoded.count {
    #expect(throws: RexcDecodeError.self) { try decode(JsonValue.self, Array(encoded[..<end])) }
  }
  for _ in 0..<50 {
    var damaged = encoded
    for _ in 0...Int.random(in: 0...3, using: &random) {
      damaged[Int.random(in: 0..<damaged.count, using: &random)] = UInt8.random(in: 0...255, using: &random)
    }
    _ = try? decode(JsonValue.self, damaged)
    _ = try? decode(String.self, damaged)
    _ = try? decode([Double].self, damaged)
    _ = try? decode([String: [Int32]?].self, damaged)
    _ = try? decode(OrderedMap<Data>.self, damaged)
    _ = try? decode(Set<String>.self, damaged)
  }
}
