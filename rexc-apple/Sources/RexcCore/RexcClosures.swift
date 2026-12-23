import Foundation
import RexcCoreC
import Synchronization

// MARK: - Rust closures

/// A closure that Rust passed for a closure parameter of a `@Rexc` member. The thunk decodes it and wraps it in a Swift
/// closure of the member's parameter type, which encodes the arguments, calls Rust inline on the calling thread and
/// decodes the result. Rust's closure lives while Swift keeps this object; its Rust owner can still revoke it
/// (`Callback` dropped), and then a call fails with `RexcRustError` (`ERR_REXC_CLOSURE_DROPPED`) instead of crashing.
///
/// In the arguments it is five little-endian u64: the context, the call function (sync or async, by the parameter's
/// type), the drop function, the slot function, which takes primitives as they are (for an async closure the function
/// that cancels and releases its calls instead), and the retain function. A call lends the closure, so this takes a
/// reference of its own.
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
    let retain = try reader.readFixed(UInt64.self)
    guard function != 0 else { throw RexcDecodeError.invalid("a Rust closure without a function") }
    self.context = UnsafeMutableRawPointer(bitPattern: UInt(context))
    self.function = UnsafeRawPointer(bitPattern: UInt(function))
    self.drop = drop == 0 ? nil : unsafeBitCast(UnsafeRawPointer(bitPattern: UInt(drop))!, to: rexc_drop_fn.self)
    self.slots = slots == 0 ? nil : unsafeBitCast(UnsafeRawPointer(bitPattern: UInt(slots))!, to: rexc_closure_slots_fn.self)
    if reader.handles == .lent, let retain = UnsafeRawPointer(bitPattern: UInt(retain)) {
      unsafeBitCast(retain, to: rexc_retain_fn.self)(self.context)
    }
  }

  deinit {
    drop?(context)
  }

  /// Calls a sync Rust closure with the arguments, on the calling thread.
  @inlinable
  public func call<each A: RexcEncodable, R: RexcDecodable>(_ arguments: repeat each A) throws -> R {
    // A platform object among the arguments is lent for the call; one in the result is given (DESIGN.md).
    let call = unsafeBitCast(function, to: rexc_closure_call_fn.self)
    // Room on the stack for the result: Rust allocates only for a larger one. Swift always finds 1 KiB on the stack.
    return try withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 1024) { room in
      var out = rexc_buf(ptr: room.baseAddress, len: 0, cap: room.count)
      let status: Int32 = withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 256) { scratch in
        var writer = RexcWriter(stackScratch: scratch, handles: .lent)
        for argument in repeat each arguments {
          argument.rexcEncode(into: &writer)
        }
        return writer.withBorrowedBytes { ptr, len in
          call(context, ptr, len, &out)
        }
      }
      defer {
        if out.ptr != room.baseAddress { free(out.ptr) }
      }
      var reader = RexcReader(out.ptr, out.len, handles: .given)
      guard status == Int32(REXC_OK) else {
        throw RexcRustError(status: status, reader: &reader)
      }
      return try R(rexcFrom: &reader)
    }
  }

  @usableFromInline
  func _invokeSlots(_ slots: rexc_closure_slots_fn, _ input: inout (Int64, Int64, Int64, Int64, Int64, Int64, Int64, Int64)) throws -> Int64 {
    var result: Int64 = 0
    var error = rexc_buf(ptr: nil, len: 0, cap: 0)
    let status = withUnsafeBytes(of: &input) { raw in
      slots(context, raw.baseAddress!.assumingMemoryBound(to: Int64.self), &result, &error)
    }
    guard status == Int32(REXC_OK) else {
      defer { free(error.ptr) }
      var reader = RexcReader(error.ptr, error.len, handles: .given)
      throw RexcRustError(status: status, reader: &reader)
    }
    return result
  }

  @inlinable
  public func callSlots<R: RexcSlot>() throws -> R {
    guard let slots else { return try call() }
    var input: (Int64, Int64, Int64, Int64, Int64, Int64, Int64, Int64) = (0, 0, 0, 0, 0, 0, 0, 0)
    return R(rexcSlot: try _invokeSlots(slots, &input))
  }

  @inlinable
  public func callSlots<A0: RexcSlot, R: RexcSlot>(_ a0: A0) throws -> R {
    guard let slots else { return try call(a0) }
    var input: (Int64, Int64, Int64, Int64, Int64, Int64, Int64, Int64) = (a0.rexcSlot, 0, 0, 0, 0, 0, 0, 0)
    return R(rexcSlot: try _invokeSlots(slots, &input))
  }

  @inlinable
  public func callSlots<A0: RexcSlot, A1: RexcSlot, R: RexcSlot>(_ a0: A0, _ a1: A1) throws -> R {
    guard let slots else { return try call(a0, a1) }
    var input: (Int64, Int64, Int64, Int64, Int64, Int64, Int64, Int64) = (a0.rexcSlot, a1.rexcSlot, 0, 0, 0, 0, 0, 0)
    return R(rexcSlot: try _invokeSlots(slots, &input))
  }

  @inlinable
  public func callSlots<A0: RexcSlot, A1: RexcSlot, A2: RexcSlot, R: RexcSlot>(_ a0: A0, _ a1: A1, _ a2: A2) throws -> R {
    guard let slots else { return try call(a0, a1, a2) }
    var input: (Int64, Int64, Int64, Int64, Int64, Int64, Int64, Int64) = (a0.rexcSlot, a1.rexcSlot, a2.rexcSlot, 0, 0, 0, 0, 0)
    return R(rexcSlot: try _invokeSlots(slots, &input))
  }

  @inlinable
  public func callSlots<A0: RexcSlot, A1: RexcSlot, A2: RexcSlot, A3: RexcSlot, R: RexcSlot>(_ a0: A0, _ a1: A1, _ a2: A2, _ a3: A3) throws -> R {
    guard let slots else { return try call(a0, a1, a2, a3) }
    var input: (Int64, Int64, Int64, Int64, Int64, Int64, Int64, Int64) = (a0.rexcSlot, a1.rexcSlot, a2.rexcSlot, a3.rexcSlot, 0, 0, 0, 0)
    return R(rexcSlot: try _invokeSlots(slots, &input))
  }

  /// Calls a sync Rust closure whose arguments and result are all primitives (`RexcSlot`): each crosses as a 64-bit
  /// slot on the stack, so a call encodes nothing and allocates nothing. The macro calls this for a closure parameter
  /// of only `Bool`, `Int32`, `Int`, `Int64`, `Float` and `Double` (and `Void` results).
  @inlinable
  public func callSlots<each A: RexcSlot, R: RexcSlot>(_ arguments: repeat each A) throws -> R {
    guard let slots else { return try call(repeat each arguments) }
    var count = 0
    for _ in repeat each arguments { count += 1 }
    guard count <= 8 else { return try call(repeat each arguments) }
    var input: (Int64, Int64, Int64, Int64, Int64, Int64, Int64, Int64) = (0, 0, 0, 0, 0, 0, 0, 0)
    withUnsafeMutableBytes(of: &input) { raw in
      var index = 0
      for argument in repeat each arguments {
        raw.storeBytes(of: argument.rexcSlot, toByteOffset: index * 8, as: Int64.self)
        index += 1
      }
    }
    return R(rexcSlot: try _invokeSlots(slots, &input))
  }

  /// Calls an async Rust closure: Rust runs its future, and the call resumes when it completes. Cancelling the Swift
  /// task drops the future, and the call throws `CancellationError`. In a task that is already cancelled the closure
  /// isn't called at all.
  public func callAsync<each A: RexcEncodable, R: RexcDecodable & Sendable>(_ arguments: repeat each A) async throws -> R {
    try Task.checkCancellation()
    let call = unsafeBitCast(function, to: rexc_closure_async_fn.self)
    let context = self.context
    let running = _RexcAsyncClosureCall(unsafeBitCast(slots, to: rexc_closure_task_fn?.self))
    // By now the cancellation handler can no longer run.
    defer { running.release() }
    return try await withTaskCancellationHandler {
      // The completion keeps `self` alive until Rust completes: Rust's closure must outlive its future.
      try await withUnsafeThrowingContinuation { (continuation: UnsafeContinuation<R, any Error>) in
        let box = _RexcAsyncClosureBox<R>(owner: self, continuation: continuation)
        withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 256) { scratch in
          var writer = RexcWriter(stackScratch: scratch, handles: .lent)
          for argument in repeat each arguments {
            argument.rexcEncode(into: &writer)
          }
          writer.withBorrowedBytes { ptr, len in
            running.started(call(context, ptr, len, Unmanaged.passRetained(box).toOpaque(), rexcClosureComplete))
          }
        }
      }
    } onCancel: {
      running.cancel()
    }
  }
}

