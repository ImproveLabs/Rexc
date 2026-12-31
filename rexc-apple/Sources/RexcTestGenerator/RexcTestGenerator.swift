import Foundation

private let usage = """
  Usage: rexc swift-tests --tests <folder> [options]

  Writes what lets tests in TypeScript call the Swift that `@RexcTest` opens in a test target: for `CartProbe.swift`,
  `CartProbe.gen.swift` beside it and `cart-probe-commands.gen.ts`. It reads the sources and compiles nothing.

    --tests <folder>       The test target
    --sources <folder>     The sources of a module that it tests. Repeat it for each
    --typescript <folder>  Where the TypeScript goes (beside the Swift by default)
    --module <name>        The test target's name (that of its folder by default)
    --define <name>        A condition of `#if`, besides DEBUG
    --catalyst             The tests are built for Mac Catalyst, as iOS code with UIKit
    --swift-file <name>    What the Swift files are called ("{name}.gen.swift" by default)
    --typescript-file <name>  And those of TypeScript ("{name}.gen.ts")
    --check                Write nothing, and fail if a file would change

  """

private struct Options {
  var tests: URL
  var sources: [URL] = []
  var typescript: URL
  var module: String
  var conditions: Set<String> = ["DEBUG"]
  var check = false
  var isCatalyst = false
  var swiftFile = "{name}.gen.swift"
  var typescriptFile = "{name}.gen.ts"

  init(_ arguments: [String]) throws(RexcTestUsage) {
    var tests: String?
    var typescript: String?
    var module: String?
    var rest = arguments[...]
    while let option = rest.popFirst() {
      if option == "--check" {
        check = true
        continue
      }
      if option == "--catalyst" {
        isCatalyst = true
        continue
      }
      guard
        ["--tests", "--sources", "--typescript", "--module", "--define", "--swift-file", "--typescript-file"].contains(option)
      else {
        throw RexcTestUsage(text: "unknown option `\(option)`")
      }
      guard let value = rest.popFirst() else { throw RexcTestUsage(text: "`\(option)` needs a value") }
      switch option {
      case "--tests": tests = value
      case "--sources": sources.append(URL(fileURLWithPath: value, isDirectory: true))
      case "--typescript": typescript = value
      case "--module": module = value
      case "--swift-file", "--typescript-file":
        let ending = option == "--swift-file" ? ".swift" : ".ts"
        guard value.contains("{name}"), value != "{name}\(ending)", value.hasSuffix(ending), !value.contains("/") else {
          throw RexcTestUsage(text: "`\(option)` is a file's name with `{name}` and more in it, and ends in `\(ending)`")
        }
        if option == "--swift-file" { swiftFile = value } else { typescriptFile = value }
      default: conditions.insert(value)
      }
    }
    guard let tests else { throw RexcTestUsage(text: "`--tests` is missing") }
    self.tests = URL(fileURLWithPath: tests, isDirectory: true).standardizedFileURL
    self.typescript = typescript.map { URL(fileURLWithPath: $0, isDirectory: true).standardizedFileURL } ?? self.tests
    self.module = String((module ?? self.tests.lastPathComponent).map { $0.isASCII && ($0.isLetter || $0.isNumber) ? $0 : "_" })
    // Without one, the TypeScript of a nested file is beside it.
    isBeside = typescript == nil
  }

  let isBeside: Bool
}

private struct RexcTestUsage: Error { let text: String }

/// `rexc swift-tests`. Ends the program with status 1 if something can't be opened or, with `--check`, is out of date.
public func runRexcTestGenerator(_ arguments: [String]) {
  if arguments.contains("--help") {
    print(usage)
    return
  }
  do {
    try generate(try Options(arguments))
  } catch let error as RexcTestUsage {
    fail("error: \(error.text)\n\n\(usage)")
  } catch {
    fail("error: \(error.localizedDescription)")
  }
}

