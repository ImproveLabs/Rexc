import SwiftSyntax

/// What a value is on both sides of a call.
struct RexcTestShape {
  /// The type as the generated Swift writes it.
  var swift: String
  var typescript: String
  /// The type whose handle this is, and not a value in JSON.
  var object: RexcTestType?
  var isOptional = false
  var isVoid = false
  /// The names of a tuple's values, or their places. Only an answer by itself can be one.
  var tuple: (names: [String], isLabelled: Bool)?

  var optional: RexcTestShape {
    var shape = self
    shape.swift += "?"
    shape.typescript += " | null"
    shape.isOptional = true
    return shape
  }

  /// The type in a place where `| null` would take too much with it.
  var element: String { isOptional || typescript.contains(" | ") ? "(\(typescript))" : typescript }
}

/// Which way a value goes: Swift decodes an argument, and encodes an answer.
enum RexcTestDirection {
  case argument
  case answer

  var conformances: Set<String> { self == .argument ? ["Codable", "Decodable"] : ["Codable", "Encodable"] }
}

/// The types of one client.
final class RexcTestTypes {
  private let sources: RexcTestSources
  /// The types that a test holds by a handle, by their Swift names.
  let objects: Set<String>
  /// What gives types their JSON that have none of their own, for this client's Swift.
  private(set) var conformances: [String] = []
  private let conformers: RexcTestConformers
  /// The TypeScript of each type in JSON, in the order of their first use.
  private(set) var written: [(name: String, text: String)] = []
  private var names: [String: String] = [:]
  private var checked: Set<String> = []

  init(sources: RexcTestSources, objects: Set<String>, conformers: RexcTestConformers) {
    self.sources = sources
    self.conformers = conformers
    self.objects = objects
  }

  private static let numbers: Set<String> = [
    "Int", "Int8", "Int16", "Int32", "Int64", "UInt", "UInt8", "UInt16", "UInt32", "UInt64", "Double", "Float", "CGFloat",
    "TimeInterval", "CGWindowID", "CGDirectDisplayID", "CGKeyCode", "CGEventFlags.RawValue", "OSType", "OSStatus", "pid_t",
  ]
  /// Types of Apple's whose JSON is known.
  private static let known: [String: String] = [
    "String": "string", "Bool": "boolean", "UUID": "string", "URL": "string", "CGPoint": "[number, number]",
    "CGSize": "[number, number]", "CGVector": "[number, number]", "CGRect": "[[number, number], [number, number]]",
    // Top, left, bottom, right.
    "UIEdgeInsets": "[number, number, number, number]",
    // In base64.
    "Data": "string",
  ]

