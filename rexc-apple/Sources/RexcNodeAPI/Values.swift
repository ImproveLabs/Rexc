// Swift's types as JavaScript values in Node-API, following Expo Modules 2.0 (`expo-modules-jsi`,
// `JavaScriptCodable+*.swift`), so a module looks the same from Bun or Node as from Hermes:
//
// | Swift | JavaScript out | JavaScript in |
// |---|---|---|
// | Bool | boolean | boolean |
// | Int8…Int32, UInt8…UInt32 | number | integral number in range |
// | Int, UInt | number (throws beyond 2^53) | integral number or bigint in range |
// | Int64, UInt64 | bigint | integral number or bigint in range |
// | Float, Double | number | number |
// | String | string | string |
// | Data | Uint8Array (copy) | Uint8Array |
// | URL | string (absolute) | string |
// | Date | Date | Date, number of ms, or a string for `Date.parse` |
// | T? | null when nil | null or undefined is nil |
// | [T] | Array | Array, or one value (Expo's "arrayized" value) |
// | Set<T> | Set | Set, Array or one value |
// | [String: V] | plain object | object (own enumerable string keys) |
// | @RexcRecord | plain object, every field | object; a missing optional field is nil |
// | RexcEnum | its raw value | its raw value, checked against the cases (RexcCore) |
//
// The scalars and String are `@inlinable`, so the generated code of a module specializes them.

@_exported import RexcCNodeAPI
import Foundation
import RexcCore

// MARK: - Helpers

/// A Node-API call failed: make sure JavaScript has an exception to throw, and unwind.
@usableFromInline
func pending(_ env: OpaquePointer) -> RexcNodeError {
  var info: UnsafePointer<napi_extended_error_info>?
  napi_get_last_error_info(env, &info)
  let message = info?.pointee.error_message.map { String(cString: $0) } ?? "a Node-API call failed"
  var isPending = false
  napi_is_exception_pending(env, &isPending)
  if !isPending { napi_throw_error(env, "ERR_REXC_NAPI", "rexc-node: \(message)") }
  return .pending
}

@inlinable @inline(__always)
func made(_ env: OpaquePointer, _ status: napi_status) throws(RexcNodeError) {
  if status != napi_ok { throw pending(env) }
}

@inlinable @inline(__always)
func typeOf(_ env: OpaquePointer, _ value: OpaquePointer) -> napi_valuetype {
  var kind = napi_undefined
  napi_typeof(env, value, &kind)
  return kind
}

@usableFromInline
func castError(_ expected: String) -> RexcNodeError {
  RexcNodeError(.type, code: "ERR_ARGUMENT_CAST", "must be \(expected)")
}

/// `-128`, not `-128.0`.
@usableFromInline
func describe(_ number: Double) -> String {
  if number.rounded() == number, abs(number) < 1e18 { return String(Int64(number)) }
  return "\(number)"
}

@usableFromInline
func global(_ env: OpaquePointer, _ path: String...) throws(RexcNodeError) -> OpaquePointer {
  var value: OpaquePointer?
  try made(env, napi_get_global(env, &value))
  for name in path {
    var next: OpaquePointer?
    try made(env, napi_get_named_property(env, value, name, &next))
    value = next
  }
  return value!
}

@usableFromInline
func callFunction(_ env: OpaquePointer, _ function: OpaquePointer, _ arguments: [OpaquePointer]) throws(RexcNodeError) -> OpaquePointer {
  var undefined: OpaquePointer?
  napi_get_undefined(env, &undefined)
  var result: OpaquePointer?
  let status = arguments.withUnsafeBufferPointer { buffer in
    buffer.withMemoryRebound(to: OpaquePointer?.self) { napi_call_function(env, undefined, function, buffer.count, $0.baseAddress, &result) }
  }
  try made(env, status)
  return result!
}

/// Optional accepts `undefined`: a missing record field or trailing argument of this type is nil.
@usableFromInline
protocol _RexcNodeOptional {}
extension Optional: _RexcNodeOptional {}

// MARK: - Scalars

extension Bool: RexcNodeRepresentable {
  @inlinable
  public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Bool {
    var result = false
    guard napi_get_value_bool(env, value, &result) == napi_ok else { throw castError("a boolean") }
    return result
  }

  @inlinable
  public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    var value: OpaquePointer?
    try made(env, napi_get_boolean(env, self, &value))
    return value!
  }
}

