import SwiftDiagnostics
import SwiftSyntax
import SwiftSyntaxBuilder

// Reads the Swift Spec requirements and codec declarations for the binding macros.

public struct RexcModuleModel: Sendable {
  /// The Swift class name, which names the vtable symbol: `rexc_apple_<className>_vtable`.
  public var className: String
  /// The module name (`@RexcModule("Name")`, else the class name), as in JavaScript.
  public var name: String
  public var members: [RexcMemberModel]
  public var events: [RexcEventModel]
  public var installed: [RexcInstalledModel] = []
  /// The Spec protocol (`<Module>Spec`).
  public var spec: String
  /// `rsModule: true`: JavaScript never sees the module.
  public var rsModule: Bool
  /// `jsModule: true`: Rust binds nothing; JavaScript sees every member.
  public var jsModule: Bool
}

public enum RexcABI: String, Sendable {
  /// Scalars in and out as C values; synchronous, doesn't throw.
  case direct
  /// Arguments and result in encoded buffers; synchronous; may throw.
  case buffer
  /// Like `buffer`, but runs in a task and completes through a callback.
  case async
}

public struct RexcParameterModel: Sendable {
  public var label: String?
  public var name: String
  /// The type as written, with the closure spelling normalized separately.
  public var type: String
  /// A closure parameter: Rust passes a closure that Swift calls (`Callback` or `AsyncCallback` in Rust).
  public var closure: RexcClosureModel? = nil
}

/// The type of a closure parameter of a `@Rexc` member.
public struct RexcClosureModel: Sendable {
  public var parameters: [String]
  /// `nil` for a closure that returns nothing.
  public var returnType: String?
  public var isAsync: Bool
  public var isThrowing: Bool

  /// The normalized closure spelling: `(A,B) async throws->R`.
  public var normalized: String {
    "(" + parameters.joined(separator: ",") + ")" + (isAsync ? " async" : "") + (isThrowing ? " throws" : "") + "->"
      + (returnType ?? "()")
  }

  /// The Swift type of the wrapper that the thunk passes for it.
  public var swiftType: String {
    "@Sendable (" + parameters.joined(separator: ", ") + ")" + (isAsync ? " async" : "") + (isThrowing ? " throws" : "")
      + " -> " + (returnType ?? "Void")
  }
}

public struct RexcMemberModel: Sendable {
  public enum Kind: String, Sendable {
    case function
    case getter
    /// A settable property's setter: one parameter, the new value. Its vtable name is `set:<name>`.
    case setter
  }

  public var kind: Kind
  public var swiftName: String
  public var name: String
  public var parameters: [RexcParameterModel]
  /// `nil` for a function that returns nothing.
  public var returnType: String?
  public var isAsync: Bool
  public var isThrowing: Bool
  public var abi: RexcABI
  public var index: Int
  /// The global actor the member is isolated to (`MainActor`), if any. An async one starts on the actor; a sync one
  /// must be `@MainActor`, and runs in place on the main thread or fails (DESIGN.md, "Apple: main-actor members").
  public var isolation: String? = nil
  /// The fingerprint the Spec pins (REXC.md, section 10.3).
  public var fingerprint: UInt64 = 0
  /// Named in `rs`: JavaScript's bindings leave it out.
  public var rs: Bool = false
  /// Named in `js`: Rust's bindings leave it out.
  public var js: Bool = false

  /// The name in the vtable: the requirement's, or `set:<name>` for a setter.
  public var vtableName: String { kind == .setter ? "set:" + name : name }

  /// `rexc_member.abi`: the convention, with 0x100 for a member isolated to the main actor.
  public var abiFlags: Int {
    let base: Int
    switch abi {
    case .direct: base = 0
    case .buffer: base = 1
    case .async: base = 2
    }
    return base | (isolation == "MainActor" ? 0x100 : 0)
  }
}

public struct RexcEventModel: Sendable {
  public var name: String
  /// `nil` for an event without a payload.
  public var payloadType: String?
  public var fingerprint: UInt64 = 0
  /// Named in `observed`: the Spec has `<name>Observed()` and `<name>Unobserved()`.
  public var observed: Bool = false
  /// Named in `rs`: JavaScript doesn't hear it.
  public var rs: Bool = false
  /// Named in `js`: Rust doesn't hear it.
  public var js: Bool = false
}

public struct RexcInstalledModel: Sendable {
  public var name: String
  public var installer: String
  public var propertyType: String
  public var isSingle: Bool
  public var index: Int
  public var parameters: [RexcParameterModel]
}