  func shape(
    _ type: TypeSyntax, from scope: [String], in file: RexcTestFile, _ direction: RexcTestDirection
  ) throws -> RexcTestShape {
    func inner(_ type: TypeSyntax) throws -> RexcTestShape { try value(type, from: scope, in: file, direction) }
    func refused(_ message: String, fix: String) -> RexcTestProblem { file.problem(at: type, message, fix: fix) }

    if let attributed = type.as(AttributedTypeSyntax.self) {
      if attributed.specifiers.contains(where: { $0.trimmedDescription == "inout" }) {
        throw refused("a test can't have an `inout` parameter", fix: "write a function in the test target that returns what it changed")
      }
      return try shape(attributed.baseType, from: scope, in: file, direction)
    }
    if let optional = type.as(OptionalTypeSyntax.self) { return try self.optional(optional.wrappedType, type, scope, file, direction) }
    if let optional = type.as(ImplicitlyUnwrappedOptionalTypeSyntax.self) {
      return try self.optional(optional.wrappedType, type, scope, file, direction)
    }
    if let array = type.as(ArrayTypeSyntax.self) {
      let element = try inner(array.element)
      return RexcTestShape(swift: "[\(element.swift)]", typescript: "\(element.element)[]")
    }
    if let dictionary = type.as(DictionaryTypeSyntax.self) {
      return try self.dictionary(dictionary.key, dictionary.value, scope, file, direction)
    }
    if let tuple = type.as(TupleTypeSyntax.self) {
      if tuple.elements.isEmpty { return RexcTestShape(swift: "Void", typescript: "void", isVoid: true) }
      if tuple.elements.count == 1, let only = tuple.elements.first { return try shape(only.type, from: scope, in: file, direction) }
      return try self.tuple(tuple, scope, file, direction)
    }
    if type.is(FunctionTypeSyntax.self) {
      throw refused(
        "a test can't pass or get a closure",
        fix: "write a function in the test target that makes the closure, or open the other members with `@RexcTest(only:)`")
    }
    if type.is(SomeOrAnyTypeSyntax.self) || type.is(CompositionTypeSyntax.self) {
      throw refused("`\(type.trimmedDescription)` doesn't say what the value is", fix: "write a function in the test target that has the type itself")
    }

    var name = type.trimmedDescription
    var arguments: [TypeSyntax] = []
    if let identifier = type.as(IdentifierTypeSyntax.self), let generic = identifier.genericArgumentClause {
      name = rexcTestName(identifier.name)
      arguments = generic.arguments.compactMap { argument in
        if case .type(let type) = argument.argument { type } else { nil }
      }
      switch (name, arguments.count) {
      case ("Array", 1):
        let element = try inner(arguments[0])
        return RexcTestShape(swift: "[\(element.swift)]", typescript: "\(element.element)[]")
      case ("Set", 1):
        let element = try inner(arguments[0])
        return RexcTestShape(swift: "Set<\(element.swift)>", typescript: "\(element.element)[]")
      case ("Optional", 1): return try self.optional(arguments[0], type, scope, file, direction)
      case ("Dictionary", 2): return try self.dictionary(arguments[0], arguments[1], scope, file, direction)
      default: throw refused("a generic type can't be opened to a test", fix: "write a function in the test target that has a type of its own")
      }
    }
    name = name.filter { $0 != "`" }
    if name == "Self", !scope.isEmpty {
      guard let own = sources.type(named: scope.joined(separator: "."), from: [], in: file) else {
        throw refused("`Self` is not in the sources", fix: "write the name of the type")
      }
      return try named(own, at: type, in: file, direction)
    }
    if let found = sources.type(named: name, from: scope, in: file) { return try named(found, at: type, in: file, direction) }
    let plain = name.split(separator: ".").last.map(String.init) ?? name
    if plain == "Void" { return RexcTestShape(swift: "Void", typescript: "void", isVoid: true) }
    if Self.numbers.contains(plain) { return RexcTestShape(swift: name, typescript: "number") }
    if let typescript = Self.known[plain] { return RexcTestShape(swift: name, typescript: typescript) }
    if plain == "Date" {
      throw refused("a `Date` has no one form in JSON", fix: "pass its `timeIntervalSince1970`")
    }
    throw refused(
      "`\(name)` is not in the sources, so its JSON is unknown",
      fix: "add its module's folder with `--sources`, or write a function in the test target with types of its own")
  }

  /// A type inside another, which is a value of its own and no handle.
  func value(
    _ type: TypeSyntax, from scope: [String], in file: RexcTestFile, _ direction: RexcTestDirection
  ) throws -> RexcTestShape {
    let shape = try shape(type, from: scope, in: file, direction)
    if let object = shape.object {
      throw file.problem(
        at: type, "a handle to `\(object.swift)` is an argument or an answer by itself, not inside another value",
        fix: "write a function in the test target that takes or returns one")
    }
    if shape.isVoid { throw file.problem(at: type, "`Void` is no value", fix: "leave it out") }
    if shape.tuple != nil { throw tupleProblem(type, file) }
    return shape
  }

  private func tupleProblem(_ type: TypeSyntax, _ file: RexcTestFile) -> RexcTestProblem {
    file.problem(at: type, "a tuple is an answer by itself, and nothing else", fix: "use an array or a struct in a function of the test target")
  }

