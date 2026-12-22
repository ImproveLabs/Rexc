
// Added by Rexc's check-expo.mjs: what the real expo-modules-jsi and expo-modules-core have
// (`JavaScriptCodable+Primitives.swift`, `Enumerable.swift`) and the stand-in lacks.
extension Float: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .number }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> Float {
    guard let number = value.number else {
      throw DecodingError()
    }
    return Float(number)
  }

  public static func encode(_ value: Float, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    slot.emplaceStorage(.number(Double(value)))
  }
}

public protocol Enumerable: AnyArgument, CaseIterable, JavaScriptDecodable, JavaScriptEncodable {}

extension Enumerable where Self: RawRepresentable, RawValue: JavaScriptDecodable & JavaScriptEncodable {
  public static var decodableKinds: JavaScriptValueKinds { RawValue.decodableKinds }

  @JavaScriptActor
  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> Self {
    guard let result = Self(rawValue: try RawValue.decode(value, in: runtime)) else {
      throw DecodingError()
    }
    return result
  }

  @JavaScriptActor
  public static func encode(_ value: Self, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    try RawValue.encode(value.rawValue, into: slot, in: runtime)
  }
}

// The real `JavaScriptActor.assumeIsolated` (`JavaScriptActor.swift:26-50`) runs the body on the calling thread
// without a check.
extension JavaScriptActor {
  public static func assumeIsolated<T>(_ operation: @JavaScriptActor () throws -> T) rethrows -> T {
    typealias Nonisolated = () throws -> T
    return try withoutActuallyEscaping(operation) { operation in
      try unsafeBitCast(operation, to: Nonisolated.self)()
    }
  }
}

// Int32, UInt8 and UInt64 (expo-modules-jsi `JavaScriptCodable+Primitives.swift`), Data (`JavaScriptCodable+Data.swift`,
// a Uint8Array) and ArrayBuffer (expo-modules-core `ArrayBuffers/ArrayBuffer.swift`), which the RexcBuffer
// fixture and RexcCore's RexcBuffer conversion use. The stand-in values only need to compile and round-trip.
extension Int32: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .number }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> Int32 {
    guard let number = value.number else { throw DecodingError() }
    return Int32(number)
  }

  public static func encode(_ value: Int32, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    slot.emplaceStorage(.number(Double(value)))
  }
}

extension UInt8: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .number }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> UInt8 {
    guard let number = value.number else { throw DecodingError() }
    return UInt8(number)
  }

  public static func encode(_ value: UInt8, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    slot.emplaceStorage(.number(Double(value)))
  }
}

extension Int8: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .number }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> Int8 {
    guard let number = value.number else { throw DecodingError() }
    return Int8(number)
  }

  public static func encode(_ value: Int8, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    slot.emplaceStorage(.number(Double(value)))
  }
}

extension Int16: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .number }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> Int16 {
    guard let number = value.number else { throw DecodingError() }
    return Int16(number)
  }

  public static func encode(_ value: Int16, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    slot.emplaceStorage(.number(Double(value)))
  }
}

extension Int64: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .number }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> Int64 {
    guard let number = value.number else { throw DecodingError() }
    return Int64(number)
  }

  public static func encode(_ value: Int64, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    slot.emplaceStorage(.number(Double(value)))
  }
}

extension UInt: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .number }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> UInt {
    guard let number = value.number else { throw DecodingError() }
    return UInt(number)
  }

  public static func encode(_ value: UInt, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    slot.emplaceStorage(.number(Double(value)))
  }
}

extension UInt16: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .number }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> UInt16 {
    guard let number = value.number else { throw DecodingError() }
    return UInt16(number)
  }

  public static func encode(_ value: UInt16, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    slot.emplaceStorage(.number(Double(value)))
  }
}

extension UInt32: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .number }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> UInt32 {
    guard let number = value.number else { throw DecodingError() }
    return UInt32(number)
  }

  public static func encode(_ value: UInt32, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    slot.emplaceStorage(.number(Double(value)))
  }
}

extension UInt64: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .number }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> UInt64 {
    guard let number = value.number else { throw DecodingError() }
    return UInt64(number)
  }

  public static func encode(_ value: UInt64, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    slot.emplaceStorage(.number(Double(value)))
  }
}

extension Data: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .object }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> Data {
    throw DecodingError()
  }

  public static func encode(_ value: Data, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    slot.emplaceStorage(.array(value.map { .number(Double($0)) }))
  }
}

public final class ArrayBuffer: @unchecked Sendable {
  private let pointer: UnsafeMutableRawPointer
  public let byteLength: Int
  private let cleanup: () -> Void

  private init(pointer: UnsafeMutableRawPointer, count: Int, cleanup: @escaping () -> Void) {
    self.pointer = pointer
    self.byteLength = count
    self.cleanup = cleanup
  }

  deinit {
    cleanup()
  }

  public static func wrap(dataWithoutCopy data: UnsafeMutableRawBufferPointer, cleanup: @escaping () -> Void) throws -> ArrayBuffer {
    guard let base = data.baseAddress else { throw DecodingError() }
    return ArrayBuffer(pointer: base, count: data.count, cleanup: cleanup)
  }

  public func withUnsafeMutableBytes<R>(_ body: (UnsafeMutableRawBufferPointer) throws -> R) rethrows -> R {
    try body(UnsafeMutableRawBufferPointer(start: pointer, count: byteLength))
  }

  // The stand-in runtime holds the buffers JavaScript has, by a number in the object.
  nonisolated(unsafe) static var held: [Double: ArrayBuffer] = [:]
  nonisolated(unsafe) static var next: Double = 1

  /// JavaScript's garbage collector takes one.
  public static func collect(_ id: Double) { held[id] = nil }
}

extension ArrayBuffer: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .object }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> ArrayBuffer {
    guard let id = value.number, let buffer = held[id] else { throw DecodingError() }
    return buffer
  }

  public static func encode(_ value: ArrayBuffer, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    let id = next
    next += 1
    held[id] = value
    slot.emplaceStorage(.number(id))
  }
}

// A `SharedRef` crosses to JavaScript as Expo's shared object (expo-modules-core `SharedObjects/`), which the
// stand-in doesn't model: the fixture's platform-object members only need to compile here, and Rust calls them.
extension SharedRef: AnyArgument, JavaScriptEncodable, JavaScriptDecodable {
  public static var decodableKinds: JavaScriptValueKinds { .object }

  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> Self {
    throw DecodingError()
  }

  public static func encode(_ value: borrowing SharedRef<RefType>, into slot: borrowing JavaScriptValue.Slot, in runtime: borrowing JavaScriptRuntime) throws {
    throw DecodingError()
  }
}