/// One call of an async Rust closure: Rust's task for it, which a cancel can come before.
private final class _RexcAsyncClosureCall: Sendable {
  /// No task yet, `cancelledEarly`, or the task's address.
  private let task = Synchronization.Atomic<UInt>(0)
  private let end: rexc_closure_task_fn?
  /// No task is at this address: they are aligned.
  private static let cancelledEarly: UInt = 1

  init(_ end: rexc_closure_task_fn?) {
    self.end = end
  }

  func started(_ pointer: UnsafeMutableRawPointer?) {
    guard let pointer else { return }
    if task.exchange(UInt(bitPattern: pointer), ordering: .acquiringAndReleasing) == Self.cancelledEarly {
      end?(pointer, Int32(REXC_TASK_CANCEL))
    }
  }

  func cancel() {
    let (exchanged, current) = task.compareExchange(
      expected: 0, desired: Self.cancelledEarly, ordering: .acquiringAndReleasing)
    if !exchanged, let pointer = UnsafeMutableRawPointer(bitPattern: current) {
      end?(pointer, Int32(REXC_TASK_CANCEL))
    }
  }

  func release() {
    let current = task.load(ordering: .acquiring)
    if current != Self.cancelledEarly, let pointer = UnsafeMutableRawPointer(bitPattern: current) {
      end?(pointer, Int32(REXC_TASK_RELEASE))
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

extension Int8: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = Int8(truncatingIfNeeded: rexcSlot) }
  @inlinable public var rexcSlot: Int64 { Int64(self) }
}

extension Int16: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = Int16(truncatingIfNeeded: rexcSlot) }
  @inlinable public var rexcSlot: Int64 { Int64(self) }
}

