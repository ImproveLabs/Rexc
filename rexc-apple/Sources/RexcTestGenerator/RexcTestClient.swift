import SwiftSyntax

/// What one file of a test target opens.
struct RexcTestClient {
  /// A type with members that are open.
  struct Group {
    let type: RexcTestType
    var statics: [Call] = []
    var instance: [Call] = []
  }

  struct Parameter {
    /// Its name in Swift's body, which is the one in the message and in TypeScript.
    let name: String
    let shape: RexcTestShape
  }

  struct Call {
    let command: String
    let typescript: String
    let parameters: [Parameter]
    let answer: RexcTestShape
    /// The Swift that does it, from the code of its arguments.
    let swift: String
    let comment: [String]
  }

  let file: RexcTestFile
  let types: RexcTestTypes
  var functions: [Call] = []
  var groups: [Group] = []
  /// The `#if` that everything open is under.
  var condition: (text: String, statements: CodeBlockItemListSyntax)?
}

/// A declaration to open, before its types are read.
private struct Opened {
  let decl: DeclSyntax
  let file: RexcTestFile
  let type: RexcTestType?
  /// The name that `@RexcTest(name:)` gives it.
  let name: String?
  /// The initializer that Swift writes, of the type at `decl`.
  var isImplicit = false
}

extension RexcTestClient {
  /// Reads what `marks` of `file` open. Each problem that it meets goes to `problems`.
  init(
    _ file: RexcTestFile, marks: [RexcTestMark], sources: RexcTestSources, conformers: RexcTestConformers,
    problems: inout [RexcTestProblem]
  ) {
    var opened: [Opened] = []
    for mark in marks {
      do {
        opened += try Self.open(mark, all: marks, sources)
      } catch {
        problems.append(error)
      }
    }
    let instance = opened.filter { item in
      item.type != nil && !item.isImplicit && !item.decl.is(InitializerDeclSyntax.self) && !Self.isStatic(item.decl)
    }
    self.file = file
    types = RexcTestTypes(sources: sources, objects: Set(instance.compactMap(\.type?.swift)), conformers: conformers)
    for item in opened {
      do {
        try add(item, sources)
      } catch let problem as RexcTestProblem {
        problems.append(problem)
      } catch {
        fatalError("\(error)")
      }
    }
    do {
      condition = try Self.condition(around: marks, in: file)
    } catch {
      problems.append(error)
    }
    problems += unreachable(marks)
    problems += collisions(marks)
  }

  private static func condition(
    around marks: [RexcTestMark], in file: RexcTestFile
  ) throws(RexcTestProblem) -> (text: String, statements: CodeBlockItemListSyntax)? {
    var found: Set<SyntaxIdentifier?> = []
    var result: (text: String, statements: CodeBlockItemListSyntax)?
    for mark in marks {
      // The outermost, so that a condition inside it is on one of its declarations only.
      var outer: IfConfigDeclSyntax?
      var node = Syntax(mark.decl)
      while let parent = node.parent {
        outer = parent.as(IfConfigDeclSyntax.self) ?? outer
        node = parent
      }
      if found.insert(outer?.id).inserted, found.count > 1 {
        throw file.problem(at: mark.decl, "what this file opens is under different `#if`s", fix: "put all of it under one, or into files of its own")
      }
      guard let outer, result == nil else { continue }
      guard let clause = outer.clauses.first, let text = clause.condition?.trimmedDescription,
        case .statements(let statements) = clause.elements, clause.position <= mark.decl.position, mark.decl.position < clause.endPosition
      else { throw file.problem(at: mark.decl, "this is under `#else`", fix: "put it under the `#if` itself") }
      result = (text, statements)
    }
    return result
  }

  // MARK: What a mark opens