private func generate(_ options: Options) throws {
  let header = rexcTestHeader(options.module)
  let testFiles = try swiftFiles(in: options.tests, isTest: true).filter { !$0.text.hasPrefix(header) }
  let sourceFiles = try options.sources.flatMap { try swiftFiles(in: $0, isTest: false) }
  let configuration = RexcTestConfiguration(
    conditions: options.conditions,
    modules: Set(options.sources.map { $0.lastPathComponent.replacing("-", with: "_") } + ["RexcTesting"]),
    sdk: sdk(),
    isCatalyst: options.isCatalyst)
  let sources = RexcTestSources(files: testFiles + sourceFiles, configuration: configuration)

  let conformers = RexcTestConformers()
  var problems: [RexcTestProblem] = []
  var wanted: [URL: String] = [:]
  for file in testFiles {
    let marks = sources.marks.filter { $0.file === file }
    if marks.isEmpty { continue }
    let client = RexcTestClient(file, marks: marks, sources: sources, conformers: conformers, problems: &problems)
    let folder = file.url.deletingLastPathComponent()
    let stem = file.url.deletingPathExtension().lastPathComponent
    let typescript = (options.isBeside ? folder : options.typescript)
      .appending(path: options.typescriptFile.replacing("{name}", with: "\(rexcTestFileName(rexcTestStem(file)))-commands"))
    for (url, text) in [
      (folder.appending(path: options.swiftFile.replacing("{name}", with: stem)), client.swiftFile(module: options.module)),
      (typescript, client.typescriptFile(module: options.module)),
    ] {
      if wanted.updateValue(text, forKey: url) != nil {
        problems.append(
          RexcTestProblem(place: file.url.path, message: "another file also generates \(url.lastPathComponent)", fix: "rename one of them"))
      }
      if let old = try? String(contentsOf: url, encoding: .utf8), !old.hasPrefix(header) {
        problems.append(
          RexcTestProblem(place: url.path, message: "a generated file would replace this one, which is not one", fix: "rename it, or \(file.name)"))
      }
    }
  }
  guard problems.isEmpty else {
    var seen: Set<String> = []
    fail(problems.map { "\($0.place): error: \($0.message)\n  fix: \($0.fix)" }.filter { seen.insert($0).inserted }.joined(separator: "\n"))
  }

  // The files of what is marked no more.
  let old = try files(in: options.tests) + files(in: options.typescript)
  let removed = Set(old).filter { url in
    ["swift", "ts"].contains(url.pathExtension) && wanted[url] == nil
      && (try? String(contentsOf: url, encoding: .utf8))?.hasPrefix(header) == true
  }
  let written = wanted.filter { (try? String(contentsOf: $0.key, encoding: .utf8)) != $0.value }
  let changed = (Array(removed) + written.keys).map(\.path).sorted()
  if options.check {
    guard changed.isEmpty else {
      fail("error: these files differ from what the tests' Swift declares:\n  \(changed.joined(separator: "\n  "))\n  fix: run this without `--check`, and commit the result")
    }
    return
  }
  for (url, text) in written {
    try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    try text.write(to: url, atomically: true, encoding: .utf8)
  }
  for url in removed { try FileManager.default.removeItem(at: url) }
  for path in changed { print(path) }
}

private func files(in folder: URL) throws -> [URL] {
  guard FileManager.default.fileExists(atPath: folder.path) else { return [] }
  let all = try FileManager.default.subpathsOfDirectory(atPath: folder.path)
  return all.filter { !$0.contains("node_modules/") && !$0.contains(".build/") }.sorted().map { folder.appending(path: $0) }
}

private func swiftFiles(in folder: URL, isTest: Bool) throws -> [RexcTestFile] {
  guard FileManager.default.fileExists(atPath: folder.path) else { throw RexcTestUsage(text: "there is no folder \(folder.path)") }
  return try files(in: folder.standardizedFileURL)
    .filter { $0.pathExtension == "swift" }
    .map { try RexcTestFile($0, isTest: isTest) }
}

/// The folder of the macOS SDK, which says what `canImport` finds.
private func sdk() -> String? {
  if let root = ProcessInfo.processInfo.environment["SDKROOT"] { return root }
  let process = Process()
  process.executableURL = URL(fileURLWithPath: "/usr/bin/xcrun")
  process.arguments = ["--sdk", "macosx", "--show-sdk-path"]
  let output = Pipe()
  process.standardOutput = output
  process.standardError = FileHandle.nullDevice
  guard (try? process.run()) != nil else { return nil }
  let path = String(decoding: output.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
  process.waitUntilExit()
  return path.isEmpty ? nil : path.trimmingCharacters(in: .whitespacesAndNewlines)
}

private func fail(_ text: String) -> Never {
  FileHandle.standardError.write(Data("\(text)\n".utf8))
  exit(1)
}