public struct RexcRecordModel: Sendable {
  public struct Field: Sendable {
    public var name: String
    public var type: String
    public var hasDefault: Bool

    public init(name: String, type: String, hasDefault: Bool) {
      self.name = name
      self.type = type
      self.hasDefault = hasDefault
    }
  }

  public var name: String
  public var fields: [Field]

  public init(name: String, fields: [Field]) {
    self.name = name
    self.fields = fields
  }
}

/// A `@RexcUnion` enum: a Swift enum whose cases may carry values, crossing as Android's `@Union` does (an Int32 case
/// index, then the case's values).
public struct RexcUnionModel: Sendable {
  public struct Value: Sendable {
    public var label: String?
    public var type: String

    public init(label: String?, type: String) {
      self.label = label
      self.type = type
    }
  }

  public struct Case: Sendable {
    public var name: String
    /// None for a tag, one for a case that carries a value, two or more (all labeled) for a case that carries a
    /// record's worth of fields.
    public var values: [Value]

    public init(name: String, values: [Value]) {
      self.name = name
      self.values = values
    }
  }

  public var name: String
  public var cases: [Case]

  public init(name: String, cases: [Case]) {
    self.name = name
    self.cases = cases
  }
}

// MARK: - Reading the model

/// The scalar types that the direct ABI passes as C values.
let directScalarTypes: Set<String> = [
  "Bool", "Int", "Int8", "Int16", "Int32", "Int64", "UInt", "UInt8", "UInt16", "UInt32", "UInt64", "Double", "Float",
]

/// Types that have no meaning outside JavaScript: a `@Rexc` member that names one is an error, with a
/// Fix-It to `@JS`.
public let javaScriptOnlyTypeNames: Set<String> = [
  "JavaScriptValue", "JavaScriptObject", "JavaScriptFunction", "JavaScriptArray", "JavaScriptRuntime",
  "JavaScriptTypedArray", "JavaScriptArrayBuffer", "JavaScriptBigInt", "JavaScriptSymbol", "JavaScriptWeakObject",
  "JavaScriptBorrowedValue", "JavaScriptValuesBuffer", "JavaScriptCallback", "JavaScriptPromise", "JSValue",
  "AppContext", "Promise", "Either", "TypedArray", "ArrayBuffer", "NativeArrayBuffer", "JavaScriptRef",
  "UIView", "View", "AnyNativeView",
]

/// The most arguments a closure parameter of a `@Rexc` member takes: what a Rust closure takes (`rexc::MAX_CLOSURE_ARGUMENTS`),
/// as many as a Kotlin lambda parameter may declare.
public let rexcMaxClosureArguments = 8

public enum RexcMemberIssue {
  case javaScriptOnlyType(TypeSyntax, String)
  case closureType(TypeSyntax)
  case closureMustThrow(TypeSyntax)
  case closureTooWide(TypeSyntax, Int)
  case isolatedProperty(AttributeSyntax)
  case isolatedSync(AttributeSyntax)
  case generic(Syntax)
  case staticMember(Syntax)
  case isolatedToActor(AttributeSyntax)
  /// An event requirement with more than one parameter.
  case eventShape(Syntax, String)
  /// A member or event the attribute pins no fingerprint for.
  case fingerprint(Syntax, String)
  /// A `SharedRef` where it can't cross: anywhere but at the top of a parameter, a synchronous result or property, a
  /// synchronous closure's parameter or result, or an event's payload.
  case sharedRefPosition(TypeSyntax)
}

public struct RexcModelReader {
  public var issues: [RexcMemberIssue] = []

  public init() {}

