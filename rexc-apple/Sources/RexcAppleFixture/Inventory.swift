import Foundation
import RexcCore
#if REXC_NODE
import RexcNodeAPI
#endif
import Synchronization

/// The module of `rust/rexc-apple-fixture/tests/rust_types.rs`: it passes types that Rust declares
/// (`rust/rexc-apple-fixture/src/rexc.rs`).
@RexcModule
public final class Inventory: InventorySpec {
  nonisolated private struct State: Sendable {
    var items: [Item] = []
    var last: Change? = nil
    var reviews: [Review] = []
  }

  private let state = Mutex(State())

  public func apply(change: Change) -> Stock {
    let stock = state.withLock { state -> Stock in
      switch change {
      case .added(let item):
        state.items.append(item)
      case .removed(let id):
        state.items.removeAll { $0.id == id }
      case .moved(let id, let to):
        if let index = state.items.firstIndex(where: { $0.id == id }) {
          state.items[index].location = to
        }
      case .reviewed(let review):
        state.reviews.append(review)
      case .rated(_, let review):
        state.reviews.append(review)
      case .cleared:
        state.items.removeAll()
        state.reviews.removeAll()
      }
      state.last = change
      return Self.stock(of: state)
    }
    changed(change)
    return stock
  }

  public func condition(id: Int) -> Condition? {
    state.withLock { state in state.items.first { $0.id == id }?.condition }
  }

  public func echo(stock: Stock) -> Stock {
    stock
  }

  public func echoJson(value: JsonValue) -> JsonValue {
    value
  }

  public func echoLimits(limits: JsOption<OrderedMap<Int32>>) -> JsOption<OrderedMap<Int32>> {
    limits
  }

  private static func stock(of state: State) -> Stock {
    var byAisle: [String: [Int]] = [:]
    for item in state.items {
      if let aisle = item.location?.aisle {
        byAisle[aisle, default: []].append(item.id)
      }
    }
    let weight = state.items.reduce(0.0) { $0 + Double($1.quantity) * 0.5 }
    return Stock(items: state.items, byAisle: byAisle, lastChange: state.last, weightKg: weight, reviews: state.reviews)
  }
}