  private static func open(_ mark: RexcTestMark, all: [RexcTestMark], _ sources: RexcTestSources) throws(RexcTestProblem) -> [Opened] {
    let (name, only) = try arguments(of: mark)
    if rexcTestIsPrivate(mark.decl) {
      throw mark.file.problem(at: mark.decl, "what is private to its file can't be opened", fix: "remove `private`: a test target is no part of the app")
    }
    let isType = mark.decl.asProtocol((any DeclGroupSyntax).self) != nil
    if !isType {
      if !only.isEmpty {
        throw mark.file.problem(at: mark.attribute, "`only` names members, and this has none", fix: "use `@RexcTest`")
      }
      guard mark.decl.is(FunctionDeclSyntax.self) || mark.decl.is(VariableDeclSyntax.self) || mark.decl.is(InitializerDeclSyntax.self)
      else {
        throw mark.file.problem(at: mark.attribute, "this can't be opened to a test", fix: "put `@RexcTest` on a function, a property, a type or an extension")
      }
      guard !mark.scope.isEmpty else { return [Opened(decl: mark.decl, file: mark.file, type: nil, name: name)] }
      guard let type = sources.type(named: mark.scope.joined(separator: "."), from: [], in: mark.file) else { return [] }
      // The mark on the type opens it, and this one only names it.
      let isOpen = type.members.contains { $0.decl.id == mark.decl.id && $0.isMarked }
        || all.contains { $0.decl.id == type.decl.id }
      return isOpen ? [] : [Opened(decl: mark.decl, file: mark.file, type: type, name: name)]
    }

    if name != nil {
      throw mark.file.problem(at: mark.attribute, "`name` is for one function or member", fix: "put it on the member that it names")
    }
    let type: RexcTestType
    var members: [RexcTestSourceMember]
    var isWhole = true
    if let item = mark.decl.as(ExtensionDeclSyntax.self) {
      let written = item.extendedType.trimmedDescription
      guard let found = sources.type(named: written, from: [], in: mark.file) else {
        throw mark.file.problem(
          at: item.extendedType, "`\(written)` is not in the sources, or is under an `#if` that is off on macOS", fix: "add its module's folder with `--sources`")
      }
      type = found
      let own = sources.declarations(in: item.memberBlock.members)
      isWhole = own.isEmpty
      members = own.isEmpty
        ? type.members.filter { !$0.isMarked }
        : own.map { RexcTestSourceMember(decl: $0, file: mark.file, isMarked: true) }
    } else {
      guard !mark.decl.is(ProtocolDeclSyntax.self),
        let found = sources.type(named: (mark.scope + [declared(mark.decl)]).joined(separator: "."), from: [], in: mark.file)
      else { throw mark.file.problem(at: mark.attribute, "a protocol has nothing to call", fix: "open a type that conforms to it") }
      type = found
      members = type.members.filter { !$0.isMarked }
    }
    if type.decl.asProtocol((any WithGenericParametersSyntax).self)?.genericParameterClause != nil {
      throw mark.file.problem(at: mark.decl, "a generic type can't be opened to a test", fix: "write a type in the test target that has one of it")
    }

    var opened: [Opened] = members.compactMap { member in
      guard member.decl.is(FunctionDeclSyntax.self) || member.decl.is(VariableDeclSyntax.self) || member.decl.is(InitializerDeclSyntax.self),
        !rexcTestIsPrivate(member.decl)
      else { return nil }
      let named = member.decl.asProtocol((any WithAttributesSyntax).self).flatMap { rexcTestAttribute($0.attributes) }
      let name = named.flatMap { try? arguments(of: RexcTestMark(attribute: $0, decl: member.decl, file: member.file, scope: [])).name }
      return Opened(decl: member.decl, file: member.file, type: type, name: name)
    }
    let hasInitializer = type.members.contains { $0.decl.is(InitializerDeclSyntax.self) && $0.file.isTest == type.file.isTest }
    if isWhole, !hasInitializer, !type.decl.is(EnumDeclSyntax.self) {
      opened.append(Opened(decl: type.decl, file: type.file, type: type, name: nil, isImplicit: true))
    }
    if !only.isEmpty {
      let reachable = opened.map { names(of: $0) }
      for wanted in only where !reachable.contains(where: { $0.contains(wanted) }) {
        let known = Set(reachable.flatMap { $0 }).sorted().map { "`\($0)`" }.joined(separator: ", ")
        throw mark.file.problem(
          at: mark.attribute, "`\(type.swift)` has no `\(wanted)` that a test can reach", fix: known.isEmpty ? "remove `private` from it" : "name one of \(known)")
      }
      opened = zip(opened, reachable).filter { !$0.1.isDisjoint(with: only) }.map(\.0)
    } else if isWhole, !opened.contains(where: { !isStatic($0.decl) && !$0.isImplicit && !$0.decl.is(InitializerDeclSyntax.self) }) {
      // Nothing can be done with an instance, so none is made.
      opened.removeAll { $0.isImplicit || $0.decl.is(InitializerDeclSyntax.self) }
    }
    if opened.isEmpty {
      throw mark.file.problem(at: mark.decl, "this opens nothing", fix: "give it a function or a property that is not private")
    }
    return opened
  }

