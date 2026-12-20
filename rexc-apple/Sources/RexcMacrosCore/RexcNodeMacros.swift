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
  let jsMembers = spec.javaScriptMembers.filter { $0.kind != .setter }
  let members = jsMembers.compactMap { rexcNodeMember($0, spec: spec) }
  let directMembers = jsMembers.compactMap { rexcNodeDirectMember($0) }
  // An event whose payload is a platform object has no Node form yet: JavaScript on Bun and Node doesn't hear it.
  let events = model.events.filter { !$0.rs && !($0.payloadType?.contains("SharedRef") ?? false) }.map { event in
    event.payloadType.map { ".payload(\(stringLiteral(event.name)), (\($0)).self)" } ?? ".bare(\(stringLiteral(event.name)))"
  }
  let membersList = members.isEmpty ? "[]" : "[\n\(members.joined(separator: ",\n"))\n]"
  let eventsList = events.isEmpty ? "[]" : "[\(events.joined(separator: ", "))]"
  let directArg = directMembers.isEmpty ? "" : ",\n        directMembers: [\n\(directMembers.joined(separator: ",\n"))\n        ]"
  return """
    #if REXC_NODE
    @c(rexc_node_\(raw: className)_definition)
    nonisolated public func _rexcNode_\(raw: model.spec)() -> UnsafeRawPointer {
      RexcNodeDefinition.lazy(\(raw: className).self) {
        RexcNodeDefinition(
          name: \(raw: className)._rexcName,
          className: \(literal: className),
          vtable: \(raw: className)._rexcVTable,
          dispatcher: { _rexcSelf(_rexcInstancePointer(\(raw: className).self), as: \(raw: className).self)._rexcEvents },
          events: \(raw: eventsList),
          members: \(raw: membersList)\(raw: directArg)
        )
      }
    }
    #endif
    """
}

private func ffiScalarName(_ type: String) -> String? {
  switch type {
  case "Bool", "Swift.Bool": return "bool"
  case "Int8", "Swift.Int8": return "i8"
  case "Int16", "Swift.Int16": return "i16"
  case "Int32", "Swift.Int32": return "i32"
  case "Int64", "Swift.Int64": return "i64"
  case "UInt8", "Swift.UInt8": return "u8"
  case "UInt16", "Swift.UInt16": return "u16"
  case "UInt32", "Swift.UInt32": return "u32"
  case "UInt64", "Swift.UInt64": return "u64"
  case "Int", "Swift.Int": return "int"
  case "UInt", "Swift.UInt": return "uint"
  case "Float", "Swift.Float": return "f32"
  case "Double", "Swift.Double": return "f64"
  default: return nil
  }
}

/// Metadata entry for `bun:ffi` direct C-ABI binding when the member is non-main-actor `REXC_ABI_DIRECT`
/// and every parameter and return type is a primitive scalar (or void).
private func rexcNodeDirectMember(_ member: RexcMemberModel) -> String? {
  guard member.abi == .direct, member.isolation == nil, !member.isAsync else { return nil }
  guard member.kind == .function || member.kind == .getter else { return nil }
  var args: [String] = []
  for p in member.parameters {
    guard let s = ffiScalarName(p.type) else { return nil }
    args.append(stringLiteral(s))
  }
  let ret: String
  if let r = member.returnType {
    guard let s = ffiScalarName(r) else { return nil }
    ret = s
  } else {
    ret = "void"
  }
  let getterFlag = member.kind == .getter ? "isGetter: true, " : ""
  return "RexcNodeDirectMember(name: \(stringLiteral(member.name)), \(getterFlag)args: [\(args.joined(separator: ", "))], ret: \(stringLiteral(ret)))"
}

private func isUnsupportedOnNode(_ member: RexcMemberModel) -> Bool {
  let types = member.parameters.map(\.type) + [member.returnType ?? ""]
  return member.parameters.contains(where: { $0.closure != nil })
    || types.contains(where: { $0.contains("RexcBuffer") || $0.contains("SharedRef") })
}