  /// Reads a Spec: the requirements of a protocol attached to `@RexcSpec` (REXC.md, Appendix A). Members are in
  /// requirement order; the requirements named in `events`, and the listener hooks of the `observed` ones, are events.
  public mutating func spec(_ protocolDecl: ProtocolDeclSyntax, arguments: RexcSpecArguments) -> RexcModuleModel {
    var members: [RexcMemberModel] = []
    var events: [RexcEventModel] = []
    let hooks = Set(arguments.observed.flatMap { [$0 + "Observed", $0 + "Unobserved"] })
    let installedNames = Set(arguments.installed)
    let installedOrNull = Set(arguments.installed.map { $0 + "OrNull" })
    var installedTypes: [String: String] = [:]
    var installersByName: [String: [RexcParameterModel]] = [:]
    let installerToName = Dictionary(uniqueKeysWithValues: arguments.installed.map { ("install" + upperFirst($0), $0) })
    for item in protocolDecl.memberBlock.members {
      let decl = item.decl
      if let varDecl = decl.as(VariableDeclSyntax.self),
        let binding = varDecl.bindings.first,
        let identifier = binding.pattern.as(IdentifierPatternSyntax.self)
      {
        let propName = identifier.identifier.text
        if installedNames.contains(propName) {
          if let type = binding.typeAnnotation?.type {
            installedTypes[propName] = type.trimmedDescription
          }
          continue
        }
        if installedOrNull.contains(propName) {
          continue
        }
      }
      if let funcDecl = decl.as(FunctionDeclSyntax.self), arguments.events.contains(funcDecl.name.text) {
        let name = funcDecl.name.text
        let parameters = funcDecl.signature.parameterClause.parameters
        if parameters.count > 1 {
          issues.append(.eventShape(Syntax(funcDecl), name))
          continue
        }
        let payload = parameters.first?.type
        if let payload, !checkSharedRefs(payload, allowed: true) || !checkTypes([payload]) {
          continue
        }
        events.append(
          RexcEventModel(
            name: name,
            payloadType: payload?.trimmedDescription,
            fingerprint: fingerprint(arguments, name, at: funcDecl.name),
            observed: arguments.observed.contains(name),
            rs: arguments.rs.contains(name),
            js: arguments.js.contains(name)
          )
        )
        continue
      }
      if let funcDecl = decl.as(FunctionDeclSyntax.self), hooks.contains(funcDecl.name.text) {
        continue
      }
      for var member in readMember(decl) {
        member.index = members.count
        member.fingerprint = fingerprint(arguments, member.vtableName, at: memberNameToken(decl) ?? TokenSyntax.identifier(member.name))
        member.rs = arguments.rs.contains(member.name) || installerToName[member.name] != nil
        member.js = arguments.js.contains(member.name)
        if let installedName = installerToName[member.name] {
          installersByName[installedName] = member.parameters
        }
        members.append(member)
      }
    }
    let installed: [RexcInstalledModel] = arguments.installed.enumerated().compactMap { index, name in
      guard let propertyType = installedTypes[name], let parameters = installersByName[name] else { return nil }
      return RexcInstalledModel(
        name: name,
        installer: "install" + upperFirst(name),
        propertyType: propertyType,
        isSingle: parameters.count == 1,
        index: index,
        parameters: parameters
      )
    }
    return RexcModuleModel(
      className: arguments.implementation,
      name: arguments.name,
      members: members,
      events: events,
      installed: installed,
      spec: protocolDecl.name.text,
      rsModule: arguments.rsModule,
      jsModule: arguments.jsModule
    )
  }

  private mutating func fingerprint(_ arguments: RexcSpecArguments, _ key: String, at node: TokenSyntax) -> UInt64 {
    guard let text = arguments.fingerprints[key], text.count == 16, let value = UInt64(text, radix: 16) else {
      issues.append(.fingerprint(Syntax(node), key))
      return 0
    }
    return value
  }