  private func tuple(
    _ tuple: TupleTypeSyntax, _ scope: [String], _ file: RexcTestFile, _ direction: RexcTestDirection
  ) throws -> RexcTestShape {
    if direction == .argument { throw tupleProblem(TypeSyntax(tuple), file) }
    let names = tuple.elements.compactMap { $0.firstName.map(rexcTestName) }.filter { $0 != "_" }
    guard names.isEmpty || names.count == tuple.elements.count else {
      throw file.problem(at: tuple, "only some of this tuple's values have a name", fix: "name all of them, or none")
    }
    let shapes = try tuple.elements.map { try value($0.type, from: scope, in: file, direction) }
    let isLabelled = !names.isEmpty
    let typescript = isLabelled
      ? "{ \(zip(names, shapes).map { "\($0): \($1.typescript)" }.joined(separator: "; ")) }"
      : "[\(shapes.map(\.typescript).joined(separator: ", "))]"
    let swift = isLabelled ? zip(names, shapes).map { "\($0): \($1.swift)" } : shapes.map(\.swift)
    return RexcTestShape(
      swift: "(\(swift.joined(separator: ", ")))", typescript: typescript,
      tuple: (isLabelled ? names : shapes.indices.map(String.init), isLabelled))
  }

  private func optional(
    _ wrapped: TypeSyntax, _ type: TypeSyntax, _ scope: [String], _ file: RexcTestFile, _ direction: RexcTestDirection
  ) throws -> RexcTestShape {
    let shape = try shape(wrapped, from: scope, in: file, direction)
    if shape.isOptional || shape.isVoid {
      throw file.problem(at: type, "JSON has one null, so `\(type.trimmedDescription)` would lose which it is", fix: "return an enum of your own")
    }
    if shape.tuple != nil { throw tupleProblem(type, file) }
    if let object = shape.object, direction == .argument {
      throw file.problem(at: type, "a handle to `\(object.swift)` can't be left out", fix: "write a function in the test target without it")
    }
    return shape.optional
  }

  private func dictionary(
    _ key: TypeSyntax, _ value: TypeSyntax, _ scope: [String], _ file: RexcTestFile, _ direction: RexcTestDirection
  ) throws -> RexcTestShape {
    let name = key.trimmedDescription
    guard ["String", "Int"].contains(name), sources.type(named: name, from: scope, in: file) == nil else {
      throw file.problem(
        at: key, "Swift writes a dictionary by `\(name)` as an array of keys and values", fix: "use `String` or `Int` keys")
    }
    let value = try self.value(value, from: scope, in: file, direction)
    return RexcTestShape(
      swift: "[\(name): \(value.swift)]", typescript: "{ [key: \(name == "Int" ? "number" : "string")]: \(value.typescript) }")
  }

  private func named(
    _ type: RexcTestType, at use: TypeSyntax, in file: RexcTestFile, _ direction: RexcTestDirection
  ) throws -> RexcTestShape {
    if sources.isAmbiguous(type) {
      throw file.problem(
        at: use, "two of the modules under test have a `\(type.swift)`", fix: "write a function in the test target with a type of its own")
    }
    if let alias = type.decl.as(TypeAliasDeclSyntax.self) {
      return try shape(alias.initializer.value, from: Array(type.path.dropLast()), in: type.file, direction)
    }
    if rexcTestIsPrivate(type.decl) {
      throw file.problem(at: use, "`\(type.swift)` is private to its file", fix: "remove `private`: a test target is no part of the app")
    }
    if objects.contains(type.swift) { return RexcTestShape(swift: type.swift, typescript: type.typescript, object: type) }
    if type.isClass || type.decl.is(ProtocolDeclSyntax.self) {
      throw file.problem(
        at: use, "`\(type.swift)` is no value that JSON can carry",
        fix: type.isClass
          ? "open it in this file with `@RexcTest extension \(type.swift) {}`, and a test holds it by a handle"
          : "write a function in the test target that has the type itself")
    }
    let shape = RexcTestShape(swift: type.swift, typescript: type.typescript)
    guard checked.insert("\(direction) \(type.swift)").inserted else { return shape }
    let isEnum = type.decl.is(EnumDeclSyntax.self)
    if isEnum, !sources.conforms(type, to: ["String"]) {
      throw file.problem(
        at: use, "`\(type.swift)` is an enum without `String` raw values",
        fix: "write a function in the test target that has a `String` or a `Codable` struct for it")
    }
    if type.decl.as(StructDeclSyntax.self)?.genericParameterClause != nil {
      throw file.problem(at: use, "a generic type can't be opened to a test", fix: "write a function in the test target that has a type of its own")
    }
    let isWritten = sources.conforms(type, to: direction.conformances)
    for member in type.members where isWritten {
      let own =
        member.decl.as(InitializerDeclSyntax.self)?.signature.parameterClause.parameters.first?.firstName.text == "from"
        || member.decl.as(FunctionDeclSyntax.self).map {
          $0.name.text == "encode" && $0.signature.parameterClause.parameters.first?.firstName.text == "to"
        } ?? false
      if own {
        throw member.file.problem(
          at: member.decl, "`\(type.swift)` writes its own JSON, whose shape the generator can't read",
          fix: "pass a `Codable` struct of the test target")
      }
    }
    if !isWritten { try conform(type, direction, isEnum: isEnum, at: use, in: file) }
    if let other = names.updateValue(type.swift, forKey: type.typescript) {
      if other == type.swift { return shape }
      throw file.problem(at: use, "`\(other)` and `\(type.swift)` have one name in TypeScript", fix: "rename one of them")
    }
    // Before its fields, which can have the type itself in them.
    let place = written.count
    written.append((type.typescript, ""))
    written[place].text = isEnum ? try cases(of: type) : try fields(of: type, direction)
    return shape
  }

