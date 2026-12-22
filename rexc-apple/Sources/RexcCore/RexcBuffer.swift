import Foundation
@_exported import RexcCoreC

// Rexc buffers on Apple platforms (DESIGN.md, "Buffers"): memory that Swift and Rust share without copying.
// The memory is a `rexc_buffer` block from RexcCoreC (64-aligned, zeroed, reference-counted); this class
// holds one reference and `rexc_apple::RexcBuffer` holds others, so the memory lives while either does.

/// A block of memory shared with Rust, by reference: passing it to or returning it from a `@Rexc` member
/// copies nothing, and the receiver keeps its own reference for as long as it holds the value.
public final class RexcBuffer: @unchecked Sendable, RexcCodable, CustomStringConvertible {
  public static let errClosed = "ERR_REXC_BUFFER_CLOSED"
  public static let errLayoutDrift = "ERR_REXC_LAYOUT_DRIFT"
  public static let errTooSmall = "ERR_REXC_BUFFER_TOO_SMALL"
  public static let errMisaligned = "ERR_REXC_BUFFER_MISALIGNED"
  public static let errPhase = "ERR_REXC_PHASE"

  /// The block; this object holds one reference to it.
  public let block: OpaquePointer
  /// The first byte; 64-aligned, stable for the buffer's life.
  public let baseAddress: UnsafeMutableRawPointer
  public let count: Int
  /// Snapshot commits so far (`RexcSnapshot`'s lost-update check).
  @exclusivity(unchecked) @usableFromInline var commits = 0

  /// A new zeroed buffer of `count` bytes.
  public convenience init(count: Int) {
    precondition(count >= 0 && count <= Int(Int32.max), "a RexcBuffer holds 0 to 2^31-1 bytes")
    guard let block = rexc_buffer_new(count) else { fatalError("RexcBuffer: out of memory for \(count) bytes") }
    self.init(adopting: block)
  }

  /// Takes over one reference to `block` (from `rexc_buffer_new`, or one that Rust passed with a reference).
  public init(adopting block: OpaquePointer) {
    self.block = block
    self.baseAddress = UnsafeMutableRawPointer(rexc_buffer_data(block))
    self.count = rexc_buffer_len(block)
  }

  deinit {
    rexc_buffer_release(block)
  }

  /// Retires the buffer on every side: no new view, no hand-over. Views made before keep working; the memory
  /// stays until the last reference goes.
  public func close() { rexc_buffer_close(block) }
  @inlinable public var isClosed: Bool { rexc_buffer_is_closed(block) }
  /// The references held now (Swift's and Rust's).
  public var holders: Int { Int(rexc_buffer_holders(block)) }
  @inlinable public var bytes: UnsafeMutableRawBufferPointer { UnsafeMutableRawBufferPointer(start: baseAddress, count: count) }
  public var description: String { "RexcBuffer(\(count) bytes\(isClosed ? ", closed" : ""))" }

  /// Checks that the buffer can hold `layout` (canonical text, `bytes` long, `align`-aligned) at `offset`,
  /// recording it as the buffer's layout if it has none. Throws `ERR_REXC_BUFFER_CLOSED`,
  /// `ERR_REXC_BUFFER_TOO_SMALL`, `ERR_REXC_BUFFER_MISALIGNED` or `ERR_REXC_LAYOUT_DRIFT` (naming the field).
  public func bind(layout: String, bytes: Int, align: Int, offset: Int = 0) throws(RexcBufferError) {
    let name = RexcLayouts.name(layout)
    if isClosed { throw RexcBufferError(code: Self.errClosed, message: "the buffer is closed; no new \(name) view") }
    if offset < 0 || offset + bytes > count {
      throw RexcBufferError(code: Self.errTooSmall, message: "layout \(name) needs \(bytes) bytes at \(offset), the buffer has \(count)")
    }
    if Int(bitPattern: baseAddress + offset) % align != 0 {
      throw RexcBufferError(code: Self.errMisaligned, message: "layout \(name) needs \(align)-byte alignment")
    }
    var recorded: UnsafePointer<CChar>?
    let status = layout.utf8CString.withUnsafeBufferPointer { text in
      rexc_buffer_record_layout(block, text.baseAddress, text.count - 1, &recorded)
    }
    switch status {
    case 0: return
    case 1:
      let other = String(cString: recorded!)
      throw RexcBufferError(code: Self.errLayoutDrift, message: RexcLayouts.describeDrift(layout, other, theirs: "Rust or another view") + "; regenerate the views")
    default: throw RexcBufferError(code: Self.errClosed, message: "the buffer is closed; no new \(name) view")
    }
  }

  // The codec: a buffer crosses as its block address, lent or given as a platform object is (`RexcHandles`): the
  // reader takes a reference of its own, or adopts the one that came with it. A closed buffer is refused where it is
  // decoded, so no member receives one.
  @inlinable
  public func rexcEncode(into writer: inout RexcWriter) {
    if writer.handles == .given { rexc_buffer_retain(block) }
    writer.writeFixed(UInt64(UInt(bitPattern: block)))
  }