  /// The members of one requirement: a function, or a property's getter (and setter when it has one).
  mutating func readMember(_ decl: DeclSyntax) -> [RexcMemberModel] {
    if let modifiers = decl.asProtocol(WithModifiersSyntax.self)?.modifiers,
      modifiers.contains(where: { $0.name.tokenKind == .keyword(.static) || $0.name.tokenKind == .keyword(.class) })
    {
      issues.append(.staticMember(Syntax(decl)))
      return []
    }
    var isolation: String?
    if let actor = globalActorAttribute(of: decl) {
      // A global actor other than the JavaScript thread's: Rust awaits the member, which hops to the actor.
      let name = actor.attributeName.trimmedDescription
      if name.hasSuffix("JavaScriptActor") {
        issues.append(.isolatedToActor(actor))
        return []
      }
      isolation = name
    }
    if let funcDecl = decl.as(FunctionDeclSyntax.self) {
      if funcDecl.genericParameterClause != nil || funcDecl.genericWhereClause != nil {
        issues.append(.generic(Syntax(funcDecl)))
        return []
      }
      var parameters: [RexcParameterModel] = []
      var types: [TypeSyntax] = []
      for parameter in funcDecl.signature.parameterClause.parameters {
        var model = RexcParameterModel(
          label: parameter.firstName.tokenKind == .wildcard ? nil : parameter.firstName.text,
          name: (parameter.secondName ?? parameter.firstName).text,
          type: parameter.type.trimmedDescription
        )
        if let closure = closureParameterType(parameter.type) {
          // A closure parameter: Rust passes a closure. Its own parameters and result cross like any value.
          // Rust's closures take at most `rexcMaxClosureArguments` (its `Args` tuples, as a Kotlin lambda).
          if closure.parameters.count > rexcMaxClosureArguments {
            issues.append(.closureTooWide(parameter.type, closure.parameters.count))
            return []
          }
          var closureTypes = closure.parameters.map(\.type)
          closureTypes.append(closure.returnClause.type)
          // A platform object crosses a sync closure only: an async one could leave a written reference unread.
          let closureIsAsync = closure.effectSpecifiers?.asyncSpecifier != nil
          guard checkTypes(closureTypes), closureTypes.allSatisfy({ checkSharedRefs($0, allowed: !closureIsAsync) }) else {
            return []
          }
          let returnName = closure.returnClause.type.trimmedDescription
          let closureModel = RexcClosureModel(
            parameters: closure.parameters.map { $0.type.trimmedDescription },
            returnType: returnName == "Void" || returnName == "()" ? nil : returnName,
            isAsync: closureIsAsync,
            isThrowing: closure.effectSpecifiers?.throwsClause != nil
          )
          if closureModel.returnType != nil && !closureModel.isThrowing {
            issues.append(.closureMustThrow(parameter.type))
            return []
          }
          model.type = closureModel.normalized
          model.closure = closureModel
        } else {
          types.append(parameter.type)
        }
        parameters.append(model)
      }
      guard types.allSatisfy({ checkSharedRefs($0, allowed: true) }) else { return [] }
      let returnType = funcDecl.signature.returnClause.map(\.type)
      if let returnType { types.append(returnType) }
      guard checkTypes(types) else { return [] }
      let effects = funcDecl.signature.effectSpecifiers
      let isAsync = effects?.asyncSpecifier != nil
      // A platform object may be any member's result, async ones included: Rust adopts the retain Swift gives when the
      // call completes, whether or not anybody awaits it.
      if let returnType, !checkSharedRefs(returnType, allowed: true) { return [] }
      // A sync member of another global actor would need a blocking hop. A sync `@MainActor` one runs in place
      // when its caller is on the main thread (Bun and Node, or Rust there), and fails naming itself otherwise;
      // Rust's generated API offers its async form first (DESIGN.md, "Main actor").
      if let isolation, isolation != "MainActor", !isAsync, let actor = globalActorAttribute(of: decl) {
        issues.append(.isolatedSync(actor))
        return []
      }
      let returnName = returnType.map { $0.trimmedDescription }.flatMap { $0 == "Void" || $0 == "()" ? nil : $0 }
      return [
        RexcMemberModel(
          kind: .function,
          swiftName: funcDecl.name.text,
          name: funcDecl.name.text,
          parameters: parameters,
          returnType: returnName,
          isAsync: isAsync,
          isThrowing: effects?.throwsClause != nil,
          abi: abi(parameters: parameters.map(\.type), returnType: returnName, isAsync: isAsync, isolation: isolation),
          index: 0,
          isolation: isolation
        )
      ]
    }
    guard let varDecl = decl.as(VariableDeclSyntax.self) else { return [] }
    // Expo binds a module property synchronously on the JavaScript thread, so an isolated property can't be bound.
    if isolation != nil, let actor = globalActorAttribute(of: decl) {
      issues.append(.isolatedProperty(actor))
      return []
    }
    var members: [RexcMemberModel] = []
    for binding in varDecl.bindings {
      guard let identifier = binding.pattern.as(IdentifierPatternSyntax.self), let type = binding.typeAnnotation?.type else {
        continue
      }
      guard checkTypes([type]), checkSharedRefs(type, allowed: true) else { continue }
      let effects = getterEffects(binding)
      let name = identifier.identifier.text
      let typeName = type.trimmedDescription
      members.append(
        RexcMemberModel(
          kind: .getter,
          swiftName: name,
          name: name,
          parameters: [],
          returnType: typeName,
          isAsync: effects.isAsync,
          isThrowing: effects.isThrowing,
          abi: abi(parameters: [], returnType: typeName, isAsync: effects.isAsync, isolation: nil),
          index: 0
        )
      )
      if hasSetter(binding) {
        members.append(
          RexcMemberModel(
            kind: .setter,
            swiftName: name,
            name: name,
            parameters: [RexcParameterModel(label: nil, name: "newValue", type: typeName)],
            returnType: nil,
            isAsync: false,
            isThrowing: false,
            abi: abi(parameters: [typeName], returnType: nil, isAsync: false, isolation: nil),
            index: 0
          )
        )
      }
    }
    return members
  }

