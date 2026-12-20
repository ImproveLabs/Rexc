import ExpoModulesMacrosCore
import Foundation
import RexcMacrosCore
import SwiftSyntaxMacroExpansion
import SwiftSyntaxMacrosGenericTestSupport
import Testing

/// A Spec as `rexc-codegen` writes it, and the class that implements it.
private let clipboardSpec = """
  @RexcSpec(
    name: "Clipboard",
    implementation: Clipboard.self,
    fingerprints: ["add": "00000000000000a1", "echo": "00000000000000a2", "pick": "00000000000000a3", "ready": "00000000000000a4", "title": "00000000000000a5", "set:title": "00000000000000a5", "peek": "00000000000000a6", "map": "00000000000000a7", "secret": "00000000000000a8", "changed": "00000000000000b1", "cleared": "00000000000000b2"],
    events: ["changed", "cleared"],
    observed: ["changed"],
    rs: ["secret"]
  )
  nonisolated public protocol ClipboardSpec: RexcModuleSpec {
    func add(a: Int, b: Int) throws -> Int
    func echo(text: String) throws -> String
    func pick(delay: Int) async throws -> String
    var ready: Bool { get }
    var title: String { get set }
    @MainActor func peek(prefix: String) throws -> String
    func map(items: [String], transform: @escaping @Sendable (String) throws -> String) throws -> [String]
    func secret() throws -> Int
    func changed(_ payload: ClipboardChange)
    func changedObserved()
    func changedUnobserved()
    func cleared()
  }
  """

private let clipboardClass = """
  @RexcModule
  public final class Clipboard: ClipboardSpec {
    public func add(a: Int, b: Int) -> Int { a + b }
  }
  """

/// What a test reads when it fails: the whole expansion.
private func dump(_ expansion: Expansion) -> Comment {
  Comment(rawValue: expansion.source + "\n" + expansion.diagnostics.joined(separator: "\n"))
}

@Suite("@RexcSpec")
struct RexcSpecTests {
  @Test
  func `The Rust half: a vtable entry per member, by name and fingerprint, with the member's convention`() {
    let rexc = expand(clipboardSpec, specs: rexcOnlySpecs)
    #expect(rexc.diagnostics.isEmpty, dump(rexc))
    for entry in [
      #".function("add", 0x00000000000000a1, 0, "#,
      #".function("echo", 0x00000000000000a2, 1, "#,
      #".function("pick", 0x00000000000000a3, 2, "#,
      #".getter("ready", 0x00000000000000a4, 0, "#,
      #".getter("title", 0x00000000000000a5, 1, "#,
      #".setter("title", 0x00000000000000a5, 1, "#,
      #".function("peek", 0x00000000000000a6, 257, "#,
      #".function("map", 0x00000000000000a7, 1, "#,
      #".function("secret", 0x00000000000000a8, 0, "#,
      #".event("changed", 0x00000000000000b1"#,
      #".event("cleared", 0x00000000000000b2"#,
    ] {
      #expect(rexc.source.contains(entry), Comment(rawValue: entry + "\n" + dump(rexc).rawValue))
    }
    // The direct convention: the instance, the arguments as they are, and the error out-parameter last.
    #expect(rexc.source.contains("_rexcDirect(e) {"), dump(rexc))
    #expect(rexc.source.contains("as @convention(c) (UnsafeRawPointer, Int, Int, UnsafeMutablePointer<rexc_buf>) -> Int"), dump(rexc))
    // Each thunk names the implementation, so the call is direct (no existential).
    #expect(rexc.source.contains("_rexcWithSelf(s, as: Clipboard.self)"), dump(rexc))
    #expect(rexc.source.contains("_rexcInstancePointer(Clipboard.self)"), dump(rexc))
    // A sync `@MainActor` member runs through `_rexcOnMain`, which checks the thread.
    #expect(rexc.source.contains(#"_rexcOnMain("Clipboard.peek")"#), dump(rexc))
  }

  @Test
  func `Events become emit functions, and observed events get empty hooks and the listening switch`() {
    let rexc = expand(clipboardSpec, specs: rexcOnlySpecs)
    #expect(rexc.source.contains("_rexcEvents._emit(\"changed\", slot: 0, payload)"), dump(rexc))
    #expect(rexc.source.contains("_rexcEvents._emit(\"cleared\", slot: 1)"), dump(rexc))
    #expect(rexc.source.contains("func changedObserved() {\n"), dump(rexc))
    #expect(rexc.source.contains("func changedUnobserved() {\n"), dump(rexc))
    #expect(rexc.source.contains("case \"changed\":"), dump(rexc))
    #expect(!rexc.source.contains("func clearedObserved()"), dump(rexc))
  }