@inlinable @inline(__always)
func number(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Double {
  var result = 0.0
  guard napi_get_value_double(env, value, &result) == napi_ok else { throw castError("a number") }
  return result
}

@inlinable @inline(__always)
func smallInteger(_ value: OpaquePointer, _ env: OpaquePointer, _ min: Double, _ max: Double) throws(RexcNodeError) -> Int64 {
  let number = try number(value, env)
  guard number.rounded() == number, number >= min, number <= max else {
    throw RexcNodeError(.range, code: "ERR_INTEGER_OUT_OF_RANGE", "must be an integer from \(describe(min)) to \(describe(max)), not \(describe(number))")
  }
  return Int64(number)
}

@inlinable @inline(__always)
func signedWide(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Int64 {
  var result = 0.0
  if napi_get_value_double(env, value, &result) == napi_ok {
    guard result.rounded() == result, result >= -9.223372036854776e18, result < 9.223372036854776e18 else {
      throw RexcNodeError(.range, code: "ERR_INTEGER_OUT_OF_RANGE", "must be an integer, not \(describe(result))")
    }
    return Int64(result)
  }
  var wide: Int64 = 0
  var lossless = false
  guard napi_get_value_bigint_int64(env, value, &wide, &lossless) == napi_ok else { throw castError("a number or a bigint") }
  guard lossless else { throw RexcNodeError(.range, code: "ERR_INTEGER_OUT_OF_RANGE", "doesn't fit in 64 bits") }
  return wide
}

@inlinable @inline(__always)
func unsignedWide(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> UInt64 {
  var result = 0.0
  if napi_get_value_double(env, value, &result) == napi_ok {
    guard result.rounded() == result, result >= 0, result < 1.8446744073709552e19 else {
      throw RexcNodeError(.range, code: "ERR_INTEGER_OUT_OF_RANGE", "must be a non-negative integer, not \(describe(result))")
    }
    return UInt64(result)
  }
  var wide: UInt64 = 0
  var lossless = false
  guard napi_get_value_bigint_uint64(env, value, &wide, &lossless) == napi_ok else { throw castError("a number or a bigint") }
  guard lossless else { throw RexcNodeError(.range, code: "ERR_INTEGER_OUT_OF_RANGE", "doesn't fit in 64 unsigned bits") }
  return wide
}

@inlinable @inline(__always)
func int32Value(_ env: OpaquePointer, _ number: Int32) throws(RexcNodeError) -> OpaquePointer {
  var value: OpaquePointer?
  try made(env, napi_create_int32(env, number, &value))
  return value!
}

@inlinable @inline(__always)
func uint32Value(_ env: OpaquePointer, _ number: UInt32) throws(RexcNodeError) -> OpaquePointer {
  var value: OpaquePointer?
  try made(env, napi_create_uint32(env, number, &value))
  return value!
}

@inlinable @inline(__always)
func doubleValue(_ env: OpaquePointer, _ number: Double) throws(RexcNodeError) -> OpaquePointer {
  var value: OpaquePointer?
  try made(env, napi_create_double(env, number, &value))
  return value!
}

extension Int8: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Int8 {
    Int8(try smallInteger(value, env, -128, 127))
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer { try int32Value(env, Int32(self)) }
}

extension Int16: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Int16 {
    Int16(try smallInteger(value, env, -32768, 32767))
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer { try int32Value(env, Int32(self)) }
}

extension Int32: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Int32 {
    Int32(try smallInteger(value, env, -2147483648, 2147483647))
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer { try int32Value(env, self) }
}

extension UInt8: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> UInt8 {
    UInt8(try smallInteger(value, env, 0, 255))
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer { try uint32Value(env, UInt32(self)) }
}

extension UInt16: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> UInt16 {
    UInt16(try smallInteger(value, env, 0, 65535))
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer { try uint32Value(env, UInt32(self)) }
}

extension UInt32: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> UInt32 {
    UInt32(try smallInteger(value, env, 0, 4294967295))
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer { try uint32Value(env, self) }
}

extension Int: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Int {
    Int(try signedWide(value, env))
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    guard abs(Double(self)) <= 9007199254740991 else {
      throw RexcNodeError(.range, code: "ERR_INTEGER_OUT_OF_RANGE", "the Int \(self) is beyond JavaScript's safe integers (Expo throws too; use Int64 for a bigint)")
    }
    var value: OpaquePointer?
    try made(env, napi_create_int64(env, Int64(self), &value))
    return value!
  }
}

extension UInt: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> UInt {
    UInt(try unsignedWide(value, env))
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    guard Double(self) <= 9007199254740991 else {
      throw RexcNodeError(.range, code: "ERR_INTEGER_OUT_OF_RANGE", "the UInt \(self) is beyond JavaScript's safe integers (Expo throws too; use UInt64 for a bigint)")
    }
    return try doubleValue(env, Double(self))
  }
}

extension Int64: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Int64 {
    try signedWide(value, env)
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    var value: OpaquePointer?
    try made(env, napi_create_bigint_int64(env, self, &value))
    return value!
  }
}