  mutating func checkTypes(_ types: [TypeSyntax]) -> Bool {
    for type in types {
      if let (node, name) = firstJavaScriptOnlyType(in: type) {
        issues.append(.javaScriptOnlyType(node, name))
        return false
      }
      if containsClosure(type) {
        issues.append(.closureType(type))
        return false
      }
    }
    return true
  }

  /// Whether the `SharedRef`s in `type` may cross: only one at its top (`SharedRef<T>` or `SharedRef<T>?`), and only
  /// where `allowed`. Reports the first that may not.
  mutating func checkSharedRefs(_ type: TypeSyntax, allowed: Bool) -> Bool {
    guard let found = firstSharedRef(in: type) else { return true }
    if allowed, let top = sharedRefType(type), firstSharedRef(in: top.element) == nil {
      return true
    }
    issues.append(.sharedRefPosition(found))
    return false
  }
}

// MARK: - Platform objects

/// The class of a `SharedRef<T>` or `SharedRef<T>?` (also `Optional<SharedRef<T>>`, a module-qualified `SharedRef`),
/// and whether it is optional; `nil` for any other type.
public func sharedRefType(_ type: TypeSyntax) -> (element: TypeSyntax, optional: Bool)? {
  var type = type
  var optional = false
  if let wrapped = type.as(OptionalTypeSyntax.self) {
    type = wrapped.wrappedType
    optional = true
  } else if let wrapped = type.as(ImplicitlyUnwrappedOptionalTypeSyntax.self) {
    type = wrapped.wrappedType
    optional = true
  } else if let identifier = type.as(IdentifierTypeSyntax.self), identifier.name.text == "Optional",
    let argument = identifier.genericArgumentClause?.arguments.first, identifier.genericArgumentClause?.arguments.count == 1,
    case .type(let wrapped) = argument.argument
  {
    type = wrapped
    optional = true
  }
  let arguments: GenericArgumentClauseSyntax?
  if let identifier = type.as(IdentifierTypeSyntax.self), identifier.name.text == "SharedRef" {
    arguments = identifier.genericArgumentClause
  } else if let member = type.as(MemberTypeSyntax.self), member.name.text == "SharedRef" {
    arguments = member.genericArgumentClause
  } else {
    return nil
  }
  guard let arguments, arguments.arguments.count == 1, case .type(let element) = arguments.arguments.first!.argument else {
    return nil
  }
  return (element, optional)
}

/// `sharedRefType` of a type as written: the class's spelling, and whether it is optional.
public func sharedRefType(of text: String) -> (element: String, optional: Bool)? {
  sharedRefType(TypeSyntax(stringLiteral: text)).map { ($0.element.trimmedDescription, $0.optional) }
}

func firstSharedRef(in type: TypeSyntax) -> TypeSyntax? {
  final class Finder: SyntaxVisitor {
    var found: TypeSyntax?
    override func visit(_ node: IdentifierTypeSyntax) -> SyntaxVisitorContinueKind {
      if found == nil, node.name.text == "SharedRef" { found = TypeSyntax(node) }
      return .visitChildren
    }
    override func visit(_ node: MemberTypeSyntax) -> SyntaxVisitorContinueKind {
      if found == nil, node.name.text == "SharedRef" { found = TypeSyntax(node) }
      return .visitChildren
    }
  }
  let finder = Finder(viewMode: .sourceAccurate)
  finder.walk(type)
  return finder.found
}

/// The expression that decodes a value of `type` (as written) from `reader`: `_rexcDecode`, or for a platform object
/// the box that reads one (`_RexcRef`, `_RexcOptionalRef`).
func decodeExpression(_ type: String) -> String {
  guard let shared = sharedRefType(of: type) else { return "try _rexcDecode(&reader)" }
  return "(try _rexcDecode(&reader) as \(shared.optional ? "_RexcOptionalRef" : "_RexcRef")<\(shared.element)>).value"
}

/// Whether a Swift type crosses as a single C register in `REXC_ABI_DIRECT`: scalars, `Date` (`Double`),
/// `RexcBuffer` (`UInt64`), and `SharedRef<T>` / `SharedRef<T>?` (`UnsafeMutableRawPointer?`).
func isDirectType(_ type: String) -> Bool {
  directScalarTypes.contains(type)
    || type == "Date" || type == "Foundation.Date"
    || type == "RexcBuffer" || type == "RexcCore.RexcBuffer"
    || sharedRefType(of: type) != nil
}