  @Test
  func `The JavaScript half is Expo's expansion of the requirements, without Rust-only members and events`() {
    let rexc = expand(clipboardSpec, specs: rexcExpoSpecs)
    #expect(rexc.diagnostics.isEmpty, dump(rexc))
    #expect(rexc.source.contains("func _rexcDecorateSpec(object: borrowing JavaScriptObject, in runtime: JavaScriptRuntime) throws"), dump(rexc))
    #expect(rexc.source.contains(#""add""#), dump(rexc))
    #expect(rexc.source.contains(#""pick""#), dump(rexc))
    #expect(!rexc.source.contains("_decorateModule("), dump(rexc))
    // Rust-only members stay out of JavaScript; the vtable still has them.
    let javaScriptHalf = rexc.source.components(separatedBy: "_rexcDecorateSpec").dropFirst().joined()
    #expect(!javaScriptHalf.contains(#""secret""#), dump(rexc))
    #expect(rexc.source.contains(#".function("secret""#), dump(rexc))
    // An event reaches JavaScript and Rust.
    #expect(rexc.source.contains("_rexcEvents._emit(\"changed\", slot: 0, payload)"), dump(rexc))
  }

  @Test
  func `The JavaScript half matches Expo's expansion of the same members on an @ExpoModule class`() {
    let spec = """
      @RexcSpec(name: "Counter", implementation: Counter.self, fingerprints: ["add": "0000000000000001", "label": "0000000000000002"], events: [], observed: [], rs: [])
      public protocol CounterSpec: RexcModuleSpec {
        func add(a: Int, b: Int) throws -> Int
        func label(count: Int) async throws -> String
      }
      """
    let expo = """
      @ExpoModule("Counter")
      public final class Counter {
        @JS func add(a: Int, b: Int) throws -> Int { fatalError() }
        @JS func label(count: Int) async throws -> String { fatalError() }
      }
      """
    let rexc = expand(spec, specs: rexcExpoSpecs)
    let reference = expand(expo, specs: expoSpecs)
    #expect(rexc.diagnostics.isEmpty, dump(rexc))
    let body = { (source: String, name: String) -> String in
      guard let start = source.range(of: "func \(name)(object: borrowing JavaScriptObject") else { return "" }
      let rest = source[start.upperBound...]
      guard let open = rest.firstIndex(of: "{") else { return "" }
      var depth = 0
      var index = open
      while index < rest.endIndex {
        if rest[index] == "{" { depth += 1 }
        if rest[index] == "}" {
          depth -= 1
          if depth == 0 { return String(rest[open...index]) }
        }
        index = rest.index(after: index)
      }
      return ""
    }
    let rexcBody = body(rexc.source, "_rexcDecorateSpec")
    #expect(!rexcBody.isEmpty, dump(rexc))
    #expect(rexcBody == body(reference.source, "_decorateModule"), dump(rexc))
  }

  @Test
  func `Installed closures synthesize accessors and installer on the Spec extension, staying out of JavaScript`() {
    let spec = """
      @RexcSpec(
        name: "Frame",
        implementation: FrameModule.self,
        fingerprints: ["ping": "00000000000000c0", "installProfiles": "00000000000000c1", "installDecider": "00000000000000c2"],
        events: [],
        observed: [],
        rs: ["installProfiles", "installDecider"],
        installed: ["profiles", "decider"]
      )
      nonisolated public protocol FrameSpec: RexcModuleSpec {
        func ping() throws -> Int
        var profiles: FrameProfiles { get throws }
        var profilesOrNull: FrameProfiles? { get }
        func installProfiles(create: @escaping @Sendable (String) throws -> Bool, release: @escaping @Sendable (Int64) throws -> Void) throws
        var decider: @Sendable (Int32) throws -> Int32 { get throws }
        var deciderOrNull: (@Sendable (Int32) throws -> Int32)? { get }
        func installDecider(run: @escaping @Sendable (Int32) throws -> Int32) throws
      }
      """
    let rexc = expand(spec, specs: rexcExpoSpecs)
    #expect(rexc.diagnostics.isEmpty, dump(rexc))
    // Vtable has the installer functions and none of the accessors.
    #expect(rexc.source.contains(#".function("installProfiles", 0x00000000000000c1"#), dump(rexc))
    #expect(rexc.source.contains(#".function("installDecider", 0x00000000000000c2"#), dump(rexc))
    #expect(!rexc.source.contains(#".getter("profiles""#), dump(rexc))
    #expect(!rexc.source.contains(#".getter("profilesOrNull""#), dump(rexc))
    #expect(!rexc.source.contains(#".getter("decider""#), dump(rexc))
    // Extension synthesizes both multi-closure holder and single-closure accessors.
    #expect(rexc.source.contains(#"try _rexcInstalled.require(0, member: "profiles", as: (FrameProfiles).self)"#), dump(rexc))
    #expect(rexc.source.contains("_rexcInstalled.get(0, as: (FrameProfiles).self)"), dump(rexc))
    #expect(rexc.source.contains("_rexcInstalled.set(0, FrameProfiles(create: create, release: release))"), dump(rexc))
    #expect(rexc.source.contains(#"try _rexcInstalled.require(1, member: "decider", as: _rexcSpec_FrameSpec.Slot1.self).value"#), dump(rexc))
    #expect(rexc.source.contains("_rexcInstalled.set(1, _rexcSpec_FrameSpec.Slot1(value: run))"), dump(rexc))
    // JavaScript and Node halves include `ping` and omit installed closures completely.
    let decorateStart = rexc.source.range(of: "func _rexcDecorateSpec")
    #expect(decorateStart != nil, dump(rexc))
    if let decorateStart {
      let decorateTail = String(rexc.source[decorateStart.lowerBound...])
      let decorateEnd = decorateTail.range(of: "\n  }")?.upperBound ?? decorateTail.endIndex
      let javaScriptHalf = String(decorateTail[..<decorateEnd])
      #expect(javaScriptHalf.contains(#""ping""#), dump(rexc))
      #expect(!javaScriptHalf.contains("installProfiles"), dump(rexc))
      #expect(!javaScriptHalf.contains("profiles"), dump(rexc))
    }
    let node = expand(spec, specs: rexcNodeSpecs)
    #expect(node.diagnostics.isEmpty, dump(node))
    let nodeHalf = node.source.components(separatedBy: "#if REXC_NODE").dropFirst().first?.components(separatedBy: "#endif").first ?? ""
    #expect(nodeHalf.contains(#".directFunction("ping""#), dump(node))
    #expect(!nodeHalf.contains("installProfiles"), dump(node))
    #expect(!nodeHalf.contains("installDecider"), dump(node))
  }

