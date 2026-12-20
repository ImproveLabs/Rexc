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
