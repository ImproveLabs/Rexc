import Foundation

// MARK: - Rust closures

/// A closure that Rust passed for a closure parameter of a `@Rexc` member. The thunk decodes it and wraps it in a Swift
/// closure of the member's parameter type, which encodes the arguments, calls Rust inline on the calling thread and
/// decodes the result. Rust's closure lives while Swift keeps this object; its Rust owner can still revoke it
/// (`Callback` dropped), and then a call fails with `RexcRustError` (`ERR_REXC_CLOSURE_DROPPED`) instead of crashing.
///
/// In the arguments it is four little-endian u64: the context, the call function (sync or async, by the parameter's
/// type), the drop function and the slot function (0 for an async closure), which takes primitives as they are.
public final class RexcRustFunction: RexcDecodable, @unchecked Sendable {
  @usableFromInline let context: UnsafeMutableRawPointer?
  @usableFromInline let function: UnsafeRawPointer?
  let drop: rexc_drop_fn?
  @usableFromInline let slots: rexc_closure_slots_fn?

  public init(rexcFrom reader: inout RexcReader) throws(RexcDecodeError) {
    let context = try reader.readFixed(UInt64.self)
    let function = try reader.readFixed(UInt64.self)
    let drop = try reader.readFixed(UInt64.self)
    let slots = try reader.readFixed(UInt64.self)
    guard function != 0 else { throw RexcDecodeError.invalid("a Rust closure without a function") }
    self.context = UnsafeMutableRawPointer(bitPattern: UInt(context))
    self.function = UnsafeRawPointer(bitPattern: UInt(function))
    self.drop = drop == 0 ? nil : unsafeBitCast(UnsafeRawPointer(bitPattern: UInt(drop))!, to: rexc_drop_fn.self)
    self.slots = slots == 0 ? nil : unsafeBitCast(UnsafeRawPointer(bitPattern: UInt(slots))!, to: rexc_closure_slots_fn.self)
  }

  deinit {
    drop?(context)
  }

  /// Calls a sync Rust closure with the arguments, on the calling thread.
  @inlinable
  public func call<each A: RexcEncodable, R: RexcDecodable>(_ arguments: repeat each A) throws -> R {
    // A platform object among the arguments is lent for the call; one in the result is given (DESIGN.md).
    let call = unsafeBitCast(function, to: rexc_closure_call_fn.self)
    return try RexcWriter.withStackBuffer(capacity: 512, handles: .lent) { writer in
      for argument in repeat each arguments {
        argument.rexcEncode(into: &writer)
      }
      var out = rexc_buf(ptr: nil, len: 0, cap: 0)
      let status = call(context, writer.ptr, writer.len, &out)
      defer { free(out.ptr) }
      var reader = RexcReader(out.ptr, out.len, handles: .given)
      guard status == Int32(REXC_OK) else {
        throw RexcRustError(status: status, reader: &reader)
      }
      return try R(rexcFrom: &reader)
    }
  }

  /// Arity-specialized primitive slot calls avoid zero-initializing an 8-slot tuple and variadic parameter-pack loops.
  @inlinable
  public func callSlots<R: RexcSlot>() throws -> R {
    guard let slots else { return try call() }
    var dummy: Int64 = 0
    var result: Int64 = 0
    var error = rexc_buf(ptr: nil, len: 0, cap: 0)
    let status = slots(context, &dummy, &result, &error)
    if status != Int32(REXC_OK) { throw _rexcSlotError(status, error) }
    return R(rexcSlot: result)
  }

  @inlinable
  public func callSlots<A0: RexcSlot, R: RexcSlot>(_ a0: A0) throws -> R {
    guard let slots else { return try call(a0) }
    var s0 = a0.rexcSlot
    var result: Int64 = 0
    var error = rexc_buf(ptr: nil, len: 0, cap: 0)
    let status = slots(context, &s0, &result, &error)
    if status != Int32(REXC_OK) { throw _rexcSlotError(status, error) }
    return R(rexcSlot: result)
  }