  private static func arguments(of mark: RexcTestMark) throws(RexcTestProblem) -> (name: String?, only: [String]) {
    var name: String?
    var only: [String] = []
    guard case .argumentList(let list) = mark.attribute.arguments else { return (nil, []) }
    for argument in list {
      guard let text = argument.expression.as(StringLiteralExprSyntax.self)?.representedLiteralValue else {
        throw mark.file.problem(at: argument, "the generator reads only plain text here", fix: "write the name as one string")
      }
      if argument.label?.text == "name" { name = text } else { only.append(text) }
    }
    if let name, !rexcTestIsIdentifier(name) {
      throw mark.file.problem(at: mark.attribute, "`\(name)` is no name in TypeScript", fix: "use letters, digits and `_`")
    }
    return (name, only)
  }

  private static func declared(_ decl: DeclSyntax) -> String {
    decl.asProtocol((any NamedDeclSyntax).self).map { rexcTestName($0.name) } ?? ""
  }

  private static func names(of item: Opened) -> Set<String> {
    if item.isImplicit || item.decl.is(InitializerDeclSyntax.self) { return ["init"] }
    if let variable = item.decl.as(VariableDeclSyntax.self) {
      return Set(variable.bindings.compactMap { $0.pattern.as(IdentifierPatternSyntax.self).map { rexcTestName($0.identifier) } })
    }
    return [declared(item.decl)]
  }

  private static func isStatic(_ decl: DeclSyntax) -> Bool {
    decl.asProtocol((any WithModifiersSyntax).self).map { rexcTestHas($0.modifiers, "static", "class") } ?? false
  }

  // MARK: Calls

  private mutating func add(_ item: Opened, _ sources: RexcTestSources) throws {
    if let function = item.decl.as(FunctionDeclSyntax.self) {
      try add(function, item)
    } else if let variable = item.decl.as(VariableDeclSyntax.self) {
      for property in try rexcTestProperties(variable, in: item.file) { try add(property, item) }
    } else if let type = item.type {
      if let initializer = item.decl.as(InitializerDeclSyntax.self) {
        try add(initializer, item, of: type)
      } else {
        try addImplicit(type)
      }
    }
  }

  private mutating func add(_ function: FunctionDeclSyntax, _ item: Opened) throws {
    if case .binaryOperator = function.name.tokenKind {
      throw item.file.problem(at: function, "an operator has no name in TypeScript", fix: "write a function in the test target that uses it")
    }
    try refuseGeneric(function.genericParameterClause, item.file)
    let isStatic = Self.isStatic(item.decl)
    let (parameters, code) = try read(function.signature.parameterClause, item)
    var answer = RexcTestShape(swift: "Void", typescript: "void", isVoid: true)
    if let type = function.signature.returnClause?.type {
      answer = try types.shape(type, from: item.type?.path ?? [], in: item.file, .answer)
    }
    let waits = waits(function.modifiers, function.attributes, item, isStatic: isStatic) || isAsync(function.signature.effectSpecifiers?.asyncSpecifier)
    let name = rexcTestName(function.name)
    append(
      item, name: item.name ?? name, isStatic: isStatic, parameters, answer,
      swift: "\(waits ? "await " : "")\(owner(item, isStatic: isStatic))`\(name)`(\(code))",
      comment: rexcTestComment(function, indent: ""))
  }

  private mutating func add(_ property: RexcTestProperty, _ item: Opened) throws {
    let scope = item.type?.path ?? []
    let isStatic = property.isStatic
    let comment = rexcTestComment(property.decl, indent: "")
    let type = try property.type()
    let answer = try types.shape(type, from: scope, in: item.file, .answer)
    let isolated = waits(property.decl.modifiers, property.decl.attributes, item, isStatic: isStatic)
    // Only another module has to wait for a constant of an actor.
    let isOwnConstant = property.isConstant && item.file.isTest && item.type?.isActor == true
    let waits = isolated && !isOwnConstant || isAsync(property.getter?.effectSpecifiers?.asyncSpecifier)
    let place = "\(owner(item, isStatic: isStatic))`\(property.name)`"
    let name = item.name ?? property.name
    append(item, name: name, isStatic: isStatic, [], answer, swift: "\(waits ? "await " : "")\(place)", comment: comment)
    guard property.canBeSet, !isolated, answer.object == nil, answer.tuple == nil,
      let argument = try? types.shape(type, from: scope, in: item.file, .argument)
    else { return }
    append(
      item, name: "set\(name.prefix(1).uppercased())\(name.dropFirst())", isStatic: isStatic,
      [Parameter(name: "value", shape: argument)], RexcTestShape(swift: "Void", typescript: "void", isVoid: true),
      swift: "\(place) = \(code("value", argument))", comment: ["/** Sets `\(name)`. */"])
  }

