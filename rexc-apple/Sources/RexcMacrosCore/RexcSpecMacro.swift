import ExpoModulesMacrosCore
import SwiftDiagnostics
import SwiftIfConfig
import SwiftSyntax
import SwiftSyntaxBuilder
import SwiftSyntaxMacros

// `@RexcSpec` binds a Spec: the protocol Rexc generates from a module declared in Rust (REXC.md, Appendix A). A macro sees
// only the declaration it is attached to; attached to the protocol it sees every requirement, and from them it writes
//
// - an extension of the protocol: the module's name and vtable, the emit function of each event, the empty defaults of
//   the `observed` events' hooks, and with Expo the JavaScript half (`_rexcDecorateSpec`, Expo's own expansion of the
//   requirements);
// - a peer enum `_rexcSpec_<Spec>`: the vtable, with one C thunk per member that calls the requirement on the instance of
//   `implementation` (a C thunk can't be generic, so it names the class: REXC.md, Appendix A), through a generic helper
//   per member that the compiler specializes for that class;
// - without Expo, the Node half under `REXC_NODE`: a peer `rexc_node_<Class>_definition`.

/// `@RexcSpec` in a build with expo-modules-core.
public struct RexcExpoSpecMacro {}

/// `@RexcSpec` in a build without expo-modules-core.
public struct RexcSpecMacro {}

/// A Spec as the macro reads it.
struct RexcSpec {
  let declaration: ProtocolDeclSyntax
  let arguments: RexcSpecArguments
  let model: RexcModuleModel

  var namespace: String { "_rexcSpec_" + model.spec }

  /// Reads the protocol and its attribute, reporting what can't be bound. Nil when the attribute can't be read.
  init?(_ node: AttributeSyntax, _ declaration: some SyntaxProtocol, in context: some MacroExpansionContext) {
    guard let protocolDecl = declaration.as(ProtocolDeclSyntax.self) else {
      context.diagnose(Diagnostic(node: node, message: RexcDiagnostic("@RexcSpec is attached to a generated Spec protocol", id: "rexcspec-not-protocol")))
      return nil
    }
    guard let arguments = RexcSpecArguments(node) else {
      context.diagnose(
        Diagnostic(
          node: node,
          message: RexcDiagnostic(
            "@RexcSpec takes name: \"…\", implementation: <Class>.self, fingerprints: [\"member\": \"<16 hex digits>\"], and the lists events, observed, rs and js, each written out as rexc-codegen writes them",
            id: "rexcspec-arguments"
          )
        )
      )
      return nil
    }
    var reader = RexcModelReader()
    self.declaration = protocolDecl
    self.arguments = arguments
    self.model = reader.spec(protocolDecl, arguments: arguments)
    diagnose(reader.issues, in: context)
  }

  /// The members JavaScript sees.
  var javaScriptMembers: [RexcMemberModel] {
    model.rsModule ? [] : model.members.filter { !$0.rs }
  }
}

// MARK: - Extension role