  @inlinable
  public init(rexcAdopting block: OpaquePointer) throws(RexcDecodeError) {
    self.block = block
    self.baseAddress = UnsafeMutableRawPointer(rexc_buffer_data(block))
    self.count = rexc_buffer_len(block)
    if rexc_buffer_is_closed(block) {
      throw RexcDecodeError.coded(code: Self.errClosed, message: "the buffer passed is closed")
    }
  }

  @inlinable
  public convenience init(rexcFrom reader: inout RexcReader) throws(RexcDecodeError) {
    let raw = try reader.readFixed(UInt64.self)
    guard let block = OpaquePointer(bitPattern: UInt(raw)) else { throw RexcDecodeError.invalid("a null RexcBuffer") }
    if reader.handles == .lent { rexc_buffer_retain(block) }
    try self.init(rexcAdopting: block)
  }

  @inlinable
  public func _rexcRetainRaw() -> UInt64 {
    rexc_buffer_retain(block)
    return UInt64(UInt(bitPattern: block))
  }
}

/// A direct call's argument, lent.
@inlinable
public func _rexcDirectBufferFromRaw(_ raw: UInt64) throws(RexcDecodeError) -> RexcBuffer {
  guard let block = OpaquePointer(bitPattern: UInt(raw)) else {
    throw RexcDecodeError.invalid("a null RexcBuffer")
  }
  rexc_buffer_retain(block)
  return try RexcBuffer(rexcAdopting: block)
}

/// A direct call's result, given.
@inlinable
public func _rexcDirectBufferToRaw(_ buffer: RexcBuffer) -> UInt64 {
  buffer._rexcRetainRaw()
}

/// An error of a Rexc buffer, with the code JavaScript and Rust see.
public struct RexcBufferError: CodedError, Sendable {
  public let code: String
  public let message: String
  public var description: String { message }
  public init(code: String, message: String) {
    self.code = code
    self.message = message
  }
}

/// A view that `rexc_buffer::codegen` generates from a Rust layout.
public protocol RexcLayoutView {
  static var bytes: Int { get }
  static var align: Int { get }
  static var layout: String { get }
  init(_ buffer: RexcBuffer) throws
}

/// Layout texts as Rust writes them (`rexc_buffer::LayoutDesc::canonical`).
public enum RexcLayouts {
  public static func name(_ layout: String) -> String {
    String(layout.prefix { $0 != "(" })
  }

  private struct Parsed {
    let name: String
    let size: String
    let fields: [(name: String, kind: String, offset: String)]
  }

  private static func parse(_ text: String) -> [Parsed] {
    text.split(separator: "+").compactMap { part -> Parsed? in
      guard let open = part.firstIndex(of: "("), let close = part.firstIndex(of: ")") else { return nil }
      var body = Substring(part[part.index(after: close)...])
      if body.hasPrefix("{") { body = body.dropFirst() }
      if body.hasSuffix("}") { body = body.dropLast() }
      var fields: [(String, String, String)] = []
      var depth = 0
      var current = ""
      func add() {
        if let colon = current.firstIndex(of: ":"), let at = current.lastIndex(of: "@"), colon < at {
          fields.append((String(current[..<colon]), String(current[current.index(after: colon)..<at]), String(current[current.index(after: at)...])))
        }
        current = ""
      }
      for c in body {
        switch c {
        case "[": depth += 1; current.append(c)
        case "]": depth -= 1; current.append(c)
        case "," where depth == 0: add()
        default: current.append(c)
        }
      }
      add()
      return Parsed(name: String(part[..<open]), size: String(part[part.index(after: open)..<close]), fields: fields)
    }
  }

  /// What differs between `ours` and `theirs`, naming the layout and the field, as Rust's `describe_drift` does.
  public static func describeDrift(_ ours: String, _ theirs: String, theirs side: String) -> String {
    let mine = parse(ours)
    let other = parse(theirs)
    for layout in mine {
      guard let them = other.first(where: { $0.name == layout.name }) else {
        return "layout \(layout.name) is not in what \(side) recorded (\(name(theirs)))"
      }
      for field in layout.fields {
        guard let match = them.fields.first(where: { $0.name == field.name }) else {
          return "layout \(layout.name): field '\(field.name)' is in this view but not on \(side)"
        }
        if match.kind != field.kind || match.offset != field.offset {
          return "layout \(layout.name): field '\(field.name)' is \(field.kind) at \(field.offset) in this view but \(match.kind) at \(match.offset) on \(side)"
        }
      }
      for field in them.fields where !layout.fields.contains(where: { $0.name == field.name }) {
        return "layout \(layout.name): field '\(field.name)' is on \(side) but not in this view"
      }
      if layout.size != them.size {
        return "layout \(layout.name) is \(layout.size) in this view but \(them.size) on \(side)"
      }
      if layout.fields.map(\.name) != them.fields.map(\.name) {
        return "layout \(layout.name): its fields are in another order on \(side)"
      }
    }
    return "the layouts differ: \(ours) in this view, \(theirs) on \(side)"
  }
}