extension UInt64: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> UInt64 {
    try unsignedWide(value, env)
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    var value: OpaquePointer?
    try made(env, napi_create_bigint_uint64(env, self, &value))
    return value!
  }
}

extension Double: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Double {
    try number(value, env)
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer { try doubleValue(env, self) }
}

extension Float: RexcNodeRepresentable {
  @inlinable public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Float {
    Float(try number(value, env))
  }
  @inlinable public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer { try doubleValue(env, Double(self)) }
}

// MARK: - Strings, bytes, URLs, dates

extension String: RexcNodeRepresentable {
  @inlinable
  public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> String {
    // Single-pass stack read for strings <= 255 UTF-8 bytes (avoids 2-pass N-API probe).
    var inlineWritten = 0
    var inlineStatus = napi_ok
    let inlineStr: String? = withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 256) { buf in
      inlineStatus = buf.withMemoryRebound(to: CChar.self) {
        napi_get_value_string_utf8(env, value, $0.baseAddress, 256, &inlineWritten)
      }
      guard inlineStatus == napi_ok else { return nil }
      if inlineWritten < 255 {
        return inlineWritten == 0 ? "" : String(decoding: buf[..<inlineWritten], as: UTF8.self)
      }
      return nil
    }
    if inlineStatus != napi_ok { throw castError("a string") }
    if let inlineStr { return inlineStr }
    var length = 0
    guard napi_get_value_string_utf8(env, value, nil, 0, &length) == napi_ok else { throw castError("a string") }
    if length == 0 { return "" }
    var status = napi_ok
    // Node-API writes a terminating NUL after the bytes; the string ends before it.
    let result = String(unsafeUninitializedCapacity: length + 1) { buffer in
      var written = 0
      status = buffer.withMemoryRebound(to: CChar.self) { napi_get_value_string_utf8(env, value, $0.baseAddress, length + 1, &written) }
      return written
    }
    try made(env, status)
    return result
  }

  @inlinable
  public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    var text = self
    var value: OpaquePointer?
    let status = text.withUTF8 { bytes in
      let ptr = UnsafeRawPointer(bytes.baseAddress)?.assumingMemoryBound(to: CChar.self)
      if _rexcIsASCII(bytes) {
        return napi_create_string_latin1(env, ptr, bytes.count, &value)
      }
      return napi_create_string_utf8(env, ptr, bytes.count, &value)
    }
    try made(env, status)
    return value!
  }
}

extension Data: RexcNodeRepresentable {
  public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Data {
    var isTypedArray = false
    try made(env, napi_is_typedarray(env, value, &isTypedArray))
    guard isTypedArray else { throw castError("a Uint8Array") }
    var kind = napi_int8_array
    var length = 0
    var data: UnsafeMutableRawPointer?
    try made(env, napi_get_typedarray_info(env, value, &kind, &length, &data, nil, nil))
    guard kind == napi_uint8_array else { throw castError("a Uint8Array") }
    return length == 0 ? Data() : Data(bytes: data!, count: length)
  }

  public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    var data: UnsafeMutableRawPointer?
    var buffer: OpaquePointer?
    try made(env, napi_create_arraybuffer(env, count, &data, &buffer))
    if count > 0 { copyBytes(to: data!.assumingMemoryBound(to: UInt8.self), count: count) }
    var value: OpaquePointer?
    try made(env, napi_create_typedarray(env, napi_uint8_array, count, buffer, 0, &value))
    return value!
  }
}