extension UInt8: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = UInt8(truncatingIfNeeded: rexcSlot) }
  @inlinable public var rexcSlot: Int64 { Int64(self) }
}

extension UInt16: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = UInt16(truncatingIfNeeded: rexcSlot) }
  @inlinable public var rexcSlot: Int64 { Int64(self) }
}

extension UInt32: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = UInt32(truncatingIfNeeded: rexcSlot) }
  @inlinable public var rexcSlot: Int64 { Int64(self) }
}

extension UInt64: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = UInt64(bitPattern: rexcSlot) }
  @inlinable public var rexcSlot: Int64 { Int64(bitPattern: self) }
}

extension UInt: RexcSlot {
  @inlinable public init(rexcSlot: Int64) { self = UInt(truncatingIfNeeded: rexcSlot) }
  @inlinable public var rexcSlot: Int64 { Int64(bitPattern: UInt64(self)) }
}

extension RexcVoid: RexcSlot {
  @inlinable public init(rexcSlot: Int64) {}
  @inlinable public var rexcSlot: Int64 { 0 }
}

private class _RexcAsyncClosureBase: @unchecked Sendable {
  func finish(_ status: Int32, _ reader: inout RexcReader) {}
}

private final class _RexcAsyncClosureBox<R: RexcDecodable & Sendable>: _RexcAsyncClosureBase, @unchecked Sendable {
  let owner: RexcRustFunction
  let continuation: UnsafeContinuation<R, any Error>

  init(owner: RexcRustFunction, continuation: UnsafeContinuation<R, any Error>) {
    self.owner = owner
    self.continuation = continuation
  }

  override func finish(_ status: Int32, _ reader: inout RexcReader) {
    do {
      guard status != Int32(REXC_CANCELLED) else { throw CancellationError() }
      guard status == Int32(REXC_OK) else {
        throw RexcRustError(status: status, reader: &reader)
      }
      continuation.resume(returning: try R(rexcFrom: &reader))
    } catch {
      continuation.resume(throwing: error)
    }
    withExtendedLifetime(owner) {}
  }
}

private let rexcClosureComplete: rexc_complete_fn = { context, status, pointer, count in
  let box = Unmanaged<_RexcAsyncClosureBase>.fromOpaque(context!).takeRetainedValue()
  var reader = RexcReader(pointer, count, handles: .given)
  box.finish(status, &reader)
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
