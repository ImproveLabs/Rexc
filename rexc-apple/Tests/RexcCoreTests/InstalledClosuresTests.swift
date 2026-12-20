import RexcCore
import Synchronization
import Testing

private final class DropCounter: Sendable {
  let dropped = Atomic<Int>(0)
}

private final class DropProbe: Sendable {
  let counter: DropCounter
  init(_ counter: DropCounter) { self.counter = counter }
  deinit { counter.dropped.add(1, ordering: .sequentiallyConsistent) }
}

private struct Group: Sendable {
  let create: @Sendable (String) throws -> Bool
  let release: @Sendable (Int64) throws -> Void
}

@Suite("RexcInstalledClosures")
struct InstalledClosuresTests {
  @Test func `reading before install throws ERR_REXC_NOT_INSTALLED and OrNull returns nil`() {
    let store = RexcInstalledClosures(module: "Frame")
    #expect(store.get(0, as: Group.self) == nil)
    do {
      _ = try store.require(0, member: "profiles", as: Group.self)
      Issue.record("expected RexcNotInstalledError")
    } catch let error as RexcNotInstalledError {
      #expect(error.code == "ERR_REXC_NOT_INSTALLED")
      #expect(error.description.contains("Frame"))
      #expect(error.description.contains("profiles"))
    } catch {
      Issue.record("unexpected error: \(error)")
    }
  }

  @Test func `set then require and reinstall replacing the previous closure`() throws {
    let counter = DropCounter()
    do {
      let store = RexcInstalledClosures(module: "Frame")
      do {
        let probe = DropProbe(counter)
        let first: @Sendable (Int32) throws -> Int32 = { n in
          _ = probe
          return n + 1
        }
        store.set(0, first)
      }
      #expect(counter.dropped.load(ordering: .sequentiallyConsistent) == 0)
      do {
        let f1 = try store.require(0, member: "decider", as: (@Sendable (Int32) throws -> Int32).self)
        #expect(try f1(10) == 11)
        #expect(try store.get(0, as: (@Sendable (Int32) throws -> Int32).self)?(10) == 11)
      }

      // Reinstall replaces the slot; old slot stays retired until `store` is deallocated so lock-free readers never UAF.
      store.set(0, { (n: Int32) throws -> Int32 in n * 2 } as @Sendable (Int32) throws -> Int32)
      let f2 = try store.require(0, member: "decider", as: (@Sendable (Int32) throws -> Int32).self)
      #expect(try f2(10) == 20)
    }
    #expect(counter.dropped.load(ordering: .sequentiallyConsistent) == 1)
  }

  @Test func `overflow slots beyond inline capacity`() throws {
    let store = RexcInstalledClosures(module: "Frame")
    #expect(store.get(40, as: Int.self) == nil)
    store.set(40, 123)
    #expect(try store.require(40, member: "slot40", as: Int.self) == 123)
    store.set(40, 456)
    #expect(store.get(40, as: Int.self) == 456)
  }
}