  @inlinable
  public func callSlots<A0: RexcSlot, A1: RexcSlot, R: RexcSlot>(_ a0: A0, _ a1: A1) throws -> R {
    guard let slots else { return try call(a0, a1) }
    var input = (a0.rexcSlot, a1.rexcSlot)
    var result: Int64 = 0
    var error = rexc_buf(ptr: nil, len: 0, cap: 0)
    let status = withUnsafeBytes(of: &input) { raw in
      slots(context, raw.baseAddress!.assumingMemoryBound(to: Int64.self), &result, &error)
    }
    if status != Int32(REXC_OK) { throw _rexcSlotError(status, error) }
    return R(rexcSlot: result)
  }

  @inlinable
  public func callSlots<A0: RexcSlot, A1: RexcSlot, A2: RexcSlot, R: RexcSlot>(_ a0: A0, _ a1: A1, _ a2: A2) throws -> R {
    guard let slots else { return try call(a0, a1, a2) }
    var input = (a0.rexcSlot, a1.rexcSlot, a2.rexcSlot)
    var result: Int64 = 0
    var error = rexc_buf(ptr: nil, len: 0, cap: 0)
    let status = withUnsafeBytes(of: &input) { raw in
      slots(context, raw.baseAddress!.assumingMemoryBound(to: Int64.self), &result, &error)
    }
    if status != Int32(REXC_OK) { throw _rexcSlotError(status, error) }
    return R(rexcSlot: result)
  }

  @inlinable
  public func callSlots<A0: RexcSlot, A1: RexcSlot, A2: RexcSlot, A3: RexcSlot, R: RexcSlot>(_ a0: A0, _ a1: A1, _ a2: A2, _ a3: A3) throws -> R {
    guard let slots else { return try call(a0, a1, a2, a3) }
    var input = (a0.rexcSlot, a1.rexcSlot, a2.rexcSlot, a3.rexcSlot)
    var result: Int64 = 0
    var error = rexc_buf(ptr: nil, len: 0, cap: 0)
    let status = withUnsafeBytes(of: &input) { raw in
      slots(context, raw.baseAddress!.assumingMemoryBound(to: Int64.self), &result, &error)
    }
    if status != Int32(REXC_OK) { throw _rexcSlotError(status, error) }
    return R(rexcSlot: result)
  }

  /// Calls a sync Rust closure whose arguments and result are all primitives (`RexcSlot`): each crosses as a 64-bit
  /// slot on the stack, so a call encodes nothing and allocates nothing. The macro calls this for a closure parameter
  /// of only `Bool`, `Int32`, `Int`, `Int64`, `Float` and `Double` (and `Void` results).
  @inlinable
  public func callSlots<each A: RexcSlot, R: RexcSlot>(_ arguments: repeat each A) throws -> R {
    guard let slots else { return try call(repeat each arguments) }
    var input: (Int64, Int64, Int64, Int64, Int64, Int64, Int64, Int64) = (0, 0, 0, 0, 0, 0, 0, 0)
    withUnsafeMutableBytes(of: &input) { raw in
      var index = 0
      for argument in repeat each arguments {
        raw.storeBytes(of: argument.rexcSlot, toByteOffset: index * 8, as: Int64.self)
        index += 1
      }
    }
    var result: Int64 = 0
    var error = rexc_buf(ptr: nil, len: 0, cap: 0)
    let status = withUnsafeBytes(of: &input) { raw in
      slots(context, raw.baseAddress!.assumingMemoryBound(to: Int64.self), &result, &error)
    }
    if status != Int32(REXC_OK) { throw _rexcSlotError(status, error) }
    return R(rexcSlot: result)
  }

  @inline(never) @usableFromInline
  func _rexcSlotError(_ status: Int32, _ error: rexc_buf) -> RexcRustError {
    defer { free(error.ptr) }
    var reader = RexcReader(error.ptr, error.len, handles: .given)
    return RexcRustError(status: status, reader: &reader)
  }