/// The calling convention of a member (REXC.md, section 10.2, and Appendix B): `async` for an async member, `direct` when
/// every parameter and the result are direct-eligible (including sync `@MainActor`), else `buffer`.
func abi(parameters: [String], returnType: String?, isAsync: Bool, isolation: String?) -> RexcABI {
  if isAsync {
    return .async
  }
  if (isolation == nil || isolation == "MainActor")
    && parameters.allSatisfy(isDirectType)
    && (returnType == nil || isDirectType(returnType!))
  {
    return .direct
  }
  return .buffer
}

func attribute(named name: String, of decl: some SyntaxProtocol) -> AttributeSyntax? {
  guard let attributes = Syntax(decl).asProtocol(WithAttributesSyntax.self)?.attributes else {
    return nil
  }
  for element in attributes {
    if let attribute = element.as(AttributeSyntax.self), attribute.attributeName.trimmedDescription == name {
      return attribute
    }
  }
  return nil
}

func memberName(_ decl: DeclSyntax) -> String? {
  if let funcDecl = decl.as(FunctionDeclSyntax.self) {
    return funcDecl.name.text
  }
  if let varDecl = decl.as(VariableDeclSyntax.self) {
    return varDecl.bindings.first?.pattern.as(IdentifierPatternSyntax.self)?.identifier.text
  }
  if decl.is(InitializerDeclSyntax.self) {
    return "init"
  }
  return nil
}

func globalActorAttribute(of decl: DeclSyntax) -> AttributeSyntax? {
  guard let attributes = decl.asProtocol(WithAttributesSyntax.self)?.attributes else { return nil }
  for element in attributes {
    guard let attribute = element.as(AttributeSyntax.self) else { continue }
    let name = attribute.attributeName.trimmedDescription
    if name == "MainActor" || name.hasSuffix("JavaScriptActor") || name.hasSuffix("Actor") && name != "Rexc" {
      return attribute
    }
  }
  return nil
}

func getterEffects(_ binding: PatternBindingSyntax) -> (isAsync: Bool, isThrowing: Bool) {
  guard let accessors = binding.accessorBlock?.accessors, case .accessors(let list) = accessors else {
    return (false, false)
  }
  for accessor in list where accessor.accessorSpecifier.tokenKind == .keyword(.get) {
    return (accessor.effectSpecifiers?.asyncSpecifier != nil, accessor.effectSpecifiers?.throwsClause != nil)
  }
  return (false, false)
}

func firstJavaScriptOnlyType(in type: TypeSyntax) -> (TypeSyntax, String)? {
  final class Finder: SyntaxVisitor {
    var found: (TypeSyntax, String)?
    override func visit(_ node: IdentifierTypeSyntax) -> SyntaxVisitorContinueKind {
      if found == nil, javaScriptOnlyTypeNames.contains(node.name.text) {
        found = (TypeSyntax(node), node.name.text)
      }
      return .visitChildren
    }
    override func visit(_ node: MemberTypeSyntax) -> SyntaxVisitorContinueKind {
      if found == nil, javaScriptOnlyTypeNames.contains(node.name.text) {
        found = (TypeSyntax(node), node.name.text)
      }
      return .visitChildren
    }
  }
  let finder = Finder(viewMode: .sourceAccurate)
  finder.walk(type)
  return finder.found
}

/// The function type of a closure parameter, under `@escaping`, `@Sendable` and parentheses. An optional closure, or a
/// closure nested in another type, is not one (`containsClosure` reports it).
func closureParameterType(_ type: TypeSyntax) -> FunctionTypeSyntax? {
  var type = type
  while true {
    if let attributed = type.as(AttributedTypeSyntax.self) {
      type = attributed.baseType
    } else if let tuple = type.as(TupleTypeSyntax.self), tuple.elements.count == 1, let only = tuple.elements.first,
      only.firstName == nil
    {
      type = only.type
    } else {
      break
    }
  }
  guard let function = type.as(FunctionTypeSyntax.self) else { return nil }
  // A closure that takes or returns a closure has no Rust form.
  if function.parameters.contains(where: { containsClosure($0.type) }) || containsClosure(function.returnClause.type) {
    return nil
  }
  return function
}

func containsClosure(_ type: TypeSyntax) -> Bool {
  final class Finder: SyntaxVisitor {
    var found = false
    override func visit(_ node: FunctionTypeSyntax) -> SyntaxVisitorContinueKind {
      found = true
      return .skipChildren
    }
  }
  let finder = Finder(viewMode: .sourceAccurate)
  finder.walk(type)
  return finder.found
}

// MARK: - Records and enums

