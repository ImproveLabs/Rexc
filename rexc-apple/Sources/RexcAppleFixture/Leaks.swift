import Foundation
import RexcCore
#if REXC_NODE
import RexcNodeAPI
#endif

/// The hand-overs of a buffer or a Rust closure that `tests/leaks.rs` repeats, counting what stays alive.
@RexcModule
public final class Leaks: LeaksSpec {
  /// Passes the buffer through the closure `times` times, and returns how often the same memory came back.
  public func pass(times: Int, buffer: RexcBuffer, change: @escaping @Sendable (RexcBuffer) throws -> RexcBuffer) throws -> Int {
    var same = 0
    for _ in 0..<times {
      if try change(buffer).baseAddress == buffer.baseAddress { same += 1 }
    }
    return same
  }

  /// Never runs in the tests: `first` arrives closed, so the call is refused before the rest is read.
  public func refuse(first: RexcBuffer, second: RexcBuffer, call: @escaping @Sendable (Int) throws -> Int) throws {}

  /// `refuse` with a direct call, which encodes nothing.
  public func refuseDirect(first: RexcBuffer, second: RexcBuffer) throws {}

  /// `refuse` for an async member.
  public func refuseLater(first: RexcBuffer, second: RexcBuffer, call: @escaping @Sendable (Int) throws -> Int) async throws {}

  /// Runs after the Rust caller let go of its arguments.
  @MainActor public func onMain(label: String, buffer: RexcBuffer) throws -> Int {
    Int(buffer.baseAddress.load(as: UInt8.self)) + label.utf8.count
  }

  /// `onMain` with a direct call.
  @MainActor public func onMainDirect(buffer: RexcBuffer) throws -> Int {
    Int(buffer.baseAddress.load(as: UInt8.self))
  }

  /// Sends one new buffer to every listener of `frame`, `times` times.
  public func send(times: Int) {
    for index in 0..<times {
      let buffer = RexcBuffer(count: 64)
      buffer.baseAddress.storeBytes(of: UInt8(truncatingIfNeeded: index), as: UInt8.self)
      frame(buffer)
    }
  }

  public func run(text: String, hook: @escaping @Sendable (String) async throws -> String) async throws -> String {
    try await hook(text)
  }

  /// Calls `hook` in a task of its own and cancels that `after` microseconds. Returns the hook's result, or
  /// "cancelled" if the call threw `CancellationError`.
  public func runCancelled(after: Int, hook: @escaping @Sendable (String) async throws -> String) async throws -> String {
    let call = Task { try await hook("x") }
    if after > 0 {
      try await Task.sleep(for: .microseconds(after))
    }
    call.cancel()
    do {
      return try await call.value
    } catch is CancellationError {
      return "cancelled"
    }
  }
}
