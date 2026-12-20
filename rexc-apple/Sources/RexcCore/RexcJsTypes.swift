import Foundation

/// Three-state optional matching JavaScript's `T | null | undefined` and Rust's `rexc::JsOption<T>`.
///
/// Unlike `Optional<T>` (which collapses `undefined` and `null` to `nil`), `JsOption<T>` keeps
/// `.undefined` distinct from `.null` and `.value(T)`.
/// Wire format: tag byte `0` = `.undefined`, `1` = `.null`, `2` = `.value` followed by payload.
public enum JsOption<T> {
  case undefined
  case null
  case value(T)

  public var isUndefined: Bool {
    if case .undefined = self { return true }
    return false
  }

  public var isNull: Bool {
    if case .null = self { return true }
    return false
  }

  public var optionalValue: T? {
    if case .value(let v) = self { return v }
    return nil
  }

  public static func fromOptional(_ value: T?) -> JsOption<T> {
    guard let value else { return .null }
    return .value(value)
  }
}

extension JsOption: Sendable where T: Sendable {}
extension JsOption: Equatable where T: Equatable {}

extension JsOption: RexcEncodable where T: RexcEncodable {
  public func rexcEncode(into writer: inout RexcWriter) {
    switch self {
    case .undefined:
      writer.writeFixed(UInt8(0))
    case .null:
      writer.writeFixed(UInt8(1))
    case .value(let v):
      writer.writeFixed(UInt8(2))
      v.rexcEncode(into: &writer)
    }
  }
}

extension JsOption: RexcDecodable where T: RexcDecodable {
  public init(rexcFrom reader: inout RexcReader) throws(RexcDecodeError) {
    let tag = try reader.readFixed(UInt8.self)
    switch tag {
    case 0:
      self = .undefined
    case 1:
      self = .null
    case 2:
      self = .value(try T(rexcFrom: &reader))
    default:
      throw RexcDecodeError(message: "invalid JsOption tag \(tag)")
    }
  }
}

/// Insertion-ordered string-keyed map matching Rust's `rexc::OrderedMap<V>`.
///
/// Preserves entry order (including integer-like keys and `"__proto__"`) across every Rexc target.
/// Wire format: `Int32` count followed by `(String, V)` pairs in insertion order.
public struct OrderedMap<Value> {
  public var entries: [(key: String, value: Value)]

  public init(_ entries: [(key: String, value: Value)] = []) {
    self.entries = entries
  }

  public var count: Int { entries.count }
  public var isEmpty: Bool { entries.isEmpty }

  public subscript(key: String) -> Value? {
    get { entries.first(where: { $0.key == key })?.value }
    set {
      if let index = entries.firstIndex(where: { $0.key == key }) {
        if let newValue {
          entries[index].value = newValue
        } else {
          entries.remove(at: index)
        }
      } else if let newValue {
        entries.append((key: key, value: newValue))
      }
    }
  }
}

extension OrderedMap: Sendable where Value: Sendable {}

extension OrderedMap: Equatable where Value: Equatable {
  public static func == (lhs: OrderedMap<Value>, rhs: OrderedMap<Value>) -> Bool {
    guard lhs.entries.count == rhs.entries.count else { return false }
    for (l, r) in zip(lhs.entries, rhs.entries) {
      if l.key != r.key || l.value != r.value { return false }
    }
    return true
  }
}

extension OrderedMap: RexcEncodable where Value: RexcEncodable {
  public func rexcEncode(into writer: inout RexcWriter) {
    writer.writeFixed(Int32(entries.count))
    for entry in entries {
      entry.key.rexcEncode(into: &writer)
      entry.value.rexcEncode(into: &writer)
    }
  }
}

extension OrderedMap: RexcDecodable where Value: RexcDecodable {
  public init(rexcFrom reader: inout RexcReader) throws(RexcDecodeError) {
    let count = Int(try reader.readFixed(Int32.self))
    guard count >= 0 else {
      throw RexcDecodeError(message: "negative OrderedMap count \(count)")
    }
    var decoded: [(key: String, value: Value)] = []
    decoded.reserveCapacity(min(count, 1024))
    for _ in 0..<count {
      let key = try String(rexcFrom: &reader)
      let value = try Value(rexcFrom: &reader)
      decoded.append((key: key, value: value))
    }
    self.entries = decoded
  }
}

/// Arbitrary JSON value matching Rust's `rexc::JsonValue`.
///
/// Preserves `.undefined` vs `.null`, object key insertion order, and `"__proto__"`.
/// Wire format: tag byte `0` = `.undefined`, `1` = `.null`, `2` = `.bool`, `3` = `.number`,
/// `4` = `.string`, `5` = `.array`, `6` = `.object`.
public enum JsonValue: Sendable, Equatable {
  case undefined
  case null
  case bool(Bool)
  case number(Double)
  case string(String)
  case array([JsonValue])
  case object(OrderedMap<JsonValue>)
}

extension JsonValue: RexcEncodable {
  public func rexcEncode(into writer: inout RexcWriter) {
    switch self {
    case .undefined:
      writer.writeFixed(UInt8(0))
    case .null:
      writer.writeFixed(UInt8(1))
    case .bool(let v):
      writer.writeFixed(UInt8(2))
      v.rexcEncode(into: &writer)
    case .number(let v):
      writer.writeFixed(UInt8(3))
      v.rexcEncode(into: &writer)
    case .string(let v):
      writer.writeFixed(UInt8(4))
      v.rexcEncode(into: &writer)
    case .array(let items):
      writer.writeFixed(UInt8(5))
      writer.writeFixed(Int32(items.count))
      for item in items { item.rexcEncode(into: &writer) }
    case .object(let map):
      writer.writeFixed(UInt8(6))
      map.rexcEncode(into: &writer)
    }
  }
}

extension JsonValue: RexcDecodable {
  private static let maxDepth = 128

  public init(rexcFrom reader: inout RexcReader) throws(RexcDecodeError) {
    self = try Self.decode(from: &reader, depth: 0)
  }

  private static func decode(from reader: inout RexcReader, depth: Int) throws(RexcDecodeError) -> JsonValue {
    if depth > maxDepth {
      throw RexcDecodeError(message: "JsonValue nesting exceeds maximum depth")
    }
    let tag = try reader.readFixed(UInt8.self)
    switch tag {
    case 0: return .undefined
    case 1: return .null
    case 2: return .bool(try Bool(rexcFrom: &reader))
    case 3: return .number(try Double(rexcFrom: &reader))
    case 4: return .string(try String(rexcFrom: &reader))
    case 5:
      let count = Int(try reader.readFixed(Int32.self))
      guard count >= 0 else {
        throw RexcDecodeError(message: "negative JsonValue array count \(count)")
      }
      var items: [JsonValue] = []
      items.reserveCapacity(min(count, 1024))
      for _ in 0..<count {
        items.append(try decode(from: &reader, depth: depth + 1))
      }
      return .array(items)
    case 6:
      let count = Int(try reader.readFixed(Int32.self))
      guard count >= 0 else {
        throw RexcDecodeError(message: "negative JsonValue object count \(count)")
      }
      var entries: [(key: String, value: JsonValue)] = []
      entries.reserveCapacity(min(count, 1024))
      for _ in 0..<count {
        let key = try String(rexcFrom: &reader)
        let value = try decode(from: &reader, depth: depth + 1)
        entries.append((key: key, value: value))
      }
      return .object(OrderedMap(entries))
    default:
      throw RexcDecodeError(message: "invalid JsonValue tag \(tag)")
    }
  }
}