extension URL: RexcNodeRepresentable {
  public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> URL {
    let text = try String._rexcNodeDecode(value, env)
    guard let url = URL(string: text) else { throw castError("a URL") }
    return url
  }

  public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    try absoluteString._rexcNodeEncode(env)
  }
}

extension Date: RexcNodeRepresentable {
  public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Date {
    var isDate = false
    try made(env, napi_is_date(env, value, &isDate))
    var milliseconds = 0.0
    if isDate {
      try made(env, napi_get_date_value(env, value, &milliseconds))
    } else {
      switch typeOf(env, value) {
      case napi_number: milliseconds = try number(value, env)
      case napi_string: milliseconds = try number(try callFunction(env, try global(env, "Date", "parse"), [value]), env)
      default: throw castError("a Date, a number of milliseconds or a date string")
      }
    }
    guard milliseconds.isFinite else { throw RexcNodeError(.range, code: "ERR_INVALID_DATE", "is not a valid date") }
    return Date(timeIntervalSince1970: milliseconds / 1000)
  }

  public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    var value: OpaquePointer?
    // Rounded to the millisecond (Swift keeps a Date relative to 2001; Expo truncates).
    try made(env, napi_create_date(env, (timeIntervalSince1970 * 1000).rounded(), &value))
    return value!
  }
}

// MARK: - Containers

extension Optional: RexcNodeRepresentable where Wrapped: RexcNodeRepresentable {
  @inlinable
  public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Wrapped? {
    let kind = typeOf(env, value)
    if kind == napi_undefined || kind == napi_null { return nil }
    return try Wrapped._rexcNodeDecode(value, env)
  }

  @inlinable
  public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    guard let self else {
      var value: OpaquePointer?
      napi_get_null(env, &value)
      return value!
    }
    return try self._rexcNodeEncode(env)
  }
}

/// The elements of an Array, of a Set (by `Array.from`), or Expo's arrayized single value.
@usableFromInline
func elements<Element: RexcNodeRepresentable>(_ value: OpaquePointer, _ env: OpaquePointer, acceptsSet: Bool) throws(RexcNodeError) -> [Element] {
  var array = value
  var isArray = false
  try made(env, napi_is_array(env, value, &isArray))
  if !isArray, acceptsSet, typeOf(env, value) == napi_object {
    var isSet = false
    try made(env, napi_instanceof(env, value, try global(env, "Set"), &isSet))
    if isSet {
      array = try callFunction(env, try global(env, "Array", "from"), [value])
      isArray = true
    }
  }
  guard isArray else {
    do {
      return [try Element._rexcNodeDecode(value, env)]
    } catch {
      throw error.at("element 0")
    }
  }
  var count: UInt32 = 0
  try made(env, napi_get_array_length(env, array, &count))
  var result: [Element] = []
  result.reserveCapacity(Int(count))
  for index in 0..<count {
    var element: OpaquePointer?
    try made(env, napi_get_element(env, array, index, &element))
    do {
      result.append(try Element._rexcNodeDecode(element!, env))
    } catch {
      throw error.at("element \(index)")
    }
  }
  return result
}

@usableFromInline
func array(_ env: OpaquePointer, _ values: some Collection<some RexcNodeRepresentable>) throws(RexcNodeError) -> OpaquePointer {
  var array: OpaquePointer?
  try made(env, napi_create_array_with_length(env, values.count, &array))
  var index: UInt32 = 0
  for element in values {
    try made(env, napi_set_element(env, array, index, try element._rexcNodeEncode(env)))
    index += 1
  }
  return array!
}

extension Array: RexcNodeRepresentable where Element: RexcNodeRepresentable {
  public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> [Element] {
    try elements(value, env, acceptsSet: false)
  }

  public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    try array(env, self)
  }
}

extension Set: RexcNodeRepresentable where Element: RexcNodeRepresentable {
  public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Set<Element> {
    Set(try elements(value, env, acceptsSet: true) as [Element])
  }

  public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    var array: OpaquePointer? = try RexcNodeAPI.array(env, self)
    var value: OpaquePointer?
    try made(env, napi_new_instance(env, try global(env, "Set"), 1, &array, &value))
    return value!
  }
}