  private mutating func add(_ initializer: InitializerDeclSyntax, _ item: Opened, of type: RexcTestType) throws {
    try refuseGeneric(initializer.genericParameterClause, item.file)
    let (parameters, code) = try read(initializer.signature.parameterClause, item)
    var answer = RexcTestShape(swift: type.swift, typescript: type.typescript, object: type)
    if initializer.optionalMark != nil { answer = answer.optional }
    let isGlobal = isOnGlobalActor(initializer.modifiers, initializer.attributes, item)
    let waits = isAsync(initializer.signature.effectSpecifiers?.asyncSpecifier) || isGlobal
    append(
      item, name: item.name ?? "create", isStatic: true, parameters, answer,
      swift: "\(waits ? "await " : "")\(type.swift)(\(code))", comment: rexcTestComment(initializer, indent: ""), command: item.name ?? "init")
  }

  /// `init()`, or that of a struct with its stored properties, as Swift writes it.
  private mutating func addImplicit(_ type: RexcTestType) throws {
    let stored = try types.storedProperties(of: type).filter { !$0.isStatic && !$0.hasDefault }
    // Then Swift's own initializer is private too, and something else makes the instances.
    if stored.contains(where: { rexcTestIsPrivate(DeclSyntax($0.decl)) }) { return }
    guard types.objects.contains(type.swift) else {
      throw type.file.problem(at: type.decl, "nothing can be done with a `\(type.swift)`", fix: "open one of its members too")
    }
    let parameters = try stored.map { property in
      Parameter(name: property.name, shape: try types.shape(try property.type(), from: type.path, in: property.file, .argument))
    }
    let item = Opened(decl: type.decl, file: type.file, type: type, name: nil, isImplicit: true)
    let waits = isOnGlobalActor([], [], item)
    append(
      item, name: "create", isStatic: true, parameters, RexcTestShape(swift: type.swift, typescript: type.typescript, object: type),
      swift: "\(waits ? "await " : "")\(type.swift)(\(parameters.map { "\($0.name): \(code($0.name, $0.shape))" }.joined(separator: ", ")))",
      comment: [], command: "init")
  }

  private mutating func append(
    _ item: Opened, name: String, isStatic: Bool, _ parameters: [Parameter], _ answer: RexcTestShape, swift: String,
    comment: [String], command: String? = nil
  ) {
    let prefix = item.type.map { "\($0.swift)." } ?? ""
    let call = Call(
      command: prefix + (isStatic || item.type == nil ? "" : "$self.") + (command ?? name), typescript: name, parameters: parameters,
      answer: answer, swift: swift, comment: comment)
    guard let type = item.type else {
      functions.append(call)
      return
    }
    let place = groups.firstIndex { $0.type === type } ?? groups.endIndex
    if place == groups.endIndex { groups.append(Group(type: type)) }
    if isStatic { groups[place].statics.append(call) } else { groups[place].instance.append(call) }
  }

  private func owner(_ item: Opened, isStatic: Bool) -> String {
    guard let type = item.type else { return "" }
    return isStatic ? "\(type.swift)." : "call.object(\(type.swift).self).value."
  }

  private func code(_ name: String, _ shape: RexcTestShape) -> String {
    let key = rexcTestQuoted(name)
    return shape.object == nil ? "call.argument(\(key), as: \(shape.swift).self)" : "call.object(\(shape.swift).self, \(key)).value"
  }

  private func read(_ clause: FunctionParameterClauseSyntax, _ item: Opened) throws -> ([Parameter], code: String) {
    var parameters: [Parameter] = []
    var written: [String] = []
    for parameter in clause.parameters {
      if parameter.ellipsis != nil {
        throw item.file.problem(at: parameter, "a test can't pass a variable number of arguments", fix: "write a function in the test target that takes an array")
      }
      let label = rexcTestName(parameter.firstName)
      let name = parameter.secondName.map(rexcTestName) ?? label
      if name == "_" {
        throw item.file.problem(at: parameter, "the parameter has no name", fix: "give it one: `_ name: Type`")
      }
      let shape = try types.shape(parameter.type, from: item.type?.path ?? [], in: item.file, .argument)
      if shape.isVoid { throw item.file.problem(at: parameter, "`Void` is no value", fix: "leave it out") }
      parameters.append(Parameter(name: name, shape: shape))
      written.append((label == "_" ? "" : "\(label): ") + code(name, shape))
    }
    return (parameters, written.joined(separator: ", "))
  }