public func recordModel(_ structDecl: StructDeclSyntax) -> RexcRecordModel {
  var fields: [RexcRecordModel.Field] = []
  for item in structDecl.memberBlock.members {
    guard let varDecl = item.decl.as(VariableDeclSyntax.self),
      !varDecl.modifiers.contains(where: { $0.name.tokenKind == .keyword(.static) || $0.name.tokenKind == .keyword(.lazy) })
    else {
      continue
    }
    for binding in varDecl.bindings where binding.accessorBlock == nil {
      guard let identifier = binding.pattern.as(IdentifierPatternSyntax.self), let type = binding.typeAnnotation?.type else {
        continue
      }
      fields.append(
        RexcRecordModel.Field(
          name: identifier.identifier.text,
          type: type.trimmedDescription,
          hasDefault: binding.initializer != nil
        )
      )
    }
  }
  return RexcRecordModel(name: structDecl.name.text, fields: fields)
}

/// The stored properties whose types `@RexcRecord` needs to encode and decode but cannot infer from syntax.
public func untypedRecordFields(_ structDecl: StructDeclSyntax) -> [(name: String, binding: PatternBindingSyntax)] {
  var untyped: [(name: String, binding: PatternBindingSyntax)] = []
  for item in structDecl.memberBlock.members {
    guard let varDecl = item.decl.as(VariableDeclSyntax.self),
      !varDecl.modifiers.contains(where: { $0.name.tokenKind == .keyword(.static) || $0.name.tokenKind == .keyword(.lazy) })
    else {
      continue
    }
    // Each binding needs its own annotation: in `var a, b: Int` the model would see only `b`.
    for binding in varDecl.bindings where binding.accessorBlock == nil && binding.typeAnnotation == nil {
      untyped.append((binding.pattern.trimmedDescription, binding))
    }
  }
  return untyped
}

public func untypedRecordFieldMessage(_ name: String, record: String) -> String {
  "@RexcRecord '\(record)': the field '\(name)' has no type annotation, so it can't cross to Rust or Node. Write its type out (for example 'var \(name): Bool = false')"
}

// MARK: - Unions

/// A `@RexcUnion` that can't cross to Rust: the node, and why.
public struct RexcUnionIssue {
  public var node: Syntax
  public var message: String
  public var id: String
}

/// The union of a `@RexcUnion` enum, and what keeps it from crossing (each case is a tag, carries one value, or carries
/// two or more labeled values, which cross as a record's fields).
public func unionModel(_ enumDecl: EnumDeclSyntax) -> (model: RexcUnionModel, issues: [RexcUnionIssue]) {
  let name = enumDecl.name.text
  var issues: [RexcUnionIssue] = []
  if let generics = enumDecl.genericParameterClause {
    issues.append(
      RexcUnionIssue(
        node: Syntax(generics),
        message: "@RexcUnion '\(name)' can't be generic: its Rust type is the same in every build",
        id: "rexc-union-generic"
      )
    )
  }
  var cases: [RexcUnionModel.Case] = []
  for item in enumDecl.memberBlock.members {
    guard let caseDecl = item.decl.as(EnumCaseDeclSyntax.self) else { continue }
    for element in caseDecl.elements {
      let caseName = element.name.text
      let parameters = Array(element.parameterClause?.parameters ?? [])
      var values: [RexcUnionModel.Value] = []
      for parameter in parameters {
        if containsClosure(parameter.type) {
          issues.append(
            RexcUnionIssue(
              node: Syntax(parameter.type),
              message: "@RexcUnion case '\(caseName)' can't carry a closure: a union's values cross to Rust as data",
              id: "rexc-union-closure"
            )
          )
        } else if let (node, typeName) = firstJavaScriptOnlyType(in: parameter.type) {
          issues.append(
            RexcUnionIssue(
              node: Syntax(node),
              message: "@RexcUnion case '\(caseName)' carries '\(typeName)', which has no Rust form",
              id: "rexc-union-javascript-only"
            )
          )
        } else if let node = firstSharedRef(in: parameter.type) {
          issues.append(
            RexcUnionIssue(
              node: Syntax(node),
              message: "@RexcUnion case '\(caseName)' can't carry a SharedRef: a platform object crosses to Rust only by itself, as a parameter, result or payload",
              id: "rexc-union-shared-ref"
            )
          )
        }
        values.append(RexcUnionModel.Value(label: parameter.firstName?.text, type: parameter.type.trimmedDescription))
      }
      if values.count > 1, values.contains(where: { $0.label == nil || $0.label == "_" }) {
        issues.append(
          RexcUnionIssue(
            node: Syntax(element),
            message:
              "@RexcUnion case '\(caseName)' carries \(values.count) values without a label on each: label them (`case \(caseName)(x: Int, y: Int)`), so they cross as the fields of a record, or carry one @RexcRecord",
            id: "rexc-union-unlabeled-values"
          )
        )
      }
      cases.append(RexcUnionModel.Case(name: caseName, values: values))
    }
  }
  return (RexcUnionModel(name: name, cases: cases), issues)
}

