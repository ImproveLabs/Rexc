import Foundation
import SwiftIfConfig
import SwiftParser
import SwiftSyntax

/// Why something can't be opened to a test, where, and what to do.
struct RexcTestProblem: Error {
  let place: String
  let message: String
  let fix: String
}

final class RexcTestFile {
  let url: URL
  let isTest: Bool
  let text: String
  let tree: SourceFileSyntax
  private let converter: SourceLocationConverter
  private let shown: String

  init(_ url: URL, isTest: Bool) throws {
    self.url = url
    self.isTest = isTest
    text = try String(contentsOf: url, encoding: .utf8)
    tree = Parser.parse(source: text)
    converter = SourceLocationConverter(fileName: url.path, tree: tree)
    let folder = FileManager.default.currentDirectoryPath + "/"
    shown = url.path.hasPrefix(folder) ? String(url.path.dropFirst(folder.count)) : url.path
  }

  var name: String { url.lastPathComponent }

  func problem(at node: some SyntaxProtocol, _ message: String, fix: String) -> RexcTestProblem {
    let place = converter.location(for: node.positionAfterSkippingLeadingTrivia)
    return RexcTestProblem(place: "\(shown):\(place.line):\(place.column)", message: message, fix: fix)
  }
}

/// A member of a type and the file that declares it: the type's own, or an extension's.
struct RexcTestSourceMember {
  let decl: DeclSyntax
  let file: RexcTestFile
  let isMarked: Bool
}

/// A type as the sources declare it, with what its extensions add.
final class RexcTestType {
  /// Its name with those of the types around it.
  let path: [String]
  let decl: DeclSyntax
  let file: RexcTestFile
  var inherited: [TypeSyntax] = []
  var members: [RexcTestSourceMember] = []

  init(path: [String], decl: DeclSyntax, file: RexcTestFile) {
    self.path = path
    self.decl = decl
    self.file = file
  }

  var swift: String { path.joined(separator: ".") }
  var typescript: String { path.joined() }
  var isActor: Bool { decl.is(ActorDeclSyntax.self) }
  var isClass: Bool { decl.is(ClassDeclSyntax.self) || isActor }
}

/// `@RexcTest`, and what it is on.
struct RexcTestMark {
  let attribute: AttributeSyntax
  let decl: DeclSyntax
  let file: RexcTestFile
  /// The types around the declaration.
  let scope: [String]
}

/// The declarations of a test target and of what it tests, without compiling either.
final class RexcTestSources {
  private(set) var marks: [RexcTestMark] = []
  private var tests: [String: RexcTestType] = [:]
  private var tested: [String: RexcTestType] = [:]
  /// Types of one name in two modules under test, which only a use makes a problem.
  private var ambiguous: Set<String> = []
  private var extensions: [(decl: ExtensionDeclSyntax, file: RexcTestFile, scope: [String])] = []
  private let configuration: any BuildConfiguration

  init(files: [RexcTestFile], configuration: any BuildConfiguration) {
    self.configuration = configuration
    for file in files {
      collect(declarations(in: file.tree.statements), file, scope: [])
    }
    // Types in an extension can have extensions of their own, so this ends when a round finds nothing new.
    var rest = extensions
    while !rest.isEmpty {
      extensions = []
      var unknown: [(decl: ExtensionDeclSyntax, file: RexcTestFile, scope: [String])] = []
      for item in rest {
        guard let type = type(named: item.decl.extendedType.trimmedDescription, from: [], in: item.file) else {
          unknown.append(item)
          continue
        }
        let isMarked = rexcTestAttribute(item.decl.attributes) != nil
        type.inherited += item.decl.inheritanceClause?.inheritedTypes.map(\.type) ?? []
        fill(type, declarations(in: item.decl.memberBlock.members), item.file, isMarked: isMarked)
      }
      if unknown.count == rest.count { break }
      rest = unknown + extensions
    }
  }

  /// The type that `name` means at `scope`, from the inside out. A test target's own come first.
  func type(named name: String, from scope: [String], in file: RexcTestFile) -> RexcTestType? {
    for depth in stride(from: scope.count, through: 0, by: -1) {
      let path = (scope.prefix(depth) + [name]).joined(separator: ".")
      if file.isTest, let found = tests[path] { return found }
      if let found = tested[path] { return found }
    }
    // `Module.Type`
    if let dot = name.firstIndex(of: "."), scope.isEmpty || !name.isEmpty {
      return tested[String(name[name.index(after: dot)...])]
    }
    return nil
  }

  func isAmbiguous(_ type: RexcTestType) -> Bool { !type.file.isTest && ambiguous.contains(type.swift) }

  /// Whether `type` says that it conforms to one of `names`, itself or through a protocol of the sources.
  func conforms(_ type: RexcTestType, to names: Set<String>, seen: Set<String> = []) -> Bool {
    type.inherited.contains { includes($0, names, from: type, seen: seen.union([type.swift])) }
  }

  private func includes(_ written: TypeSyntax, _ names: Set<String>, from type: RexcTestType, seen: Set<String>) -> Bool {
    if let composition = written.as(CompositionTypeSyntax.self) {
      return composition.elements.contains { includes($0.type, names, from: type, seen: seen) }
    }
    if let attributed = written.as(AttributedTypeSyntax.self) {
      return includes(attributed.baseType, names, from: type, seen: seen)
    }
    let name = written.trimmedDescription
    if names.contains(name) || names.contains(where: { "Swift.\($0)" == name }) { return true }
    guard let found = self.type(named: name, from: type.path, in: type.file), !seen.contains(found.swift) else { return false }
    if let alias = found.decl.as(TypeAliasDeclSyntax.self) {
      return includes(alias.initializer.value, names, from: found, seen: seen.union([found.swift]))
    }
    return conforms(found, to: names, seen: seen)
  }

