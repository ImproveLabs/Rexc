import ExpoModulesMacrosCore
import SwiftSyntax
import SwiftSyntaxBuilder
import SwiftSyntaxMacros

// The Node half: `@RexcSpec` and `@RexcRecord` without expo-modules-core add, under `#if REXC_NODE`, the code that lets Bun
// and Node call the module through Node-API with no table, codec or manifest in between: the way Expo's `@ExpoModule`
// emits `_decorateModule(object:in:)`, one host function per member that converts each argument by its static type,
// calls the member and converts the result.
//
// - a Spec gets a C function `rexc_node_<Class>_definition` (a peer named `_rexcNode_<Spec>`) that returns the module's
//   `RexcNodeDefinition`: one `RexcNodeMember` per member JavaScript calls and one `RexcNodeEvent` per event;
// - a record gets a `RexcNodeRepresentable` conformance whose witnesses read and write a plain object.
//
// A target that wants the Node half depends on RexcNodeAPI, defines `REXC_NODE` (`swiftSettings: [.define("REXC_NODE")]`)
// and imports RexcNodeAPI under `#if REXC_NODE`; without the define, the expansion is an inactive `#if`. A compilation
// condition, not `canImport(RexcNodeAPI)`: whether a module can be imported depends on what else the build directory
// holds (`swift test` builds RexcNodeAPI beside the fixture), which made the fixture pick up a Node half it does not link.

/// The Node definition of a Spec: `rexc_node_<Class>_definition`. Rust-only members, setters and events are left out.
func rexcNodeDefinition(of spec: RexcSpec) -> DeclSyntax {
  let model = spec.model
  let className = model.className
  let members = spec.javaScriptMembers.filter { $0.kind != .setter }.compactMap { rexcNodeMember($0, spec: spec) }
  // An event whose payload is a platform object has no Node form yet: JavaScript on Bun and Node doesn't hear it.
  let events = model.events.filter { !$0.rs && !($0.payloadType?.contains("SharedRef") ?? false) }.map { event in
    event.payloadType.map { ".payload(\(stringLiteral(event.name)), (\($0)).self)" } ?? ".bare(\(stringLiteral(event.name)))"
  }
  let membersList = members.isEmpty ? "[]" : "[\n\(members.joined(separator: ",\n"))\n]"
  let eventsList = events.isEmpty ? "[]" : "[\(events.joined(separator: ", "))]"
  return """
    #if REXC_NODE
    @c(rexc_node_\(raw: className)_definition)
    nonisolated public func _rexcNode_\(raw: model.spec)() -> UnsafeRawPointer {
      RexcNodeDefinition.of(\(raw: className).self) { module in
        RexcNodeDefinition(
          name: \(raw: className)._rexcName,
          className: \(literal: className),
          vtable: \(raw: className)._rexcVTable,
          dispatcher: module._rexcEvents,
          events: \(raw: eventsList),
          members: \(raw: membersList)
        )
      }
    }
    #endif
    """
}

/// One member: decode each argument by its static type, call, encode the result.
private func rexcNodeMember(_ member: RexcMemberModel, spec: RexcSpec) -> String? {
  let className = spec.model.className
  let name = stringLiteral(member.name)
  // The Node half doesn't pass closures or buffers yet (PLAN.md). The member still exists, so that a module with
  // such members builds as an add-on, and calling it says why it can't run.
  let types = member.parameters.map(\.type) + [member.returnType ?? ""]
  if member.parameters.contains(where: { $0.closure != nil })
    || types.contains(where: { $0.contains("RexcBuffer") || $0.contains("SharedRef") })
  {
    let message = stringLiteral("'\(member.name)' takes or returns a closure, a RexcBuffer or a SharedRef, which Rexc's Node half can't pass yet")
    let stub = "{ _ in throw RexcNodeError(.type, code: \"ERR_REXC_NOT_ON_NODE\", \(message)) }"
    return member.kind == .getter
      ? ".getter(\(name)) \(stub)"
      : ".function(\(name), required: 0, parameters: \(member.parameters.count)) \(stub)"
  }
  let helper = "\(spec.namespace).m\(member.index)"
  switch member.kind {
  case .setter:
    return nil
  case .getter:
    // An async getter has no Node half (none of Rexc's fixtures has one).
    guard !member.isAsync else { return nil }
    return ".getter(\(name)) { a in try a.encode(try \(helper)(module)) }"
  case .function:
    let mainSync = member.isolation == "MainActor" && !member.isAsync
    let captured = (["module"] + member.parameters.indices.map { "a\($0)" }).joined(separator: ", ")
    let decodes = member.parameters.enumerated().map { index, parameter in
      "let a\(index) = try a.decode(\(index), \(stringLiteral(parameter.name)), (\(parameter.type)).self)"
    } + (mainSync ? ["let _rexcCaptured = _RexcUnchecked((\(captured)))"] : [])
    let direct = "\(helper)(\((["module"] + member.parameters.indices.map { "a\($0)" }).joined(separator: ", ")))"
    let onMain = member.isolation == "MainActor"
    // A sync `@MainActor` member runs in place when called from the main thread (Bun and Node call from it).
    let call = onMain && !member.isAsync
      ? "_rexcOnMain(\(stringLiteral(className + "." + member.name))) { let (\(captured)) = _rexcCaptured.value; return try \(direct) }"
      : direct
    // Trailing optionals may be left out, as in Expo.
    let required = member.parameters.count - member.parameters.reversed().prefix { isOptional($0.type) }.count
    let counts = "required: \(required), parameters: \(member.parameters.count)"
    if member.isAsync {
      let operation = member.returnType == nil
        ? "try await \(call)\nreturn .undefined"
        : "let r = try await \(call)\nreturn RexcNodeValue(r)"
      // A `@MainActor` member's task starts on the main actor (`asyncOnMain`), with no hop through the global executor.
      return """
        .\(onMain ? "asyncOnMain" : "async")(\(name), \(counts)) { a in
        \((decodes + ["return {\(onMain ? " @MainActor in" : "")\n\(operation)\n}"]).joined(separator: "\n"))
        }
        """
    }
    let result = member.returnType == nil
      ? ["try \(call)", "return a.undefined"]
      : ["return try a.encode(try \(call))"]
    return """
      .function(\(name), \(counts)) { a in
      \((decodes + result).joined(separator: "\n"))
      }
      """
  }
}