/// A frame-local copy of one record in a `RexcBuffer` (DESIGN.md, "Buffers"): `load()` copies the record in
/// (one copy), the generated `Snapshot` accessors read and write the copy, and `commit()` copies back the fields
/// Swift writes (not `out`, not `sync`), one copy per run. With `check`, `commit()` enforces the phase rule and
/// throws `ERR_REXC_PHASE` naming the field, as on Android.
public final class RexcSnapshot: @unchecked Sendable {
  /// Whether new snapshots check the phase rule: on in a debug build of RexcCore, off in release (as Android follows
  /// the app's debuggable flag). Set it before making snapshots to override.
  #if DEBUG
  nonisolated(unsafe) public static var checks = true
  #else
  nonisolated(unsafe) public static var checks = false
  #endif

  public let buffer: RexcBuffer
  @usableFromInline let source: UnsafeMutableRawPointer
  @usableFromInline let bytes: Int
  /// The copy; 8-aligned, so every field is aligned as in the buffer.
  public let words: UnsafeMutableRawPointer
  @usableFromInline let loaded: UnsafeMutableRawPointer?
  @usableFromInline let layout: String
  /// (first word, word count) pairs.
  @usableFromInline let commitRuns: [Int]
  /// (first word, end word, name index) triples.
  private let outWords: [Int]
  private let outNames: [String]
  public let check: Bool
  @exclusivity(unchecked) @usableFromInline var seen = -1

  public init(buffer: RexcBuffer, at source: UnsafeMutableRawPointer, bytes: Int, layout: String, commitRuns: [Int], outWords: [Int], outNames: [String], check: Bool = RexcSnapshot.checks) {
    self.buffer = buffer
    self.source = source
    self.bytes = bytes
    self.layout = layout
    self.commitRuns = commitRuns
    self.outWords = outWords
    self.outNames = outNames
    self.check = check
    let rounded = (bytes + 7) & ~7
    words = UnsafeMutableRawPointer.allocate(byteCount: Swift.max(rounded, 8), alignment: 8)
    words.initializeMemory(as: UInt8.self, repeating: 0, count: Swift.max(rounded, 8))
    if check {
      let copy = UnsafeMutableRawPointer.allocate(byteCount: Swift.max(rounded, 8), alignment: 8)
      copy.initializeMemory(as: UInt8.self, repeating: 0, count: Swift.max(rounded, 8))
      loaded = copy
    } else {
      loaded = nil
    }
  }

  deinit {
    words.deallocate()
    loaded?.deallocate()
  }

  @usableFromInline var name: String { RexcLayouts.name(layout) }

  /// Copies the record in.
  @inlinable
  public func load() throws(RexcBufferError) {
    if buffer.isClosed { throw RexcBufferError(code: RexcBuffer.errClosed, message: "the buffer behind this \(name) snapshot is closed") }
    words.copyMemory(from: source, byteCount: bytes)
    if let loaded {
      loaded.copyMemory(from: words, byteCount: bytes)
      seen = buffer.commits
    }
  }

  /// Copies the fields Swift writes back.
  @inlinable
  public func commit() throws(RexcBufferError) {
    if buffer.isClosed { throw RexcBufferError(code: RexcBuffer.errClosed, message: "the buffer behind this \(name) snapshot is closed") }
    if let loaded { try verify(loaded) }
    var i = 0
    while i < commitRuns.count {
      let start = commitRuns[i] * 4
      let length = Swift.min(commitRuns[i + 1] * 4, bytes - start)
      (source + start).copyMemory(from: words + start, byteCount: length)
      i += 2
    }
    buffer.commits += 1
    if loaded != nil { seen = buffer.commits }
  }

  @usableFromInline
  func verify(_ loaded: UnsafeMutableRawPointer) throws(RexcBufferError) {
    func phase(_ message: String) -> RexcBufferError { RexcBufferError(code: RexcBuffer.errPhase, message: message) }
    if seen < 0 { throw phase("commit() without load() on a snapshot of \(name)") }
    if buffer.commits != seen { throw phase("another snapshot committed to this \(name) buffer after this one loaded; load() again") }
    var i = 0
    while i < outWords.count {
      let start = outWords[i] * 4
      let length = Swift.min(outWords[i + 1] * 4, bytes) - start
      if memcmp(words + start, loaded + start, length) != 0 {
        throw phase("layout \(name): Swift wrote out field '\(outNames[outWords[i + 2]])', which only Rust writes and commit() never copies back")
      }
      if memcmp(source + start, loaded + start, length) != 0 {
        throw phase("layout \(name): Rust wrote out field '\(outNames[outWords[i + 2]])' while this snapshot was open; load() after the call")
      }
      i += 3
    }
  }

  @inlinable public func get<T>(_ type: T.Type, at offset: Int) -> T { words.load(fromByteOffset: offset, as: T.self) }
  @inlinable public func set<T>(_ value: T, at offset: Int) { words.storeBytes(of: value, toByteOffset: offset, as: T.self) }
}
