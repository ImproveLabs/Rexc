import ExpoModulesMacrosCore
import SwiftDiagnostics
import SwiftSyntax
import SwiftSyntaxBuilder
import SwiftSyntaxMacros

// `@RexcUnion`: a Swift enum whose cases carry values, crossing to Rust as Android's `@Union` crosses (DESIGN.md, "The
// manifest"): an Int32 case index in declaration order, then the case's values in order. A case is
//
// - a tag (`case empty`): nothing follows the index; Rust's variant has no value;
// - one value (`case circle(Double)`, `case id(value: Int)`): that value; Rust's variant holds it;
// - two or more labeled values (`case segment(from: Point, to: Point)`): the values as the fields of a record named
//   after the case (`Segment`), as Android's `data class` variant carries its record.
//
// With expo-modules-core, a union whose every case carries exactly one value is also Expo's `@Union` (the JavaScript
// half, by `UnionMacro` itself). JavaScript can't pass any other union yet: its JavaScript conversions throw
// `ERR_REXC_NOT_IN_JAVASCRIPT`, so a module that passes it still builds and Rust still can.

/// `@RexcUnion` in a build without expo-modules-core: the binary encoding, and a Node half that refuses the value.
public struct RexcUnionMacro: MemberMacro, ExtensionMacro {
  public static func expansion(
    of node: AttributeSyntax,
    providingMembersOf declaration: some DeclGroupSyntax,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [DeclSyntax] {
    guard let model = validUnion(declaration, in: context) else { return [] }
    return rexcUnionMembers(model)
  }

  public static func expansion(
    of node: AttributeSyntax,
    attachedTo declaration: some DeclGroupSyntax,
    providingExtensionsOf type: some TypeSyntaxProtocol,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [ExtensionDeclSyntax] {
    // The member role reports the issues; an invalid union gets no conformance, so no error piles on top of them.
    guard let enumDecl = declaration.as(EnumDeclSyntax.self), unionModel(enumDecl).issues.isEmpty else { return [] }
    var extensions = rexcRecordExtensions(for: type, conformingTo: protocols)
    if protocols.contains(where: { $0.trimmedDescription == "RexcNodeRepresentable" }) {
      extensions.append(rexcNodeUnionExtension(name: enumDecl.name.text, type: type))
    }
    return extensions
  }
}

/// `@RexcUnion` in a build with expo-modules-core: Expo's `@Union` expansion, by `UnionMacro` itself, plus the binary
/// encoding.
public struct RexcExpoUnionMacro: MemberMacro, ExtensionMacro {
  public static func expansion(
    of node: AttributeSyntax,
    providingMembersOf declaration: some DeclGroupSyntax,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [DeclSyntax] {
    guard let model = validUnion(declaration, in: context) else { return [] }
    guard isExpoUnion(model) else { return javaScriptRefusal(model) + rexcUnionMembers(model) }
    let rewrite = RexcRewrite.type(declaration, renaming: ["RexcUnion": "Union"])
    let mapped = RexcMappedContext(base: context, rewrites: [rewrite])
    let rewritten = rewrite.rewritten.asProtocol((any DeclGroupSyntax).self)!
    let unionAttribute = attribute(named: "Union", of: rewritten)!
    let members = try UnionMacro.expansion(
      of: unionAttribute,
      providingMembersOf: rewritten,
      conformingTo: protocols,
      in: mapped
    )
    return members + rexcUnionMembers(model)
  }

  public static func expansion(
    of node: AttributeSyntax,
    attachedTo declaration: some DeclGroupSyntax,
    providingExtensionsOf type: some TypeSyntaxProtocol,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [ExtensionDeclSyntax] {
    guard let enumDecl = declaration.as(EnumDeclSyntax.self) else { return [] }
    let (model, issues) = unionModel(enumDecl)
    guard issues.isEmpty else { return [] }
    let rexcProtocols: Set<String> = ["RexcEncodable", "RexcDecodable", "Sendable"]
    let javaScriptProtocols = protocols.filter { !rexcProtocols.contains($0.trimmedDescription) }
    var extensions: [ExtensionDeclSyntax]
    if isExpoUnion(model) {
      let rewrite = RexcRewrite.type(declaration, renaming: ["RexcUnion": "Union"])
      let mapped = RexcMappedContext(base: context, rewrites: [rewrite])
      let rewritten = rewrite.rewritten.asProtocol((any DeclGroupSyntax).self)!
      let unionAttribute = attribute(named: "Union", of: rewritten)!
      extensions = try UnionMacro.expansion(
        of: unionAttribute,
        attachedTo: rewritten,
        providingExtensionsOf: type,
        conformingTo: javaScriptProtocols,
        in: mapped
      )
    } else if javaScriptProtocols.isEmpty {
      extensions = []
    } else {
      let conformances = javaScriptProtocols.map { "nonisolated \($0.trimmedDescription)" }.joined(separator: ", ")
      extensions = [DeclSyntax("extension \(type.trimmed): \(raw: conformances) {}").cast(ExtensionDeclSyntax.self)]
    }
    return extensions + rexcRecordExtensions(for: type, conformingTo: protocols)
  }
}

/// Whether Expo's `@Union` takes the union: every case carries exactly one value.
private func isExpoUnion(_ union: RexcUnionModel) -> Bool {
  !union.cases.isEmpty && union.cases.allSatisfy { $0.values.count == 1 }
}

/// The JavaScript conversions of a union that Expo's `@Union` doesn't take (a tag, or a case with two or more values):
/// they throw, naming the union, so the module that passes it builds and Rust can still pass it.
private func javaScriptRefusal(_ union: RexcUnionModel) -> [DeclSyntax] {
  let description = StringLiteralExprSyntax(
    content: "JavaScript can't pass the union '\(union.name)' yet: only a union whose every case carries one value crosses to JavaScript"
  )
  let exception = "Exception(name: \"RexcUnionNotInJavaScript\", description: \(description), code: \"ERR_REXC_NOT_IN_JAVASCRIPT\")"
  return [
    """
    nonisolated public static var decodableKinds: JavaScriptValueKinds {
      .all
    }
    """,
    """
    @JavaScriptActor
    public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> Self {
      throw \(raw: exception)
    }
    """,
    """
    @JavaScriptActor
    public static func encode(_ value: Self, in runtime: borrowing JavaScriptRuntime) throws -> JavaScriptValue {
      throw \(raw: exception)
    }
    """,
  ]
}

/// The union of an enum, after reporting what keeps it from crossing; nil when something does.
private func validUnion(_ declaration: some DeclGroupSyntax, in context: some MacroExpansionContext) -> RexcUnionModel? {
  guard let enumDecl = declaration.as(EnumDeclSyntax.self) else {
    context.diagnose(
      Diagnostic(node: declaration, message: RexcDiagnostic("@RexcUnion applies to an enum", id: "rexc-union-not-enum"))
    )
    return nil
  }
  let (model, issues) = unionModel(enumDecl)
  for issue in issues {
    context.diagnose(Diagnostic(node: issue.node, message: RexcDiagnostic(issue.message, id: issue.id)))
  }
  return issues.isEmpty ? model : nil
}

/// The encoding of each case: its index, then its values in order.
func rexcUnionMembers(_ union: RexcUnionModel) -> [DeclSyntax] {
  var encodes: [String] = []
  var decodes: [String] = []
  for (index, unionCase) in union.cases.enumerated() {
    let names = unionCase.values.indices.map { "v\($0)" }
    let pattern = names.isEmpty ? "" : "(" + names.map { "let \($0)" }.joined(separator: ", ") + ")"
    let writes = names.map { "\n  \($0).rexcEncode(into: &writer)" }.joined()
    encodes.append("case .\(unionCase.name)\(pattern):\n  writer.writeFixed(Int32(\(index)))\(writes)")
    let arguments = unionCase.values.map { value in
      (value.label.flatMap { $0 == "_" ? nil : "\($0): " } ?? "") + "try _rexcDecode(&reader)"
    }
    let construction = arguments.isEmpty ? "" : "(" + arguments.joined(separator: ", ") + ")"
    decodes.append("case \(index):\n  self = .\(unionCase.name)\(construction)")
  }
  let encodeBody = union.cases.isEmpty ? "" : "switch self {\n\(encodes.joined(separator: "\n"))\n}"
  // The union's name is an identifier: nothing in it needs escaping in the string literal.
  decodes.append("case let other:\n  throw RexcDecodeError.invalid(\"\\(other) is not a case index of \(union.name)\")")
  let decodeBody = "switch try reader.readFixed(Int32.self) {\n\(decodes.joined(separator: "\n"))\n}"
  return [
    """
    @inlinable nonisolated public func rexcEncode(into writer: inout RexcWriter) {
      \(raw: encodeBody)
    }
    """,
    """
    @inlinable nonisolated public init(rexcFrom reader: inout RexcReader) throws(RexcDecodeError) {
      \(raw: decodeBody)
    }
    """,
  ]
}

/// The Node half of a union: not done yet, so a call that passes one fails naming it (`ERR_REXC_NOT_ON_NODE`) instead of
/// reaching `RexcNodeRepresentable`'s fatal default.
func rexcNodeUnionExtension(name: String, type: some TypeSyntaxProtocol) -> ExtensionDeclSyntax {
  let message = StringLiteralExprSyntax(content: "the union '\(name)' can't cross to Bun or Node yet").description
  return DeclSyntax(
    """
    extension \(type.trimmed): RexcNodeRepresentable {
      #if REXC_NODE
      nonisolated public static func _rexcNodeDecode(_ value: OpaquePointer, _ env: OpaquePointer) throws(RexcNodeError) -> Self {
        throw RexcNodeError(.type, code: "ERR_REXC_NOT_ON_NODE", \(raw: message))
      }
      nonisolated public func _rexcNodeEncode(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
        throw RexcNodeError(.type, code: "ERR_REXC_NOT_ON_NODE", \(raw: message))
      }
      #endif
    }
    """
  ).cast(ExtensionDeclSyntax.self)
}