  /// Writes the JSON of a type that has none: in the test target, so that nothing of it is in what is tested.
  private func conform(
    _ type: RexcTestType, _ direction: RexcTestDirection, isEnum: Bool, at use: TypeSyntax, in file: RexcTestFile
  ) throws {
    let name = direction == .argument ? "Decodable" : "Encodable"
    let head = "extension \(type.swift): \(name) {"
    guard !isEnum else {
      // Swift has the rest for what has raw values.
      if conformers.claim(type, direction) { conformances.append("\(head)}") }
      return
    }
    let fields = try storedProperties(of: type).filter { !$0.isStatic && !($0.isConstant && $0.binding.initializer != nil && direction == .argument) }
    if let hidden = fields.first(where: { rexcTestIsPrivate(DeclSyntax($0.decl)) }) {
      throw file.problem(
        at: use, "`\(type.swift)` is not `Codable`, and its `\(hidden.name)` is private",
        fix: "make it `Codable`, pass a struct of the test target, or open it with `@RexcTest extension \(type.swift) {}`")
    }
    let isOwn = { (member: RexcTestSourceMember) in type.decl.as(StructDeclSyntax.self)?.memberBlock.members.contains { $0.decl.id == member.decl.id } ?? false }
    let initializers = type.members.filter(isOwn).compactMap { $0.decl.as(InitializerDeclSyntax.self) }
    let isMade = initializers.isEmpty || initializers.contains { initializer in
      initializer.optionalMark == nil
        && initializer.signature.parameterClause.parameters.map { rexcTestName($0.firstName) } == fields.map(\.name)
    }
    if direction == .argument, !isMade {
      throw file.problem(
        at: use, "`\(type.swift)` is not `Codable`, and no initializer takes just its properties",
        fix: "make it `Codable`, or pass a struct of the test target")
    }
    guard conformers.claim(type, direction) else { return }
    var lines: [String] = [head]
    let shapes = try fields.map { try value(try $0.type(), from: type.path, in: $0.file, direction) }
    if direction == .answer {
      lines.append("  public func encode(to encoder: any Encoder) throws {")
      lines.append("    \(fields.isEmpty ? "_" : "var values") = encoder.container(keyedBy: RexcTestKey.self)")
      lines += zip(fields, shapes).map { field, shape in
        "    try values.encode\(shape.isOptional ? "IfPresent" : "")(`\(field.name)`, forKey: \(rexcTestQuoted(field.name)))"
      }
    } else {
      lines.append("  public init(from decoder: any Decoder) throws {")
      if !fields.isEmpty { lines.append("    let values = try decoder.container(keyedBy: RexcTestKey.self)") }
      let arguments = zip(fields, shapes).map { field, shape in
        let type = shape.isOptional ? String(shape.swift.dropLast()) : shape.swift
        return "      \(field.name): \(shape.isOptional ? "values.decodeIfPresent" : "values.decode")(\(type).self, forKey: \(rexcTestQuoted(field.name)))"
      }
      lines.append(arguments.isEmpty ? "    self.init()" : "    try self.init(\n\(arguments.joined(separator: ",\n")))")
    }
    conformances.append((lines + ["  }", "}"]).joined(separator: "\n"))
  }

