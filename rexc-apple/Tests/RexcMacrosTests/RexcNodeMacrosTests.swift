// The Node half of `@RexcSpec` and `@RexcRecord` (RexcNodeMacros.swift): what a build without expo-modules-core adds
// under `#if REXC_NODE` so that Bun and Node call the module through Node-API.
import Foundation
import RexcMacrosCore
import SwiftSyntaxMacroExpansion
import SwiftSyntaxMacros
import Testing

/// The Rexc macros of a build without expo-modules-core, with records' Node half.
let rexcNodeSpecs: [String: MacroSpec] = rexcOnlySpecs.merging(
  ["RexcRecord": MacroSpec(type: RexcNodeRecordMacro.self, conformances: ["RexcEncodable", "RexcDecodable", "Sendable", "RexcNodeRepresentable"])],
  uniquingKeysWith: { $1 }
)

/// Every kind of member, events with and without payloads, a Rust-only member and a setter.
private let geometrySpec = """
  @RexcSpec(
    name: "Geometry",
    implementation: GeometryModule.self,
    fingerprints: ["noop": "0000000000000001", "fail": "0000000000000002", "area": "0000000000000003", "move": "0000000000000004", "later": "0000000000000005", "fetch": "0000000000000006", "version": "0000000000000007", "scale": "0000000000000008", "set:scale": "0000000000000008", "peek": "0000000000000009", "secret": "000000000000000a", "tick": "000000000000000b", "ping": "000000000000000c"],
    events: ["tick", "ping"],
    observed: [],
    rs: ["secret"]
  )
  nonisolated public protocol GeometrySpec: RexcModuleSpec {
    func noop() throws
    func fail(code: String) throws
    func area(shape: Shape, scale: Double?) throws -> Double
    func move(point: Point, offset: Point, times: Int?) throws -> Point
    func later(ms: Int) async throws
    func fetch(names: [String: [Point?]], tail: [String]?) async throws -> [Shape]
    var version: String { get }
    var scale: Double { get set }
    @MainActor func peek() throws -> Int
    func secret() throws -> Int
    func tick(_ payload: Point)
    func ping()
  }
  """

@Suite("The Node half")
struct RexcNodeMacrosTests {
  @Test
  func `one Node-API function per member JavaScript calls, decoding each argument by its static type`() {
    let new = expand(geometrySpec, specs: rexcNodeSpecs)
    #expect(new.diagnostics.isEmpty, "\(new.diagnostics)")
    let expected = #"""
      #if REXC_NODE
      @c(rexc_node_GeometryModule_definition)
      nonisolated public func _rexcNode_GeometrySpec() -> UnsafeRawPointer {
        RexcNodeDefinition.of(GeometryModule.self) { module in
          RexcNodeDefinition(
            name: GeometryModule._rexcName,
            className: "GeometryModule",
            vtable: GeometryModule._rexcVTable,
            dispatcher: module._rexcEvents,
            events: [.payload("tick", (Point).self), .bare("ping")],
            members: [
              .function("noop", required: 0, parameters: 0) { a in
                try _rexcSpec_GeometrySpec.m0(module)
                return a.undefined
              },
              .function("fail", required: 1, parameters: 1) { a in
                let a0 = try a.decode(0, "code", (String).self)
                try _rexcSpec_GeometrySpec.m1(module, a0)
                return a.undefined
              },
              .function("area", required: 1, parameters: 2) { a in
                let a0 = try a.decode(0, "shape", (Shape).self)
                let a1 = try a.decode(1, "scale", (Double?).self)
                return try a.encode(try _rexcSpec_GeometrySpec.m2(module, a0, a1))
              },
              .function("move", required: 2, parameters: 3) { a in
                let a0 = try a.decode(0, "point", (Point).self)
                let a1 = try a.decode(1, "offset", (Point).self)
                let a2 = try a.decode(2, "times", (Int?).self)
                return try a.encode(try _rexcSpec_GeometrySpec.m3(module, a0, a1, a2))
              },
              .async("later", required: 1, parameters: 1) { a in
                let a0 = try a.decode(0, "ms", (Int).self)
                return {
                  try await _rexcSpec_GeometrySpec.m4(module, a0)
                  return .undefined
                }
              },
      """#
    #expect(new.source.contains(expected), "\(new.source)")
    #expect(new.source.contains(#".getter("version") { a in"#), "\(new.source)")
    #expect(new.source.contains(#"_rexcOnMain("GeometryModule.peek")"#), "\(new.source)")
    // Rust-only members have no Node half; a property has its getter only.
    let node = new.source.components(separatedBy: "#if REXC_NODE").dropFirst().joined()
    #expect(!node.contains(#""secret""#), "\(new.source)")
    #expect(node.contains(#".getter("scale")"#), "\(new.source)")
    #expect(!node.contains("set:scale"), "\(new.source)")
  }

  @Test
  func `a record reads and writes a plain object`() {
    let new = expand(
      """
      @RexcRecord
      public struct Point {
        public var x: Double = 0
        public var `extension`: Double
      }
      """,
      specs: rexcNodeSpecs
    )
    let expected = #"""
      extension Point: RexcNodeRepresentable {
        #if REXC_NODE
        nonisolated public init(_rexcNode object: RexcNodeObject) throws(RexcNodeError) {
          self.x = try object.field("x", (Double).self, hasDefault: true)
          self.`extension` = try object.field("extension", (Double).self, hasDefault: false)
        }
        nonisolated public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Self {
          try Self(_rexcNode: RexcNodeObject(value, env, record: "Point"))
        }
        nonisolated public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
          try RexcNodeObject.makeRecord(env, Self.self, fields: "x,extension", count: 2) { args throws(RexcNodeError) in
            args[0] = try self.x._rexcNodeEncode(env)
            args[1] = try self.`extension`._rexcNodeEncode(env)
          }
        }
        #endif
      }
      """#
    #expect(new.source.contains(expected))
  }

  @Test
  func `a member passing a SharedRef says it can't run on Node, and an event carrying one is left out`() {
    let new = expand(
      """
      @RexcSpec(name: "Store", implementation: Store.self, fingerprints: ["make": "0000000000000001", "item": "0000000000000002", "changed": "0000000000000003"], events: ["item", "changed"], observed: [], rs: [])
      public protocol StoreSpec: RexcModuleSpec {
        func make() throws -> SharedRef<Item>
        func item(_ payload: SharedRef<Item>)
        func changed()
      }
      """,
      specs: rexcNodeSpecs
    )
    #expect(new.diagnostics.isEmpty, "\(new.diagnostics)")
    #expect(new.source.contains("'make' takes or returns a closure, a RexcBuffer or a SharedRef"), "\(new.source)")
    #expect(new.source.contains("events: [.bare(\"changed\")]"), "\(new.source)")
  }
}