extension RexcSpecMacro: ExtensionMacro {
  public static func expansion(
    of node: AttributeSyntax,
    attachedTo declaration: some DeclGroupSyntax,
    providingExtensionsOf type: some TypeSyntaxProtocol,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [ExtensionDeclSyntax] {
    guard let spec = RexcSpec(node, declaration, in: context) else { return [] }
    return [specExtension(spec, type: type, javaScript: [])]
  }
}

extension RexcExpoSpecMacro: ExtensionMacro {
  public static func expansion(
    of node: AttributeSyntax,
    attachedTo declaration: some DeclGroupSyntax,
    providingExtensionsOf type: some TypeSyntaxProtocol,
    conformingTo protocols: [TypeSyntax],
    in context: some MacroExpansionContext
  ) throws -> [ExtensionDeclSyntax] {
    // Diagnostics come from the peer role, so each is reported once.
    guard let spec = RexcSpec(node, declaration, in: RexcSilentContext(base: context)) else { return [] }
    return [specExtension(spec, type: type, javaScript: try javaScriptHalf(of: spec, in: context))]
  }
}

/// The extension of the Spec: name, vtable, events, and the JavaScript half given.
private func specExtension(_ spec: RexcSpec, type: some TypeSyntaxProtocol, javaScript: [DeclSyntax]) -> ExtensionDeclSyntax {
  let model = spec.model
  var members: [String] = [
    "nonisolated public static var _rexcName: String { \(stringLiteral(model.name)) }",
    "nonisolated public static var _rexcVTable: RexcVTable { \(spec.namespace).vtable }",
  ]
  for item in spec.declaration.memberBlock.members {
    guard let function = item.decl.as(FunctionDeclSyntax.self) else { continue }
    let name = function.name.text
    if let eventIndex = model.events.firstIndex(where: { $0.name == name }) {
      let event = model.events[eventIndex]
      let parameter = function.signature.parameterClause.parameters.first
      let argument = parameter.map { ($0.secondName ?? $0.firstName).text }
      let javaScript = !event.rs && !model.rsModule
      let body = argument.map { "_rexcEvents.\(javaScript ? "_emit" : "_emitToRust")(\(stringLiteral(name)), slot: \(eventIndex), \($0))" }
        ?? "_rexcEvents.\(javaScript ? "_emit" : "_emitToRust")(\(stringLiteral(name)), slot: \(eventIndex))"
      members.append("nonisolated public func \(name)\(function.signature.parameterClause.trimmedDescription) {\n\(body)\n}")
    } else if let entry = model.installed.first(where: { $0.installer == name }) {
      if entry.isSingle {
        // Wrap single closures in a concrete struct so `RexcInstalledClosures`'s generic slot lookup never
        // allocates a Swift function reabstraction thunk per read.
        let slotType = "\(spec.namespace).Slot\(entry.index)"
        members.append(
          """
          nonisolated public var \(entry.name): \(entry.propertyType) {
            get throws {
              try _rexcInstalled.require(\(entry.index), member: \(stringLiteral(entry.name)), as: \(slotType).self).value
            }
          }
          """
        )
        members.append(
          """
          nonisolated public var \(entry.name)OrNull: (\(entry.propertyType))? {
            _rexcInstalled.get(\(entry.index), as: \(slotType).self)?.value
          }
          """
        )
        members.append(
          """
          nonisolated public func \(entry.installer)\(function.signature.parameterClause.trimmedDescription) {
            _rexcInstalled.set(\(entry.index), \(slotType)(value: \(entry.parameters[0].name)))
          }
          """
        )
      } else {
        let fields = entry.parameters.map { "\($0.name): \($0.name)" }.joined(separator: ", ")
        let valueExpr = "\(entry.propertyType)(\(fields))"
        members.append(
          """
          nonisolated public var \(entry.name): \(entry.propertyType) {
            get throws {
              try _rexcInstalled.require(\(entry.index), member: \(stringLiteral(entry.name)), as: (\(entry.propertyType)).self)
            }
          }
          """
        )
        members.append(
          """
          nonisolated public var \(entry.name)OrNull: (\(entry.propertyType))? {
            _rexcInstalled.get(\(entry.index), as: (\(entry.propertyType)).self)
          }
          """
        )
        members.append(
          """
          nonisolated public func \(entry.installer)\(function.signature.parameterClause.trimmedDescription) {
            _rexcInstalled.set(\(entry.index), \(valueExpr))
          }
          """
        )
      }
    }
  }
  let observed = model.events.filter(\.observed)
  for event in observed {
    members.append("nonisolated public func \(event.name)Observed() {}")
    members.append("nonisolated public func \(event.name)Unobserved() {}")
  }
  if !observed.isEmpty {
    let cases = observed.map { event in
      "case \(stringLiteral(event.name)): if isListening { \(event.name)Observed() } else { \(event.name)Unobserved() }"
    }
    members.append(
      """
      nonisolated public func _rexcListening(event: String, _ isListening: Bool) {
        switch event {
        \(cases.joined(separator: "\n"))
        default: break
        }
      }
      """
    )
  }
  let text = (members + javaScript.map(\.description)).joined(separator: "\n\n")
  return DeclSyntax("extension \(type.trimmed) {\n\(raw: text)\n}").cast(ExtensionDeclSyntax.self)
}

// MARK: - Peer role

extension RexcSpecMacro: PeerMacro {
  public static func expansion(
    of node: AttributeSyntax,
    providingPeersOf declaration: some DeclSyntaxProtocol,
    in context: some MacroExpansionContext
  ) throws -> [DeclSyntax] {
    guard let spec = RexcSpec(node, declaration, in: RexcSilentContext(base: context)) else { return [] }
    return [rustHalf(of: spec)] + (spec.model.rsModule ? [] : [rexcNodeDefinition(of: spec)])
  }
}

extension RexcExpoSpecMacro: PeerMacro {
  public static func expansion(
    of node: AttributeSyntax,
    providingPeersOf declaration: some DeclSyntaxProtocol,
    in context: some MacroExpansionContext
  ) throws -> [DeclSyntax] {
    guard let spec = RexcSpec(node, declaration, in: context) else { return [] }
    return [rustHalf(of: spec)]
  }
}

/// The Rust half: the vtable, its thunks, and one generic helper per member that calls the requirement.
func rustHalf(of spec: RexcSpec) -> DeclSyntax {
  let model = spec.model
  let className = model.className
  var entries = model.members.map { member -> String in
    let kind = member.kind == .getter ? "getter" : member.kind == .setter ? "setter" : "function"
    return ".\(kind)(\(stringLiteral(member.name)), \(hex(member.fingerprint)), \(member.abiFlags), \(thunk(for: member, spec: spec)))"
  }
  entries += model.events.map { ".event(\(stringLiteral($0.name)), \(hex($0.fingerprint)))" }
  let entriesList = entries.isEmpty ? "[]" : "[\n\(entries.joined(separator: ",\n"))\n]"
  let slots = model.installed.filter(\.isSingle).map { entry in
    "struct Slot\(entry.index): Sendable {\n  let value: \(entry.propertyType)\n}"
  }
  let helpers = slots + model.members.map { helper(for: $0, spec: spec) }
  return """
    /// The binding of `\(raw: model.spec)` for Rust (REXC.md, Appendix B).
    nonisolated enum \(raw: spec.namespace) {
      static let vtable = RexcVTable(
        instance: { _rexcInstancePointer(\(raw: className).self) },
        members: \(raw: entriesList)
      )

    \(raw: helpers.joined(separator: "\n\n"))
    }
    """
}

private func hex(_ value: UInt64) -> String {
  let digits = String(value, radix: 16)
  return "0x" + String(repeating: "0", count: 16 - digits.count) + digits
}

/// `m<index>`: calls the requirement on any implementation of the Spec. The thunk calls it with the concrete class, so
/// the compiler specializes it into a direct call, and the call resolves to the requirement whatever the
/// implementation's own spelling (a method that doesn't throw, a stored property).
private func helper(for member: RexcMemberModel, spec: RexcSpec) -> String {
  let parameters = member.parameters.enumerated().map { index, parameter in
    "_ a\(index): \(parameter.closure.map { "@escaping " + $0.swiftType } ?? parameter.type)"
  }
  let signature = (["_ m: M"] + parameters).joined(separator: ", ")
  let effects = (member.isAsync ? " async" : "") + " throws"
  let result = member.returnType.map { " -> \($0)" } ?? ""
  let prefix = (member.isThrowing ? "try " : "") + (member.isAsync ? "await " : "")
  let body: String
  switch member.kind {
  case .getter:
    body = "\(prefix)m.\(member.swiftName)"
  case .setter:
    body = "m.\(member.swiftName) = a0"
  case .function:
    let arguments = member.parameters.enumerated().map { index, parameter in
      (parameter.label.map { "\($0): " } ?? "") + "a\(index)"
    }.joined(separator: ", ")
    body = "\(prefix)m.\(member.swiftName)(\(arguments))"
  }
  let isolation = member.isolation.map { "@\($0) " } ?? ""
  return "@inline(__always) \(isolation)static func m\(member.index)<M: \(spec.model.spec)>(\(signature))\(effects)\(result) {\n\(member.kind == .setter || member.returnType == nil ? "" : "return ")\(body)\n}"
}

/// The types a Rust closure takes and returns as one 64-bit slot (`RexcSlot`).
private let slotTypes: Set<String> = ["Bool", "Int32", "Int", "Int64", "Float", "Double", "Swift.Bool", "Swift.Int32",
  "Swift.Int", "Swift.Int64", "Swift.Float", "Swift.Double"]

private func isSlotType(_ type: String) -> Bool {
  slotTypes.contains(String(type.filter { !$0.isWhitespace }))
}

/// The statements that decode argument `index` from `reader` into `a<index>`: the value, or for a closure parameter
/// the Rust closure and the Swift closure that calls it inline on the calling thread.
func decodeStatements(for parameter: RexcParameterModel, index: Int) -> (declaration: String, assignment: String) {
  guard let closure = parameter.closure else {
    return ("let a\(index): \(parameter.type)", "a\(index) = \(decodeExpression(parameter.type))")
  }
  let names = closure.parameters.indices.map { "p\($0)" }
  let header = names.isEmpty ? "{ @Sendable in" : "{ @Sendable \(names.joined(separator: ", ")) in"
  let arguments = names.joined(separator: ", ")
  // A sync closure of primitives only calls Rust with its values in 64-bit slots: nothing encoded or allocated.
  let primitive = !closure.isAsync && closure.parameters.allSatisfy(isSlotType)
    && (closure.returnType.map(isSlotType) ?? true)
  let invoke = closure.isAsync
    ? "await f\(index).callAsync(\(arguments))"
    : "f\(index).\(primitive ? "callSlots" : "call")(\(arguments))"
  let call = "try \(invoke)"
  let body: String
  switch (closure.returnType, closure.isThrowing) {
  // A platform object Rust returns is read through its box (`_RexcRef`), which adopts it and checks its class.
  case (.some(let type), _) where sharedRefType(of: type) != nil:
    let shared = sharedRefType(of: type)!
    body = "return (\(call) as \(shared.optional ? "_RexcOptionalRef" : "_RexcRef")<\(shared.element)>).value"
  case (.some, _): body = "return \(call)"
  case (nil, true): body = "let _: RexcVoid = \(call)"
  // A closure that can't throw ignores a failure of the Rust closure.
  case (nil, false): body = "let _: RexcVoid? = try? \(invoke)"
  }
  return (
    "let a\(index): \(closure.swiftType)",
    "let f\(index) = try RexcRustFunction(rexcFrom: &reader)\na\(index) = \(header)\n\(body)\n}"
  )
}

/// The `@convention(c)` thunk of a member, as a raw pointer for the vtable.
func thunk(for member: RexcMemberModel, spec: RexcSpec) -> String {
  let className = spec.model.className
  func makeCall(on receiver: String) -> String {
    let arguments = ([receiver] + member.parameters.indices.map { "a\($0)" }).joined(separator: ", ")
    return "\(spec.namespace).m\(member.index)(\(arguments))"
  }
  let mainSync = member.isolation == "MainActor" && !member.isAsync
  // A sync `@MainActor` member runs in place on the main thread and fails elsewhere (`_rexcOnMain`). Its captures
  // cross into the main-actor closure in a `_RexcUnchecked` box: `_rexcOnMain` runs the closure at once, on this thread.
  let captured = (["module"] + member.parameters.indices.map { "a\($0)" }).joined(separator: ", ")

  switch member.abi {
  case .direct:
    func directCType(_ type: String) -> String {
      if directScalarTypes.contains(type) { return type }
      if type == "Date" || type == "Foundation.Date" { return "Double" }
      if type == "RexcBuffer" || type == "RexcCore.RexcBuffer" { return "UInt64" }
      if sharedRefType(of: type) != nil { return "UnsafeMutableRawPointer?" }
      return type
    }
    var cParamTypes: [String] = ["UnsafeRawPointer"]
    var closureParams: [String] = ["s"]
    var conversions: [String] = []
    for (index, parameter) in member.parameters.enumerated() {
      let t = parameter.type
      cParamTypes.append(directCType(t))
      if directScalarTypes.contains(t) {
        closureParams.append("a\(index)")
      } else if t == "Date" || t == "Foundation.Date" {
        closureParams.append("r\(index)")
        conversions.append("let a\(index) = Date(timeIntervalSince1970: r\(index))")
      } else if t == "RexcBuffer" || t == "RexcCore.RexcBuffer" {
        closureParams.append("r\(index)")
        conversions.append("let a\(index) = try _rexcDirectBufferFromRaw(r\(index))")
      } else if let shared = sharedRefType(of: t) {
        closureParams.append("r\(index)")
        let fn = shared.optional ? "_rexcDirectOptSharedRef" : "_rexcDirectSharedRef"
        conversions.append("let a\(index) = try \(fn)(r\(index), as: \(shared.element).self)")
      } else {
        closureParams.append("a\(index)")
      }
    }
    cParamTypes.append("UnsafeMutablePointer<rexc_buf>")
    closureParams.append("e")
    let cParameters = cParamTypes.joined(separator: ", ")
    let closureParameters = closureParams.joined(separator: ", ")
    let cReturnType = member.returnType.map(directCType) ?? "Void"
    func wrapReturn(_ call: String) -> String {
      guard let ret = member.returnType else { return "try \(call)" }
      if directScalarTypes.contains(ret) { return "return try \(call)" }
      if ret == "Date" || ret == "Foundation.Date" { return "return (try \(call)).timeIntervalSince1970" }
      if ret == "RexcBuffer" || ret == "RexcCore.RexcBuffer" { return "return _rexcDirectBufferToRaw(try \(call))" }
      if let shared = sharedRefType(of: ret) {
        let fn = shared.optional ? "_rexcDirectOptSharedRefToRaw" : "_rexcDirectSharedRefToRaw"
        return "return \(fn)(try \(call))"
      }
      return "return try \(call)"
    }
    let callStmt = wrapReturn(makeCall(on: "module"))
    let bodyCall = mainSync
      ? "let _rexcCaptured = _RexcUnchecked((\(captured)))\nreturn try _rexcOnMain(\(stringLiteral(className + "." + member.name))) { let (\(captured)) = _rexcCaptured.value; \(callStmt) }"
      : callStmt
    let conversionBlock = conversions.isEmpty ? "" : conversions.joined(separator: "\n") + "\n"
    let returnPrefix = member.returnType == nil ? "" : "return "
    return """
      unsafeBitCast(
        { (\(closureParameters)) in
          _rexcDirect(e) {
            \(conversionBlock)\(returnPrefix)try _rexcWithSelf(s, as: \(className).self) { module in
              \(bodyCall)
            }
          }
        } as @convention(c) (\(cParameters)) -> \(cReturnType),
        to: UnsafeRawPointer.self
      )
      """
  case .buffer:
    let decodes = member.parameters.enumerated().map { index, parameter in
      guard parameter.closure != nil else { return "let a\(index): \(parameter.type) = \(decodeExpression(parameter.type))" }
      let statements = decodeStatements(for: parameter, index: index)
      return "\(statements.declaration)\n\(statements.assignment)"
    }
    let innerCall: String
    if mainSync {
      let callExpr = member.returnType == nil
        ? "try \(makeCall(on: "module"))\nreturn RexcVoid()"
        : "return try \(makeCall(on: "module"))"
      innerCall = """
        return try _rexcWithSelf(s, as: \(className).self) { module in
          let _rexcCaptured = _RexcUnchecked((\(captured)))
          return try _rexcOnMain(\(stringLiteral(className + "." + member.name))) {
            let (\(captured)) = _rexcCaptured.value
            \(callExpr)
          }
        }
        """
    } else {
      let callExpr = member.returnType == nil
        ? "try \(makeCall(on: "module"))\nreturn RexcVoid()"
        : "return try \(makeCall(on: "module"))"
      innerCall = """
        return try _rexcWithSelf(s, as: \(className).self) { module in
          \(callExpr)
        }
        """
    }
    let body = (decodes + [innerCall]).joined(separator: "\n")
    return """
      unsafeBitCast(
        { (s, args, count, out) in
          _rexcCall(out) {
            var reader = RexcReader(args, count)
            \(body)
          }
        } as @convention(c) (UnsafeRawPointer, UnsafeRawPointer?, Int, UnsafeMutablePointer<rexc_buf>) -> Int32,
        to: UnsafeRawPointer.self
      )
      """
  case .async:
    let moduleCall = makeCall(on: "module")
    // A member isolated to a global actor (`@MainActor`) is awaited from the task, which hops to the actor.
    // A platform object leaves the task in a `_RexcUnchecked` box too; Rust adopts the retain it gives on completion.
    let boxesResult = member.returnType.map { sharedRefType(of: $0) != nil } ?? false
    let result = member.returnType == nil
      ? "try await \(moduleCall)\nreturn RexcVoid()"
      : boxesResult
        ? "return _RexcUnchecked(try await \(moduleCall))"
        : "return try await \(moduleCall)"
    let declarations = member.parameters.enumerated().map { index, parameter in decodeStatements(for: parameter, index: index).declaration }
    let assignments = member.parameters.enumerated().map { index, parameter in decodeStatements(for: parameter, index: index).assignment }
    // A platform object crosses into the task in a `_RexcUnchecked` box: Expo's `SharedRef` isn't `Sendable`, and the
    // task is the only holder of this reference.
    let boxed = member.parameters.indices.filter { sharedRefType(of: member.parameters[$0].type) != nil }
    let boxes = boxed.map { "let a\($0)Box = _RexcUnchecked(a\($0))" }
    let unboxes = boxed.map { "let a\($0) = a\($0)Box.value" }
    let decodeBlock = declarations.isEmpty
      ? ""
      : """
        \(declarations.joined(separator: "\n"))
        do {
          var reader = RexcReader(args, count)
          \(assignments.joined(separator: "\n"))
        } catch {
          return _rexcFailDecoding(error, context: context, complete: complete)
        }\(boxes.map { "\n\($0)" }.joined())
        """
    let onMain = member.isolation == "MainActor"
    let borrowModule = "let module = Unmanaged<\(className)>.fromOpaque(UnsafeRawPointer(bitPattern: rawSelf)!).takeUnretainedValue()"
    return """
      unsafeBitCast(
        { (s, args, count, context, complete) in
          let rawSelf = Int(bitPattern: s)
          \(decodeBlock)
          return \(onMain ? "_rexcStartAsyncOnMain" : "_rexcStartAsync")(context: context, complete: complete) {\(onMain ? " @MainActor in" : "")
            \(([borrowModule] + unboxes + [result]).joined(separator: "\n"))
          }
        } as @convention(c) (UnsafeRawPointer, UnsafeRawPointer?, Int, UnsafeMutableRawPointer?, rexc_complete_fn) -> UnsafeMutableRawPointer?,
        to: UnsafeRawPointer.self
      )
      """
  }
}

// MARK: - Expo's JavaScript half

/// `_rexcDecorateSpec`: Expo's `_decorateModule`, computed by `ExpoModuleMacro` itself over the requirements rewritten
/// as the `@JS` members of an `@ExpoModule` class (`RexcRewrite.spec`), so the binding is Expo's code.
func javaScriptHalf(of spec: RexcSpec, in context: some MacroExpansionContext) throws -> [DeclSyntax] {
  guard !spec.model.rsModule, !spec.javaScriptMembers.isEmpty else { return [] }
  let rewrite = RexcRewrite.spec(spec.declaration, model: spec.model)
  let mapped = RexcMappedContext(base: context, rewrites: [rewrite])
  let rewrittenClass = rewrite.rewritten.as(ClassDeclSyntax.self)!
  let expoAttribute = attribute(named: "ExpoModule", of: rewrittenClass)!
  let expo = try ExpoModuleMacro.expansion(of: expoAttribute, providingMembersOf: rewrittenClass, conformingTo: [], in: mapped)
  var result: [DeclSyntax] = []
  for decl in expo {
    if let function = decl.as(FunctionDeclSyntax.self), function.name.text == "_decorateModule" {
      result.append(DeclSyntax(function.with(\.name, .identifier("_rexcDecorateSpec"))))
    } else if let function = decl.as(FunctionDeclSyntax.self), function.name.text == "_assertTypesConformance" {
      result.append(DeclSyntax(function.with(\.name, .identifier("_rexcAssertSpecTypes"))))
    }
  }
  return result
}

// MARK: - Support

func stringLiteral(_ text: String) -> String {
  StringLiteralExprSyntax(content: text).description
}

/// A context that drops diagnostics, for the role that reads a Spec a second time.
final class RexcSilentContext<Base: MacroExpansionContext>: MacroExpansionContext {
  let base: Base
  init(base: Base) { self.base = base }
  func makeUniqueName(_ name: String) -> TokenSyntax { base.makeUniqueName(name) }
  func diagnose(_ diagnostic: Diagnostic) {}
  func location(of node: some SyntaxProtocol, at position: PositionInSyntaxNode, filePathMode: SourceLocationFilePathMode) -> AbstractSourceLocation? {
    base.location(of: node, at: position, filePathMode: filePathMode)
  }
  var lexicalContext: [Syntax] { base.lexicalContext }
  var buildConfiguration: (any BuildConfiguration)? { base.buildConfiguration }
}