  /// The declarations of a file that the test build compiles, those under `#if` included.
  func declarations(in statements: CodeBlockItemListSyntax) -> [DeclSyntax] {
    statements.flatMap { statement -> [DeclSyntax] in
      guard case .decl(let decl) = statement.item else { return [] }
      guard let condition = decl.as(IfConfigDeclSyntax.self) else { return [decl] }
      guard case .statements(let active) = condition.activeClause(in: configuration).clause?.elements else { return [] }
      return declarations(in: active)
    }
  }

  func declarations(in members: MemberBlockItemListSyntax) -> [DeclSyntax] {
    members.flatMap { member -> [DeclSyntax] in
      guard let condition = member.decl.as(IfConfigDeclSyntax.self) else { return [member.decl] }
      guard case .decls(let active) = condition.activeClause(in: configuration).clause?.elements else { return [] }
      return declarations(in: active)
    }
  }

  private func collect(_ decls: [DeclSyntax], _ file: RexcTestFile, scope: [String]) {
    for decl in decls {
      if file.isTest, let attributed = decl.asProtocol((any WithAttributesSyntax).self),
        let attribute = rexcTestAttribute(attributed.attributes)
      {
        marks.append(RexcTestMark(attribute: attribute, decl: decl, file: file, scope: scope))
      }
      if let item = decl.as(ExtensionDeclSyntax.self) {
        extensions.append((item, file, scope))
        continue
      }
      guard let named = decl.asProtocol((any NamedDeclSyntax).self), isType(decl) else { continue }
      let type = RexcTestType(path: scope + [rexcTestName(named.name)], decl: decl, file: file)
      if file.isTest {
        tests[type.swift] = type
      } else if tested.updateValue(type, forKey: type.swift) != nil {
        ambiguous.insert(type.swift)
      }
      guard let group = decl.asProtocol((any DeclGroupSyntax).self) else { continue }
      type.inherited = group.inheritanceClause?.inheritedTypes.map(\.type) ?? []
      fill(type, declarations(in: group.memberBlock.members), file, isMarked: false)
    }
  }

  private func fill(_ type: RexcTestType, _ decls: [DeclSyntax], _ file: RexcTestFile, isMarked: Bool) {
    type.members += decls.map { RexcTestSourceMember(decl: $0, file: file, isMarked: isMarked) }
    collect(decls, file, scope: type.path)
  }

  private func isType(_ decl: DeclSyntax) -> Bool {
    decl.is(StructDeclSyntax.self) || decl.is(EnumDeclSyntax.self) || decl.is(ClassDeclSyntax.self)
      || decl.is(ActorDeclSyntax.self) || decl.is(ProtocolDeclSyntax.self) || decl.is(TypeAliasDeclSyntax.self)
  }
}

func rexcTestAttribute(_ attributes: AttributeListSyntax) -> AttributeSyntax? {
  for case .attribute(let attribute) in attributes
  where ["RexcTest", "RexcTesting.RexcTest"].contains(attribute.attributeName.trimmedDescription) {
    return attribute
  }
  return nil
}

/// A name without the backticks that let it be a keyword.
func rexcTestName(_ token: TokenSyntax) -> String { token.text.filter { $0 != "`" } }

/// The build that runs tests: for this Mac, in debug.
struct RexcTestConfiguration: BuildConfiguration {
  var conditions: Set<String>
  /// The modules that the sources are of.
  var modules: Set<String>
  let sdk: String?
  let isCatalyst: Bool

  func isCustomConditionSet(name: String) -> Bool { conditions.contains(name) }
  func hasFeature(name: String) -> Bool { true }
  func hasAttribute(name: String) -> Bool { true }
  func isActiveTargetOS(name: String) -> Bool { isCatalyst ? name == "iOS" : name == "macOS" || name == "OSX" }
  func isActiveTargetEnvironment(name: String) -> Bool { isCatalyst && name == "macCatalyst" }
  func isActiveTargetRuntime(name: String) -> Bool { name == "_ObjC" || name == "_multithreaded" }
  func isActiveTargetPointerAuthentication(name: String) -> Bool { name == "_none" }
  func isActiveTargetObjectFormat(name: String) -> Bool { name == "MachO" }

  func isActiveTargetArchitecture(name: String) -> Bool {
    #if arch(arm64)
      name == "arm64"
    #else
      name == "x86_64"
    #endif
  }

  func canImport(importPath: [(TokenSyntax, String)], version: CanImportVersion) -> Bool {
    guard let module = importPath.first?.1 else { return false }
    if modules.contains(module) { return true }
    guard let sdk else { return false }
    // UIKit and the rest that only Catalyst has are in a folder of their own.
    let roots = isCatalyst ? [sdk, "\(sdk)/System/iOSSupport"] : [sdk]
    return roots.contains { root in
      ["System/Library/Frameworks/\(module).framework", "usr/lib/swift/\(module).swiftmodule"].contains {
        FileManager.default.fileExists(atPath: "\(root)/\($0)")
      }
    }
  }

  var targetPointerBitWidth: Int { 64 }
  var targetAtomicBitWidths: [Int] { [8, 16, 32, 64, 128] }
  var endianness: Endianness { .little }
  var languageVersion: VersionTuple { VersionTuple(6) }
  var compilerVersion: VersionTuple { VersionTuple(6, 4) }
}