  /// Calls an async Rust closure: Rust runs its future, and the call resumes when it completes. Cancelling the Swift
  /// task doesn't cancel the Rust future: the call still waits for it.
  public func callAsync<each A: RexcEncodable, R: RexcDecodable & Sendable>(_ arguments: repeat each A) async throws -> R {
    var writer = RexcWriter()
    for argument in repeat each arguments {
      argument.rexcEncode(into: &writer)
    }
    var input = rexc_buf(ptr: nil, len: 0, cap: 0)
    writer.finish(into: &input)
    defer { free(input.ptr) }
    let call = unsafeBitCast(function, to: rexc_closure_async_fn.self)
    let context = self.context
    let bytes = input
    // The completion keeps `self` alive until Rust completes: Rust's closure must outlive its future.
    return try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<R, any Error>) in
        let box = RexcClosureCompletion { [self] status, reader in
          withExtendedLifetime(self) {}
          do {
            guard status == Int32(REXC_OK) else {
              throw RexcRustError(status: status, reader: &reader)
            }
            continuation.resume(returning: try R(rexcFrom: &reader))
          } catch {
            continuation.resume(throwing: error)
          }
        }
        call(context, bytes.ptr, bytes.len, Unmanaged.passRetained(box).toOpaque(), rexcClosureComplete)
    }
  }
}

/// A value that crosses to a Rust closure as one 64-bit slot (`RexcRustFunction.callSlots`): an integer or `Bool` as its
/// value, a `Float` or `Double` as its IEEE bits, zero-extended; `RexcVoid` as 0. Rust reads the same slots.
public protocol RexcSlot: RexcEncodable, RexcDecodable {
  init(rexcSlot: Int64)
  var rexcSlot: Int64 { get }
}

extension Bool: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = rexcSlot != 0 }
  @inlinable public var rexcSlot: Int64 { self ? 1 : 0 }
}

extension Int32: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = Int32(truncatingIfNeeded: rexcSlot) }
  @inlinable public var rexcSlot: Int64 { Int64(self) }
}

extension Int: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = Int(truncatingIfNeeded: rexcSlot) }
  @inlinable public var rexcSlot: Int64 { Int64(self) }
}

extension Int64: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = rexcSlot }
  @inlinable public var rexcSlot: Int64 { self }
}

extension Float: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = Float(bitPattern: UInt32(truncatingIfNeeded: rexcSlot)) }
  @inlinable public var rexcSlot: Int64 { Int64(UInt64(bitPattern)) }
}

extension Double: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = Double(bitPattern: UInt64(bitPattern: rexcSlot)) }
  @inlinable public var rexcSlot: Int64 { Int64(bitPattern: bitPattern) }
}

extension RexcVoid: RexcSlot {
  @inlinable public init(rexcSlot: Int64) {}
  @inlinable public var rexcSlot: Int64 { 0 }
}

/// The completion of an async Rust closure, which Rust calls once.
final class RexcClosureCompletion: @unchecked Sendable {
  let body: (Int32, inout RexcReader) -> Void

  init(_ body: @escaping (Int32, inout RexcReader) -> Void) {
    self.body = body
  }
}

private let rexcClosureComplete: rexc_complete_fn = { context, status, pointer, count in
  let completion = Unmanaged<RexcClosureCompletion>.fromOpaque(context!).takeRetainedValue()
  var reader = RexcReader(pointer, count)
  completion.body(status, &reader)
}

/// The error of a Rust closure: what it returned as an error, a panic (`ERR_REXC_PANIC`), or a closure that its Rust
/// owner dropped (`ERR_REXC_CLOSURE_DROPPED`). JavaScript and Rust callers of the member get its code.
public struct RexcRustError: CodedError, Sendable {
  public let code: String
  public let message: String
  public var description: String { message }

  @usableFromInline init(status: Int32, reader: inout RexcReader) {
    let code = (try? String(rexcFrom: &reader)) ?? "ERR_UNKNOWN"
    let message = (try? String(rexcFrom: &reader)) ?? ""
    self.code = status == Int32(REXC_DROPPED) && code == "ERR_UNKNOWN" ? "ERR_REXC_CLOSURE_DROPPED" : code
    self.message = message
  }
}