/// One member: decode each argument by its static type, call, encode the result.
private func rexcNodeMember(_ member: RexcMemberModel, spec: RexcSpec) -> String? {
  let className = spec.model.className
  let name = stringLiteral(member.name)
  // The Node half doesn't pass closures or buffers yet (PLAN.md). The member still exists, so that a module with
  // such members builds as an add-on, and calling it says why it can't run.
  if isUnsupportedOnNode(member) {
    let message = stringLiteral("'\(member.name)' takes or returns a closure, a RexcBuffer or a SharedRef, which Rexc's Node half can't pass yet")
    let stub = "{ _ in throw RexcNodeError(.type, code: \"ERR_REXC_NOT_ON_NODE\", \(message)) }"
    return member.kind == .getter
      ? ".getter(\(name)) \(stub)"
      : ".function(\(name), required: 0, parameters: \(member.parameters.count)) \(stub)"
  }
  let helper = "\(spec.namespace).m\(member.index)"
  let instanceExpr = "_rexcSelf(_rexcInstancePointer(\(className).self), as: \(className).self)"
  switch member.kind {
  case .setter:
    return nil
  case .getter:
    // An async getter has no Node half (none of Rexc's fixtures has one).
    guard !member.isAsync else { return nil }
    return """
      .directGetter(\(name)) { env, _ in
        guard let env else { return nil }
        do {
          let module = \(instanceExpr)
          return try _rexcNodeEncodeResult(env, try \(helper)(module))
        } catch {
          _rexcNodeThrowError(env, \(name), isGetter: true, error)
          return nil
        }
      }
      """
  case .function:
    let mainSync = member.isolation == "MainActor" && !member.isAsync
    let captured = (["module"] + member.parameters.indices.map { "a\($0)" }).joined(separator: ", ")
    let onMain = member.isolation == "MainActor"
    // Trailing optionals may be left out, as in Expo.
    let required = member.parameters.count - member.parameters.reversed().prefix { isOptional($0.type) }.count
    let counts = "required: \(required), parameters: \(member.parameters.count)"
    if member.isAsync {
      let decodes = member.parameters.enumerated().map { index, parameter in
        "let a\(index) = try a.decode(\(index), \(stringLiteral(parameter.name)), (\(parameter.type)).self)"
      }
      let direct = "\(helper)(\((["module"] + member.parameters.indices.map { "a\($0)" }).joined(separator: ", ")))"
      let operation = member.returnType == nil
        ? "try await \(direct)\nreturn .undefined"
        : "let r = try await \(direct)\nreturn RexcNodeValue(r)"
      // A `@MainActor` member's task starts on the main actor (`asyncOnMain`), with no hop through the global executor.
      return """
        .\(onMain ? "asyncOnMain" : "async")(\(name), \(counts)) { a in
        let module = \(instanceExpr)
        \((decodes + ["return {\(onMain ? " @MainActor in" : "")\n\(operation)\n}"]).joined(separator: "\n"))
        }
        """
    }
    // Specialized @convention(c) napi_callback for sync functions.
    let paramCount = member.parameters.count
    var lines: [String] = ["guard let env else { return nil }"]
    if paramCount == 0 {
      lines.append("var _argc = 0")
      lines.append("napi_get_cb_info(env, info, &_argc, nil, nil, nil)")
    } else {
      let tupleInit = Array(repeating: "nil as OpaquePointer?", count: paramCount).joined(separator: ", ")
      lines.append("var _argc = \(paramCount)")
      lines.append("var _args: (\(Array(repeating: "OpaquePointer?", count: paramCount).joined(separator: ", "))) = (\(tupleInit))")
      lines.append("withUnsafeMutablePointer(to: &_args) { _ptr in")
      lines.append("  _ptr.withMemoryRebound(to: OpaquePointer?.self, capacity: \(paramCount)) { _buf in")
      lines.append("    napi_get_cb_info(env, info, &_argc, _buf, nil, nil)")
      lines.append("  }")
      lines.append("}")
    }
    lines.append("if _argc < \(required) || _argc > \(paramCount) {")
    lines.append("  _rexcNodeThrowArity(env, \(name), received: _argc, required: \(required), parameters: \(paramCount))")
    lines.append("  return nil")
    lines.append("}")
    lines.append("do {")
    lines.append("  let module = \(instanceExpr)")
    for (index, parameter) in member.parameters.enumerated() {
      let accessor = paramCount == 1 ? "_args" : "_args.\(index)"
      let pType = parameter.type
      let pName = stringLiteral(parameter.name)
      if index >= required && isOptional(pType) {
        lines.append("  let a\(index): \(pType) = _argc > \(index) ? try _rexcNodeDecodeArg(\(accessor), env, \(pName), \(name), (\(pType)).self) : nil")
      } else if pType == "Int32" || pType == "Swift.Int32" {
        lines.append("  let a\(index) = try _rexcNodeDecodeInt32(\(accessor)!, env, \(pName), \(name))")
      } else {
        lines.append("  let a\(index) = try _rexcNodeDecodeArg(\(accessor), env, \(pName), \(name), (\(pType)).self)")
      }
    }
    if mainSync {
      lines.append("  let _rexcCaptured = _RexcUnchecked((\(captured)))")
    }
    let direct = "\(helper)(\((["module"] + member.parameters.indices.map { "a\($0)" }).joined(separator: ", ")))"
    let call = onMain
      ? "_rexcOnMain(\(stringLiteral(className + "." + member.name))) { let (\(captured)) = _rexcCaptured.value; return try \(direct) }"
      : direct
    if member.returnType == nil {
      lines.append("  try \(call)")
      lines.append("  return _rexcNodeUndefined(env)")
    } else {
      lines.append("  return try _rexcNodeEncodeResult(env, try \(call))")
    }
    lines.append("} catch {")
    lines.append("  _rexcNodeThrowError(env, \(name), isGetter: false, error)")
    lines.append("  return nil")
    lines.append("}")
    return """
      .directFunction(\(name), \(counts)) { env, info in
      \(lines.joined(separator: "\n"))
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
    encodeBody = "return try RexcNodeObject(env, record: \(stringLiteral(record.name))).value"
  } else {
    let count = record.fields.count
    let keyNames = record.fields.map { stringLiteral(withoutBackticks($0.name)) }.joined(separator: ", ")
    let encodedVals = record.fields.map { "try self.\($0.name)._rexcNodeEncode(env) as OpaquePointer?" }.joined(separator: ", ")
    let tupleType = count == 1 ? "OpaquePointer?" : "(\(Array(repeating: "OpaquePointer?", count: count).joined(separator: ", ")))"
    encodeBody = """
      var _fields: \(tupleType) = (\(encodedVals))
      let _result: Result<OpaquePointer, RexcNodeError> = withUnsafePointer(to: &_fields) { _ptr in
        _ptr.withMemoryRebound(to: OpaquePointer?.self, capacity: \(count)) { _buf in
          do throws(RexcNodeError) {
            return .success(try _rexcNodeMakeRecord(env, \(stringLiteral(record.name)), [\(keyNames)], _buf, \(count)))
          } catch {
            return .failure(error)
          }
        }
      }
      return try _result.get()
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