// MARK: - Specs

/// The arguments of `@RexcSpec` (REXC.md, Appendix A).
public struct RexcSpecArguments: Sendable {
  public var name: String
  /// The implementing class, from `implementation: <Class>.self`.
  public var implementation: String
  public var fingerprints: [String: String]
  public var events: [String]
  public var observed: [String]
  public var installed: [String]
  public var rs: [String]
  public var js: [String]
  public var rsModule: Bool
  public var jsModule: Bool

  /// Reads the attribute; nil when an argument isn't written as Appendix A writes it.
  public init?(_ attribute: AttributeSyntax) {
    guard case .argumentList(let arguments) = attribute.arguments else { return nil }
    var name: String?
    var implementation: String?
    var fingerprints: [String: String]?
    var events: [String] = []
    var observed: [String] = []
    var installed: [String] = []
    var rs: [String] = []
    var js: [String] = []
    var rsModule = false
    var jsModule = false
    for argument in arguments {
      let expression = argument.expression
      switch argument.label?.text {
      case "name": name = stringLiteralValue(expression)
      case "implementation":
        let text = expression.trimmedDescription
        guard text.hasSuffix(".self") else { return nil }
        implementation = String(text.dropLast(5))
      case "fingerprints":
        if let dictionary = expression.as(DictionaryExprSyntax.self) {
          var values: [String: String] = [:]
          if case .elements(let elements) = dictionary.content {
            for element in elements {
              guard let key = stringLiteralValue(element.key), let value = stringLiteralValue(element.value) else { return nil }
              values[key] = value
            }
          }
          fingerprints = values
        } else {
          return nil
        }
      case "events": events = stringArray(expression) ?? []
      case "observed": observed = stringArray(expression) ?? []
      case "installed": installed = stringArray(expression) ?? []
      case "rs": rs = stringArray(expression) ?? []
      case "js": js = stringArray(expression) ?? []
      case "rsModule": rsModule = expression.trimmedDescription == "true"
      case "jsModule": jsModule = expression.trimmedDescription == "true"
      default: return nil
      }
    }
    guard let name, let implementation, let fingerprints else { return nil }
    self.name = name
    self.implementation = implementation
    self.fingerprints = fingerprints
    self.events = events
    self.observed = observed
    self.installed = installed
    self.rs = rs
    self.js = js
    self.rsModule = rsModule
    self.jsModule = jsModule
  }
}

private func upperFirst(_ text: String) -> String {
  guard let first = text.first else { return text }
  return first.uppercased() + text.dropFirst()
}

func stringLiteralValue(_ expression: ExprSyntax) -> String? {
  guard let literal = expression.as(StringLiteralExprSyntax.self) else { return nil }
  if literal.segments.isEmpty { return "" }
  guard literal.segments.count == 1, let segment = literal.segments.first?.as(StringSegmentSyntax.self) else { return nil }
  return segment.content.text
}

func stringArray(_ expression: ExprSyntax) -> [String]? {
  guard let array = expression.as(ArrayExprSyntax.self) else { return nil }
  return array.elements.compactMap { stringLiteralValue($0.expression) }
}

/// Whether a property requirement has a setter (`{ get set }`).
func hasSetter(_ binding: PatternBindingSyntax) -> Bool {
  guard let accessors = binding.accessorBlock?.accessors, case .accessors(let list) = accessors else { return false }
  return list.contains { $0.accessorSpecifier.tokenKind == .keyword(.set) }
}

/// The name token of a function or property requirement.
func memberNameToken(_ decl: DeclSyntax) -> TokenSyntax? {
  if let funcDecl = decl.as(FunctionDeclSyntax.self) { return funcDecl.name }
  return decl.as(VariableDeclSyntax.self)?.bindings.first?.pattern.as(IdentifierPatternSyntax.self)?.identifier
}

/// The `@RexcSpec` attribute of a protocol.
public func rexcSpecAttribute(_ decl: some SyntaxProtocol) -> AttributeSyntax? {
  attribute(named: "RexcSpec", of: decl)
}