  @Test
  func `A Spec with no implementation argument is refused`() {
    let rexc = expand(
      """
      @RexcSpec(name: "Counter", fingerprints: [:], events: [], observed: [], rs: [])
      public protocol CounterSpec: RexcModuleSpec {
        func add(a: Int, b: Int) throws -> Int
      }
      """,
      specs: rexcOnlySpecs
    )
    #expect(!rexc.diagnostics.isEmpty, dump(rexc))
  }
}

@Suite("@RexcModule")
struct RexcModuleTests {
  @Test
  func `@RexcModule registers the class and exports its vtable`() {
    let rexc = expand(clipboardClass, specs: rexcOnlySpecs)
    #expect(rexc.diagnostics.isEmpty, dump(rexc))
    #expect(rexc.source.contains("@c(rexc_apple_Clipboard_vtable)"), dump(rexc))
    #expect(rexc.source.contains("return Clipboard._rexcVTable.pointer"), dump(rexc))
    #expect(rexc.source.contains("nonisolated public let _rexcEvents = RexcEventDispatcher(module: Clipboard._rexcName)"), dump(rexc))
    #expect(rexc.source.contains("nonisolated public static func _rexcCreate() -> any RexcModule"), dump(rexc))
  }

  @Test
  func `With Expo, @RexcModule is Expo's module and decorates it with the Spec's JavaScript half`() {
    let rexc = expand(
      """
      @RexcModule
      public final class Clipboard: ClipboardSpec {
        public func add(a: Int, b: Int) -> Int { a + b }
        @JS func describe(value: JavaScriptValue) -> String { "" }
      }
      """,
      specs: rexcExpoSpecs
    )
    #expect(rexc.diagnostics.isEmpty, dump(rexc))
    #expect(rexc.source.contains("try _rexcDecorateSpec(object: object, in: runtime)"), dump(rexc))
    #expect(rexc.source.contains(#""describe""#), dump(rexc))
    #expect(rexc.source.contains("nonisolated public static var _jsName: String {\n    _rexcName\n  }"), dump(rexc))
  }

  @Test
  func `A class with no Spec is refused`() {
    for specs in [rexcOnlySpecs, rexcExpoSpecs] {
      let rexc = expand("@RexcModule\npublic final class Clipboard {\n  public func add(a: Int, b: Int) -> Int { a + b }\n}", specs: specs)
      #expect(rexc.diagnostics.contains { $0.contains("error") && $0.contains("Spec") }, dump(rexc))
    }
  }

  @Test
  func `A hand-written @Rexc member says to declare it in Rust`() {
    let rexc = expand(
      """
      @RexcModule
      public final class Clipboard: ClipboardSpec {
        @Rexc func add(a: Int, b: Int) -> Int { a + b }
      }
      """,
      specs: rexcOnlySpecs
    )
    #expect(rexc.diagnostics.contains { $0.contains("error") && $0.contains("Rust") }, dump(rexc))
  }

  @Test
  func `An @Event property is refused: events are declared in Rust`() {
    let rexc = expand(
      """
      @RexcModule
      public final class Clipboard: ClipboardSpec {
        @Event var changed: (Int) -> Void
      }
      """,
      specs: rexcOnlySpecs
    )
    #expect(rexc.diagnostics.contains { $0.contains("error") && $0.contains("Rust") }, dump(rexc))
  }
}