  private func cases(of type: RexcTestType) throws -> String {
    var values: [String] = []
    for member in type.members {
      for item in member.decl.as(EnumCaseDeclSyntax.self)?.elements ?? [] {
        guard let raw = item.rawValue?.value else {
          values.append(rexcTestQuoted(rexcTestName(item.name)))
          continue
        }
        guard let text = raw.as(StringLiteralExprSyntax.self)?.representedLiteralValue else {
          throw member.file.problem(at: raw, "the raw value is no plain text", fix: "write it as one string")
        }
        values.append(rexcTestQuoted(text))
      }
    }
    return values.isEmpty ? "never" : values.joined(separator: " | ")
  }

  private func fields(of type: RexcTestType, _ direction: RexcTestDirection) throws -> String {
    let keys = try codingKeys(of: type)
    var lines: [String] = []
    for property in try storedProperties(of: type) where !property.isStatic {
      guard let key = keys == nil ? property.name : keys?[property.name] else { continue }
      let shape = try value(property.type(), from: type.path, in: property.file, direction)
      let written = rexcTestIsIdentifier(key) ? key : rexcTestQuoted(key)
      // Swift leaves an optional field without a value out.
      lines += rexcTestComment(property.decl, indent: "  ")
      lines.append("  \(written)\(shape.isOptional ? "?" : ""): \(shape.typescript);")
    }
    return lines.isEmpty ? "{ [key: string]: never }" : "{\n\(lines.joined(separator: "\n"))\n}"
  }

  private func codingKeys(of type: RexcTestType) throws -> [String: String]? {
    guard let member = type.members.first(where: { $0.decl.as(EnumDeclSyntax.self)?.name.text == "CodingKeys" }),
      let decl = member.decl.as(EnumDeclSyntax.self)
    else { return nil }
    var keys: [String: String] = [:]
    for item in sources.declarations(in: decl.memberBlock.members).flatMap({ $0.as(EnumCaseDeclSyntax.self)?.elements ?? [] }) {
      let name = rexcTestName(item.name)
      keys[name] = item.rawValue?.value.as(StringLiteralExprSyntax.self)?.representedLiteralValue ?? name
    }
    return keys
  }

  func storedProperties(of type: RexcTestType) throws -> [RexcTestProperty] {
    try type.members.flatMap { member in
      try member.decl.as(VariableDeclSyntax.self).map { try rexcTestProperties($0, in: member.file) } ?? []
    }.filter(\.isStored)
  }
}

/// Which types have been given their JSON in a test target, where each can have it once.
final class RexcTestConformers {
  private var claimed: Set<String> = []

  func claim(_ type: RexcTestType, _ direction: RexcTestDirection) -> Bool {
    claimed.insert("\(direction) \(type.swift)").inserted
  }
}

/// One name of a `var` or a `let`.
struct RexcTestProperty {
  let name: String
  let decl: VariableDeclSyntax
  let binding: PatternBindingSyntax
  let written: TypeSyntax?
  let file: RexcTestFile

  var isConstant: Bool { decl.bindingSpecifier.text == "let" }
  var isStatic: Bool { rexcTestHas(decl.modifiers, "static", "class") }
  var hasDefault: Bool {
    binding.initializer != nil
      || !isConstant && (written?.is(OptionalTypeSyntax.self) == true || written?.is(ImplicitlyUnwrappedOptionalTypeSyntax.self) == true)
  }

  private var accessors: [String]? {
    switch binding.accessorBlock?.accessors {
    case nil: nil
    case .getter: ["get"]
    case .accessors(let list): list.map(\.accessorSpecifier.text)
    }
  }

  var isStored: Bool { accessors?.allSatisfy { ["willSet", "didSet"].contains($0) } ?? !rexcTestHas(decl.modifiers, "lazy") }

