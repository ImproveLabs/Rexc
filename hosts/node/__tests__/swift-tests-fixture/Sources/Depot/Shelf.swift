import Foundation

enum Size: String {
  case small
  case large = "extra-large"
}

struct Box: Codable, Equatable {
  var label: String
  var size: Size
  var weight: Double?
  var parts: [Box] = []

  enum CodingKeys: String, CodingKey {
    case label, size, parts
    case weight = "weight-kg"
  }
}

extension Size: Codable {}

struct Overloaded: Error {
  let label: String
}

/// Boxes, in the order they came. It is not `Sendable`.
final class Shelf {
  nonisolated(unsafe) static var alive = 0

  private let capacity: Int
  private(set) var boxes: [Box] = []
  var note: String?

  init(capacity: Int) {
    self.capacity = capacity
    Self.alive += 1
  }

  init?(labels: [String]) {
    if labels.isEmpty { return nil }
    capacity = labels.count
    boxes = labels.map { Box(label: $0, size: .small) }
    Self.alive += 1
  }

  deinit { Self.alive -= 1 }

  /// Puts `box` last, and says how many there are.
  func put(_ box: Box) throws -> Int {
    guard boxes.count < capacity else { throw Overloaded(label: box.label) }
    boxes.append(box)
    return boxes.count
  }

  func take(from other: Shelf) async throws {
    await Task.yield()
    while !other.boxes.isEmpty { _ = try put(other.boxes.removeFirst()) }
  }

  func box(at index: Int) -> Box { boxes[index] }

  func find(_ label: String) -> Box? { boxes.first { $0.label == label } }

  /// Not for a test: it takes a closure.
  private func each(_ body: (Box) -> Void) { boxes.forEach(body) }
}

struct Ledger {
  let owner: String
  private(set) var total = 0

  mutating func add(_ amount: Int) -> Int {
    total += amount
    return total
  }
}

actor Vault {
  let code: String
  private(set) var opened = 0

  init(code: String) { self.code = code }

  func open(with code: String) -> Bool {
    if code == self.code { opened += 1 }
    return code == self.code
  }
}
