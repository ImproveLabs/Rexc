import Foundation

/// What two lists of parts, by name and version, have in common.
enum Catalogue {
  /// The names of what changed, was added or is gone.
  static func differences(_ built: [String: String], _ other: [String: String]) -> [String] {
    Set(built.keys).union(other.keys).filter { built[$0] != other[$0] }.sorted()
  }

  /// What the server at `address` lists, or nothing if it doesn't answer in time. Blocks its thread.
  static func served(at address: String, timeout: TimeInterval) -> [String: String]? {
    guard let url = URL(string: "http://\(address)/parts") else { return nil }
    nonisolated(unsafe) var parts: [String: String]?
    let done = DispatchSemaphore(value: 0)
    let task = URLSession.shared.dataTask(with: url) { data, _, _ in
      parts = data.flatMap { try? JSONDecoder().decode([String: String].self, from: $0) }
      done.signal()
    }
    task.resume()
    if done.wait(timeout: .now() + timeout) == .timedOut { task.cancel() }
    return parts
  }
}

/// Nothing here has a form in JSON of its own.
struct Route {
  enum Way: String { case left, right }

  var stops: [Stop] = []
  var way: Way?
  let isOpen = true

  struct Stop {
    var name: String
    var at: CGPoint
  }

  static func reversed(_ route: Route) -> Route {
    Route(stops: route.stops.reversed(), way: route.way.map { $0 == .left ? .right : .left })
  }

  static func bounds(of route: Route) -> (width: Double, stops: Int, first: String?) {
    let places = route.stops.map(\.at.x)
    return (places.max().map { $0 - (places.min() ?? 0) } ?? 0, route.stops.count, route.stops.first?.name)
  }

  static func ends(of route: Route) -> (String?, Stop?) { (route.stops.first?.name, route.stops.last) }
}

@MainActor
final class Notice {
  private var shown: [String] = []

  nonisolated static func text(_ changed: [String]) -> String {
    let more = changed.count > 3 ? " and \(changed.count - 3) more" : ""
    return "Changed: \(changed.prefix(3).joined(separator: ", "))\(more)."
  }

  func show(_ changed: [String]) { shown = changed }

  /// What is shown once the main actor has had time for something else.
  func settled() async -> [String] {
    await withCheckedContinuation { continuation in
      DispatchQueue.main.async { continuation.resume() }
    }
    return shown
  }
}
