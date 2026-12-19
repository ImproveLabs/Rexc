import ExpoModulesMacrosCore
import SwiftDiagnostics
import SwiftSyntax
import SwiftSyntaxBuilder
import SwiftSyntaxMacros

private final class JavaScriptConformanceRewriter: SyntaxRewriter {
    override func visit(_ token: TokenSyntax) -> TokenSyntax {
      if case .identifier(let name) = token.tokenKind, name == "JavaScriptEncodable" || name == "JavaScriptDecodable" {
        return token.with(\.tokenKind, .identifier(name == "JavaScriptEncodable" ? "RexcEncodable" : "RexcDecodable"))
      }
      return token
    }
}

func replacingJavaScriptConformances<T: SyntaxProtocol>(in node: T) -> T {
  return JavaScriptConformanceRewriter(viewMode: .sourceAccurate).rewrite(node).cast(T.self)
}

// MARK: - Records

/// `@RexcRecord` in a build with expo-modules-core: Expo's `@Record` expansion, by `RecordMacro`
/// itself, plus the binary encoding that Rust reads and writes.
public struct RexcExpoRecordMacro: MemberMacro, ExtensionMacro {
  public static func expansion(
    of node: AttributeSyntax,
    providingMembersOf declaration: some DeclGroupSyntax,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [DeclSyntax] {
    let rewrite = RexcRewrite.type(declaration, renaming: ["RexcRecord": "Record"])
    let mapped = RexcMappedContext(base: context, rewrites: [rewrite])
    let rewritten = rewrite.rewritten.asProtocol((any DeclGroupSyntax).self)!
    let recordAttribute = attribute(named: "Record", of: rewritten)!
    var members = try RecordMacro.expansion(
      of: recordAttribute,
      providingMembersOf: rewritten,
      conformingTo: protocols,
      in: mapped
    )
    if let structDecl = declaration.as(StructDeclSyntax.self) {
      diagnoseUntypedFields(structDecl, in: context)
      members += rexcRecordMembers(recordModel(structDecl))
    }
    return members
  }

  public static func expansion(
    of node: AttributeSyntax,
    attachedTo declaration: some DeclGroupSyntax,
    providingExtensionsOf type: some TypeSyntaxProtocol,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [ExtensionDeclSyntax] {
    let rewrite = RexcRewrite.type(declaration, renaming: ["RexcRecord": "Record"])
    let mapped = RexcMappedContext(base: context, rewrites: [rewrite])
    let rewritten = rewrite.rewritten.asProtocol((any DeclGroupSyntax).self)!
    let recordAttribute = attribute(named: "Record", of: rewritten)!
    let rexcProtocols: Set<String> = ["RexcEncodable", "RexcDecodable", "Sendable"]
    var extensions = try RecordMacro.expansion(
      of: recordAttribute,
      attachedTo: rewritten,
      providingExtensionsOf: type,
      conformingTo: protocols.filter { !rexcProtocols.contains($0.trimmedDescription) },
      in: mapped
    )
    extensions += rexcRecordExtensions(for: type, declaration: declaration, conformingTo: protocols)
    return extensions
  }
}

/// `@RexcRecord` in a build without expo-modules-core: the initializers that Expo's `@Record` gives a
/// record (computed by `RecordMacro` itself), plus the binary encoding.
public struct RexcRecordMacro: MemberMacro, ExtensionMacro {
  public static func expansion(
    of node: AttributeSyntax,
    providingMembersOf declaration: some DeclGroupSyntax,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [DeclSyntax] {
    let rewrite = RexcRewrite.type(declaration, renaming: ["RexcRecord": "Record"])
    let mapped = RexcMappedContext(base: context, rewrites: [rewrite])
    let rewritten = rewrite.rewritten.asProtocol((any DeclGroupSyntax).self)!
    let recordAttribute = attribute(named: "Record", of: rewritten)!
    // Expo's initializers (`init()` and the memberwise one) don't touch JavaScript; the rest does.
    var members = try RecordMacro.expansion(
      of: recordAttribute,
      providingMembersOf: rewritten,
      conformingTo: [],
      in: mapped
    ).filter { $0.is(InitializerDeclSyntax.self) }
    if let structDecl = declaration.as(StructDeclSyntax.self) {
      diagnoseUntypedFields(structDecl, in: context)
      members += rexcRecordMembers(recordModel(structDecl))
    }
    return members
  }

  public static func expansion(
    of node: AttributeSyntax,
    attachedTo declaration: some DeclGroupSyntax,
    providingExtensionsOf type: some TypeSyntaxProtocol,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [ExtensionDeclSyntax] {
    return rexcRecordExtensions(for: type, declaration: declaration, conformingTo: protocols)
  }
}

private let fixedScalarSizes: [String: Int] = [
  "Bool": 1, "Swift.Bool": 1,
  "Int8": 1, "Swift.Int8": 1, "UInt8": 1, "Swift.UInt8": 1,
  "Int16": 2, "Swift.Int16": 2, "UInt16": 2, "Swift.UInt16": 2,
  "Int32": 4, "Swift.Int32": 4, "UInt32": 4, "Swift.UInt32": 4,
  "Float": 4, "Swift.Float": 4,
  "Int": 8, "Swift.Int": 8, "UInt": 8, "Swift.UInt": 8,
  "Int64": 8, "Swift.Int64": 8, "UInt64": 8, "Swift.UInt64": 8,
  "Double": 8, "Swift.Double": 8, "Date": 8, "Foundation.Date": 8,
]

private func fixedRecordSize(_ record: RexcRecordModel) -> Int? {
  var fixedSum = 0
  for field in record.fields {
    let key = String(field.type.filter { !$0.isWhitespace })
    guard let size = fixedScalarSizes[key] else { return nil }
    fixedSum += size
  }
  return fixedSum
}

func rexcRecordMembers(_ record: RexcRecordModel) -> [DeclSyntax] {
  let encodes = record.fields.map { "self.\($0.name).rexcEncode(into: &writer)" }.joined(separator: "\n")
  let decodes = record.fields.map { "self.\($0.name) = try _rexcDecode(&reader)" }.joined(separator: "\n")
  let fixedSum = fixedRecordSize(record)
  var members: [DeclSyntax] = []
  if let fixedSum {
    members.append(
      """
      nonisolated public static var _rexcFixedSize: Int { \(raw: fixedSum) }
      """
    )
  }
  let reservePrefix = fixedSum.map { "writer.reserve(\($0))\n" } ?? ""
  members.append(
    """
    nonisolated public func rexcEncode(into writer: inout RexcWriter) {
      \(raw: reservePrefix)\(raw: encodes)
    }
    """
  )
  members.append(
    """
    nonisolated public init(rexcFrom reader: inout RexcReader) throws(RexcDecodeError) {
      \(raw: decodes)
    }
    """
  )
  return members
}

func rexcRecordExtensions(for type: some TypeSyntaxProtocol, declaration: (any DeclGroupSyntax)? = nil, conformingTo protocols: [TypeSyntax]) -> [ExtensionDeclSyntax] {
  let names = protocols.map(\.trimmedDescription)
  var conformances: [String] = []
  if names.contains("RexcEncodable") { conformances.append("nonisolated RexcEncodable") }
  if names.contains("RexcDecodable") { conformances.append("nonisolated RexcDecodable") }
  if names.contains("Sendable") { conformances.append("Sendable") }
  if names.contains("_RexcFixedSize"),
     let structDecl = declaration?.as(StructDeclSyntax.self),
     fixedRecordSize(recordModel(structDecl)) != nil {
    conformances.append("nonisolated _RexcFixedSize")
  }
  guard !conformances.isEmpty else {
    return []
  }
  return [
    DeclSyntax("extension \(type.trimmed): \(raw: conformances.joined(separator: ", ")) {}").cast(ExtensionDeclSyntax.self)
  ]
}

/// A field of a `@RexcRecord` without a written type is an error, naming the field (`untypedRecordFields`).
func diagnoseUntypedFields(_ structDecl: StructDeclSyntax, in context: some MacroExpansionContext) {
  for field in untypedRecordFields(structDecl) {
    context.diagnose(
      Diagnostic(
        node: field.binding,
        message: RexcDiagnostic(untypedRecordFieldMessage(field.name, record: structDecl.name.text), id: "rexc-record-untyped-field")
      )
    )
  }
  // A platform object crosses to Rust only by itself (DESIGN.md, "Platform objects").
  for field in recordModel(structDecl).fields {
    guard let node = firstSharedRef(in: TypeSyntax(stringLiteral: field.type)) else { continue }
    context.diagnose(
      Diagnostic(
        node: structDecl.name,
        message: RexcDiagnostic(
          "@RexcRecord '\(structDecl.name.text)': the field '\(field.name)' is a '\(node.trimmedDescription)', which can't cross to Rust inside a record: pass the platform object by itself, as a parameter, result or payload",
          id: "rexc-record-shared-ref"
        )
      )
    )
  }
}
