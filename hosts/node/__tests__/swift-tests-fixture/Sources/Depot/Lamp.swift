import Foundation

/// A lamp that burns while somebody holds it. The count is the process's.
enum Lamp {
  private static let lock = NSLock()
  private static var holders: Int {
    get { count }
    set { count = newValue }
  }
  nonisolated(unsafe) private static var count = 0

  static func hold() { lock.withLock { holders += 1 } }

  static func drop() {
    lock.withLock {
      guard holders > 0 else { return }
      holders -= 1
    }
  }

  /// How many hold it now.
  static var held: Int { lock.withLock { holders } }

  /// Has no place in JSON, so a test names the other members.
  static func whenDark(_ body: @escaping () -> Void) { body() }
}
