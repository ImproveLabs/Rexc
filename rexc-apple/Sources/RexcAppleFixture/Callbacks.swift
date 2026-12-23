import Foundation
import RexcCore
#if REXC_NODE
import RexcNodeAPI
#endif
import Synchronization

/// A module whose members take closures, which Rust passes (`tests/closures.rs`) and JavaScript passes as functions.
@RexcModule
public final class Callbacks: CallbacksSpec {
  private let stored = Mutex<(@Sendable (String) throws -> String)?>(nil)

  /// Calls the closure inline for each item.
  public func map(items: [String], transform: @escaping @Sendable (String) throws -> String) throws -> [String] {
    try items.map(transform)
  }

  /// A record through the closure, both ways.
  public func adjust(item: ClipItem, change: @escaping @Sendable (ClipItem, Int) throws -> ClipItem) throws -> ClipItem {
    try change(item, 1)
  }

  /// A closure that returns nothing: a failure of the Rust closure is ignored.
  public func count(limit: Int, report: @escaping @Sendable (Int) throws -> Void) {
    for value in 1...max(limit, 1) {
      try? report(value)
    }
  }

  /// Keeps the closure for later calls, from any thread.
  public func store(transform: @escaping @Sendable (String) throws -> String) {
    stored.withLock { $0 = transform }
  }

  public func callStored(text: String) throws -> String {
    guard let transform = stored.withLock({ $0 }) else {
      throw RexcFixtureError.nothingStored
    }
    return try transform(text)
  }

  public func releaseStored() {
    stored.withLock { $0 = nil }
  }

  /// Calls the closure `times` times, feeding each result into the next call (the benchmark).
  public func iterate(times: Int, start: Int, step: @escaping @Sendable (Int) throws -> Int) throws -> Int {
    // A while loop: a debug build allocates for a Range iterator, and the benchmark counts allocations.
    var value = start
    var index = 0
    while index < times {
      value = try step(value)
      index += 1
    }
    return value
  }

  /// An async closure: Rust runs its future.
  public func mapAsync(text: String, transform: @escaping @Sendable (String) async throws -> String) async throws -> String {
    try await transform(text) + "!"
  }

  /// A closure of eight arguments, the most a closure parameter takes, of several kinds.
  public func spread(join: @escaping @Sendable (Int32, Int, Double, Bool, String, Float, [Int32], Data) throws -> String) throws -> String {
    try join(1, 2, 3.5, true, "five", 6.5, [7], Data([8, 9]))
  }

  /// A closure of every primitive kind: Swift calls it with its values in 64-bit slots, nothing encoded or allocated.
  public func mix(times: Int, f: @escaping @Sendable (Int32, Int, Float, Double, Bool) throws -> Double) throws -> Double {
    var total = 0.0
    var index = 0
    while index < times {
      total += try f(-3, Int.min + 1, -1.5, 2.25, index % 2 == 0)
      index += 1
    }
    return total
  }

  /// A plain member that the closures call back into.
  public func twice(value: Int) -> Int {
    value * 2
  }

  public func hasProfiles() -> Bool {
    profilesOrNull != nil
  }

  public func createProfile(item: ClipItem) throws -> Bool {
    try profiles.create(item)
  }

  public func releaseProfile(id: Int) throws {
    try profiles.release(id)
  }

  public func hasStepper() -> Bool {
    stepperOrNull != nil
  }

  public func stepInstalled(value: Int) throws -> Int {
    try stepper(value)
  }

  /// The sum of what the closure returns, called `times` times: Rust borrows the bytes and the name for each call.
  public func visitBlob(
    bytes: Data, name: String, times: Int32, visit: @escaping @Sendable (Data, String, Int32) throws -> Int32
  ) throws -> Int32 {
    var sum: Int32 = 0
    var index: Int32 = 0
    while index < times {
      sum += try visit(bytes, name, index)
      index += 1
    }
    return sum
  }

  /// The sum of the values the closure knows: a result that is encoded, though it is as small as a primitive.
  public func sumKnown(times: Int, f: @escaping @Sendable (Int) throws -> Double?) throws -> Double {
    var sum = 0.0
    var index = 0
    while index < times {
      sum += try f(index) ?? 0
      index += 1
    }
    return sum
  }

  /// Calls the installed `stepper` closure `times` times after reading the property once (benchmark parity with `iterate`).
  public func iterateInstalled(times: Int, start: Int) throws -> Int {
    let step = try stepper
    var value = start
    var index = 0
    while index < times {
      value = try step(value)
      index += 1
    }
    return value
  }

  /// Calls `try stepper(value)` on every iteration (measures property lookup + closure call together).
  public func iterateInstalledLookup(times: Int, start: Int) throws -> Int {
    var value = start
    var index = 0
    while index < times {
      value = try stepper(value)
      index += 1
    }
    return value
  }

  public func runAsyncHook(text: String) async throws -> String {
    try await asyncHook(text) + "!"
  }
}

nonisolated enum RexcFixtureError: Error {
  case nothingStored
}