extension Dictionary: RexcNodeRepresentable where Key == String, Value: RexcNodeRepresentable {
  public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> [String: Value] {
    guard typeOf(env, value) == napi_object else { throw castError("an object") }
    var keys: OpaquePointer?
    try made(env, napi_get_all_property_names(
      env, value, napi_key_own_only, napi_key_filter(rawValue: napi_key_enumerable.rawValue | napi_key_skip_symbols.rawValue),
      napi_key_numbers_to_strings, &keys))
    var count: UInt32 = 0
    try made(env, napi_get_array_length(env, keys, &count))
    var result: [String: Value] = [:]
    result.reserveCapacity(Int(count))
    for index in 0..<count {
      var key: OpaquePointer?
      try made(env, napi_get_element(env, keys, index, &key))
      let name = try String._rexcNodeDecode(key!, env)
      var element: OpaquePointer?
      try made(env, napi_get_property(env, value, key, &element))
      do {
        result[name] = try Value._rexcNodeDecode(element!, env)
      } catch {
        throw error.at("key '\(name)'")
      }
    }
    return result
  }

  public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
    var object: OpaquePointer?
    try made(env, napi_create_object(env, &object))
    for (key, value) in self {
      try made(env, napi_set_property(env, object, try key._rexcNodeEncode(env), try value._rexcNodeEncode(env)))
    }
    return object!
  }
}

// MARK: - Records

/// A record's object, for the code `@RexcRecord` generates.
public struct RexcNodeObject {
  public let value: OpaquePointer
  @usableFromInline let env: OpaquePointer
  @usableFromInline let record: String

  /// The object JavaScript passed as the record `record`.
  @inlinable
  public init(_ value: OpaquePointer, _ env: OpaquePointer, record: String) throws(RexcNodeError) {
    guard typeOf(env, value) == napi_object else { throw castError("a \(record) object") }
    self.value = value
    self.env = env
    self.record = record
  }

  /// A new object for the record `record`.
  @inlinable
  public init(_ env: OpaquePointer, record: String) throws(RexcNodeError) {
    var object: OpaquePointer?
    try made(env, napi_create_object(env, &object))
    self.value = object!
    self.env = env
    self.record = record
  }

  @inlinable
  public func field<T: RexcNodeRepresentable>(_ name: StaticString, _ type: T.Type, hasDefault: Bool) throws(RexcNodeError) -> T {
    var element: OpaquePointer?
    try made(env, napi_get_named_property(env, value, UnsafeRawPointer(name.utf8Start).assumingMemoryBound(to: CChar.self), &element))
    if typeOf(env, element!) == napi_undefined, !(T.self is any _RexcNodeOptional.Type) {
      throw missing(hasDefault: hasDefault).at("field '\(name)'")
    }
    do {
      return try T._rexcNodeDecode(element!, env)
    } catch {
      throw error.at("field '\(name)'")
    }
  }

  @usableFromInline
  func missing(hasDefault: Bool) -> RexcNodeError {
    let detail = hasDefault ? " (Swift gives it a default value, but JavaScript must pass it, as with Expo's records)" : ""
    return RexcNodeError(.type, code: "ERR_MISSING_FIELD", "of \(record) is required\(detail)")
  }

  @inlinable
  public func set<T: RexcNodeRepresentable>(_ name: StaticString, _ field: T) throws(RexcNodeError) {
    let encoded = try field._rexcNodeEncode(env)
    try made(env, napi_set_named_property(env, value, UnsafeRawPointer(name.utf8Start).assumingMemoryBound(to: CChar.self), encoded))
  }

  /// Constructs a JS record object in one call via a per-env cached JS literal factory, preserving a monomorphic
  /// hidden class and avoiding N separate `napi_set_named_property` calls.
  @inlinable
  public static func makeRecord<T>(
    _ env: OpaquePointer,
    _ type: T.Type,
    fields: StaticString,
    count: Int,
    _ fill: (UnsafeMutableBufferPointer<OpaquePointer?>) throws(RexcNodeError) -> Void
  ) throws(RexcNodeError) -> OpaquePointer {
    let factory = try _rexcNodeRecordFactory(env, ObjectIdentifier(type), fields)
    return try withUnsafeTemporaryAllocation(of: OpaquePointer?.self, capacity: count) { args throws(RexcNodeError) in
      try fill(args)
      var undefined: OpaquePointer?
      napi_get_undefined(env, &undefined)
      var result: OpaquePointer?
      try made(env, napi_call_function(env, undefined, factory, count, args.baseAddress, &result))
      return result!
    }
  }
}