private func isOptional(_ type: String) -> Bool {
  type.hasSuffix("?") || type.hasPrefix("Optional<")
}

// MARK: - Records

/// `@RexcRecord` without expo-modules-core, with the Node half: `RexcRecordMacro`'s expansion, and a
/// `RexcNodeRepresentable` conformance whose witnesses exist where RexcNodeAPI does.
public struct RexcNodeRecordMacro: MemberMacro, ExtensionMacro {
  public static func expansion(
    of node: AttributeSyntax,
    providingMembersOf declaration: some DeclGroupSyntax,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [DeclSyntax] {
    try RexcRecordMacro.expansion(of: node, providingMembersOf: declaration, conformingTo: protocols, in: context)
  }

  public static func expansion(
    of node: AttributeSyntax,
    attachedTo declaration: some DeclGroupSyntax,
    providingExtensionsOf type: some TypeSyntaxProtocol,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [ExtensionDeclSyntax] {
    let extensions = try RexcRecordMacro.expansion(
      of: node, attachedTo: declaration, providingExtensionsOf: type, conformingTo: protocols, in: context)
    guard protocols.contains(where: { $0.trimmedDescription == "RexcNodeRepresentable" }),
      let structDecl = declaration.as(StructDeclSyntax.self)
    else {
      return extensions
    }
    return extensions + [rexcNodeRecordExtension(recordModel(structDecl), type: type)]
  }
}

func rexcNodeRecordExtension(_ record: RexcRecordModel, type: some TypeSyntaxProtocol) -> ExtensionDeclSyntax {
  let reads = record.fields.map { field in
    "self.\(field.name) = try object.field(\(stringLiteral(withoutBackticks(field.name))), (\(field.type)).self, hasDefault: \(field.hasDefault))"
  }.joined(separator: "\n")
  let encodeBody: String
  if record.fields.isEmpty {
    encodeBody = "try RexcNodeObject(env, record: \(stringLiteral(record.name))).value"
  } else {
    let fieldNames = record.fields.map { withoutBackticks($0.name) }.joined(separator: ",")
    let fills = record.fields.enumerated().map { idx, field in
      "args[\(idx)] = try self.\(field.name)._rexcNodeEncode(env)"
    }.joined(separator: "\n")
    encodeBody = """
      try RexcNodeObject.makeRecord(env, Self.self, fields: \(stringLiteral(fieldNames)), count: \(record.fields.count)) { args throws(RexcNodeError) in
      \(fills)
      }
      """
  }
  return DeclSyntax(
    """
    extension \(type.trimmed): RexcNodeRepresentable {
      #if REXC_NODE
      nonisolated public init(_rexcNode object: RexcNodeObject) throws(RexcNodeError) {
        \(raw: reads)
      }
      nonisolated public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Self {
        try Self(_rexcNode: RexcNodeObject(value, env, record: \(literal: record.name)))
      }
      nonisolated public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
        \(raw: encodeBody)
      }
      #endif
    }
    """
  ).cast(ExtensionDeclSyntax.self)
}