  var getter: AccessorDeclSyntax? {
    guard case .accessors(let list) = binding.accessorBlock?.accessors else { return nil }
    return list.first { $0.accessorSpecifier.text == "get" }
  }

  var canBeSet: Bool {
    if isConstant { return false }
    for modifier in decl.modifiers where modifier.detail?.detail.text == "set" {
      if ["private", "fileprivate"].contains(modifier.name.text) { return false }
    }
    return accessors.map { $0.contains("set") || $0.contains("_modify") || isStored } ?? true
  }

  /// Its type as written, or that of its literal.
  func type() throws -> TypeSyntax {
    if let written { return written }
    let value = binding.initializer?.value
    if value?.is(StringLiteralExprSyntax.self) == true { return "String" }
    if value?.is(BooleanLiteralExprSyntax.self) == true { return "Bool" }
    let number = value?.as(PrefixOperatorExprSyntax.self)?.expression ?? value
    if number?.is(IntegerLiteralExprSyntax.self) == true { return "Int" }
    if number?.is(FloatLiteralExprSyntax.self) == true { return "Double" }
    // `Shelf()`, which can only be an initializer.
    if let called = value?.as(FunctionCallExprSyntax.self)?.calledExpression.as(DeclReferenceExprSyntax.self)?.baseName,
      called.text.first?.isUppercase == true
    {
      return TypeSyntax(IdentifierTypeSyntax(name: called.trimmed))
    }
    throw file.problem(at: binding, "only the compiler knows the type of `\(name)`", fix: "write it: `\(name): Type`")
  }
}

func rexcTestProperties(_ decl: VariableDeclSyntax, in file: RexcTestFile) throws -> [RexcTestProperty] {
  var type: TypeSyntax?
  var properties: [RexcTestProperty] = []
  // `let x, y: Double` has the type of both at its end.
  for binding in decl.bindings.reversed() {
    guard let name = binding.pattern.as(IdentifierPatternSyntax.self)?.identifier else {
      throw file.problem(at: binding, "a test can't have several values of one pattern", fix: "declare each by itself")
    }
    if let own = binding.typeAnnotation?.type { type = own } else if binding.initializer != nil { type = nil }
    properties.append(RexcTestProperty(name: rexcTestName(name), decl: decl, binding: binding, written: type, file: file))
  }
  return properties.reversed()
}

func rexcTestHas(_ modifiers: DeclModifierListSyntax, _ names: String...) -> Bool {
  modifiers.contains { $0.detail == nil && names.contains($0.name.text) }
}

func rexcTestIsPrivate(_ decl: DeclSyntax) -> Bool {
  decl.asProtocol((any WithModifiersSyntax).self).map { rexcTestHas($0.modifiers, "private", "fileprivate") } ?? false
}

func rexcTestIsIdentifier(_ name: String) -> Bool {
  guard let first = name.unicodeScalars.first else { return false }
  let isLetter = { (it: Unicode.Scalar) in it == "_" || it == "$" || ("a"..."z").contains(it) || ("A"..."Z").contains(it) }
  return isLetter(first) && name.unicodeScalars.allSatisfy { isLetter($0) || ("0"..."9").contains($0) }
}

/// `text` as a string in TypeScript, and in Swift.
func rexcTestQuoted(_ text: String) -> String {
  var out = "\""
  for character in text.unicodeScalars {
    switch character {
    case "\"", "\\": out += "\\\(character)"
    case "\n": out += "\\n"
    case "\r": out += "\\r"
    case "\t": out += "\\t"
    default: out.unicodeScalars.append(character)
    }
  }
  return out + "\""
}

/// The `///` lines above a declaration, for TypeScript.
func rexcTestComment(_ decl: some SyntaxProtocol, indent: String) -> [String] {
  let lines = decl.leadingTrivia.compactMap { piece -> String? in
    guard case .docLineComment(let text) = piece else { return nil }
    return String(text.dropFirst(3).drop { $0 == " " }).replacing("*/", with: "* /")
  }
  if lines.isEmpty { return [] }
  if lines.count == 1 { return ["\(indent)/** \(lines[0]) */"] }
  return ["\(indent)/**"] + lines.map { "\(indent) *\($0.isEmpty ? "" : " \($0)")" } + ["\(indent) */"]
}
