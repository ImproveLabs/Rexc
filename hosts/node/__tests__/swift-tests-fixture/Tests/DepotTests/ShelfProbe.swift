import CoreGraphics
import Foundation
import RexcTesting
@testable import Depot

@RexcTest extension Ledger {}
@RexcTest extension Vault {}

@RexcTest extension Shelf {
  static func make(capacity: Int) -> Shelf { Shelf(capacity: capacity) }
  static func labelled(_ labels: [String]) -> Shelf? { Shelf(labels: labels) }
  static var living: Int { alive }
}

@RexcTest(only: "put", "take", "box", "find", "boxes", "note") extension Shelf {}

struct Refused: Error, Codable {
  let code: Int
  let reason: String
}

@RexcTest func refuse(code: Int) throws -> String { throw Refused(code: code, reason: "closed") }

/// Answers what it gets.
@RexcTest func echo(_ value: Int) -> Int { value }
@RexcTest func half(of value: Double) -> Double { value / 2 }
@RexcTest func power(of exponent: Int) -> Int { 1 << exponent }
@RexcTest func fraction(over divisor: Double) -> Double { 1 / divisor }

@RexcTest(name: "sizesByLabel") func sizes(_ boxes: [Box], `default`: Size? = nil) -> [String: Size?] {
  Dictionary(boxes.map { ($0.label, `default` ?? $0.size) }) { first, _ in first }
}

@RexcTest func grown(_ frame: CGRect, by size: CGSize) -> CGRect {
  CGRect(origin: frame.origin, size: CGSize(width: frame.width + size.width, height: frame.height + size.height))
}

@RexcTest func hashes(_ ids: Set<UUID>, _ data: Data) -> [String] { ids.map(\.uuidString).sorted() + ["\(data.count)"] }

/// Says something and never returns.
@RexcTest func crash(_ why: String) {
  print("before the crash")
  fatalError(why)
}

/// Waits for the main actor, which only works while it is free.
@RexcTest func ticks(_ count: Int) async -> Int {
  var seen = 0
  while seen < count {
    seen += await Task { @MainActor in 1 }.value
  }
  return seen
}

@MainActor private var visits = 0

@RexcTest @MainActor func visit() -> Int {
  visits += 1
  return visits
}