  private func refuseGeneric(_ clause: GenericParameterClauseSyntax?, _ file: RexcTestFile) throws {
    guard let clause else { return }
    throw file.problem(at: clause, "a generic function can't be opened to a test", fix: "write a function in the test target that calls it with types of its own")
  }

  private func isAsync(_ token: TokenSyntax?) -> Bool { token != nil }

  /// Whether a call from the main actor has to wait for another actor.
  private func waits(_ modifiers: DeclModifierListSyntax, _ attributes: AttributeListSyntax, _ item: Opened, isStatic: Bool) -> Bool {
    if modifiers.contains(where: { $0.name.text == "nonisolated" }) { return false }
    if item.type?.isActor == true, !isStatic { return true }
    return isOnGlobalActor(modifiers, attributes, item)
  }

  /// By its name: a global actor that isn't called one shows as an error of the compiler in the generated file.
  private func isOnGlobalActor(_ modifiers: DeclModifierListSyntax, _ attributes: AttributeListSyntax, _ item: Opened) -> Bool {
    if modifiers.contains(where: { $0.name.text == "nonisolated" }) { return false }
    let own = Self.actor(in: attributes)
    let around = item.type?.decl.asProtocol((any WithAttributesSyntax).self).flatMap { Self.actor(in: $0.attributes) }
    guard let actor = own ?? around else { return false }
    return actor != "MainActor"
  }

  private static func actor(in attributes: AttributeListSyntax) -> String? {
    for case .attribute(let attribute) in attributes {
      let name = attribute.attributeName.trimmedDescription
      if name.hasSuffix("Actor") { return name }
    }
    return nil
  }

  // MARK: What only the whole shows

  private func unreachable(_ marks: [RexcTestMark]) -> [RexcTestProblem] {
    let calls = functions + groups.flatMap { $0.statics + $0.instance }
    return groups.compactMap { group in
      guard !group.instance.isEmpty, !calls.contains(where: { $0.answer.object === group.type }), let mark = marks.first else { return nil }
      let own = marks.first { $0.decl.as(ExtensionDeclSyntax.self)?.extendedType.trimmedDescription == group.type.swift } ?? mark
      return own.file.problem(
        at: own.decl, "nothing gives a test a `\(group.type.swift)`",
        fix: "open an initializer of it, or a function that returns one (`static func make() -> \(group.type.swift)`)")
    }
  }

  private func collisions(_ marks: [RexcTestMark]) -> [RexcTestProblem] {
    guard let mark = marks.first else { return [] }
    var problems: [RexcTestProblem] = []
    func check(_ names: [String], in place: String) {
      var seen: Set<String> = []
      for name in names where !seen.insert(name).inserted {
        problems.append(
          file.problem(at: mark.decl, "\(place) has two members that TypeScript calls `\(name)`", fix: "name one with `@RexcTest(name:)`, or open it through a function of the test target"))
      }
      if names.contains("then") {
        problems.append(
          file.problem(at: mark.decl, "\(place) has a `then`, and `await` takes what has one for a promise", fix: "name it with `@RexcTest(name:)`"))
      }
    }
    check(functions.map(\.typescript) + groups.filter { !$0.statics.isEmpty }.map(\.type.typescript), in: "`\(file.name)`")
    for group in groups {
      check(group.statics.map(\.typescript), in: "`\(group.type.swift)`")
      check(group.instance.map(\.typescript), in: "`\(group.type.swift)`")
    }
    let globals: Set<String> = ["Promise", "RexcCall", "AsyncDisposable", "WeakMap", "Symbol", "Error", "Omit", "Object", rexcTestInterface(file)]
    let interfaces = groups.filter { !$0.instance.isEmpty }.map(\.type.typescript)
    for name in types.written.map(\.name) + interfaces where globals.contains(name) {
      problems.append(file.problem(at: mark.decl, "the client has a `\(name)` of its own", fix: "rename the type or the file"))
    }
    return problems
  }
}

/// The TypeScript name of a file's client.
func rexcTestInterface(_ file: RexcTestFile) -> String { "\(rexcTestStem(file))Client" }

func rexcTestStem(_ file: RexcTestFile) -> String {
  String(file.url.deletingPathExtension().lastPathComponent.filter { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "_") })
}
