@preconcurrency import Darwin
import Foundation

/// Answers the calls of one test in TypeScript, in their order, until the test ends (REXC.md, "Tests in TypeScript"). Requests
/// and answers are lines of JSON, over the Unix socket that `REXC_TEST_SOCKET` names. `rexc swift-tests` writes what calls it.
///
/// Each call runs on the main actor. Requests are read on a thread of their own, so the main actor is free while an `async`
/// call waits, and the program ends with its test even if a call never returns.
@MainActor public enum RexcTestServer {
  /// Whether a test in TypeScript started this program. An ordinary run of the test target skips what serves.
  public static var isAsked: Bool { getenv(variable) != nil }

  private static let variable = "REXC_TEST_SOCKET"

  public static func serve(_ answer: @MainActor (RexcTestCall) async throws -> Data) async {
    // A crash leaves nothing of what was printed before it in a buffer.
    setvbuf(stdout, nil, _IONBF, 0)
    guard let path = getenv(variable).map({ String(cString: $0) }) else {
      fatalError("only a test in TypeScript starts this")
    }
    let socket = connected(to: path)
    let objects = RexcTestObjects()
    for await line in lines(of: socket) {
      var reply: Data
      do {
        let request = try JSONDecoder().decode(RexcTestRequest.self, from: line)
        let call = RexcTestCall(command: request.command, arguments: request.arguments, objects: objects)
        let value = request.command == "$dispose" ? try call.dispose() : try await answer(call)
        reply = Data(#"{"answer":"#.utf8) + value
      } catch {
        reply = Data(#"{"error":"#.utf8) + encoded(error)
      }
      reply += Data("}\n".utf8)
      write(reply, to: socket)
    }
  }

  private static func connected(to path: String) -> Int32 {
    var address = sockaddr_un()
    address.sun_family = sa_family_t(AF_UNIX)
    let fits = path.withCString { strlcpy(&address.sun_path.0, $0, MemoryLayout.size(ofValue: address.sun_path)) }
    precondition(fits < MemoryLayout.size(ofValue: address.sun_path), "the socket's path is too long: \(path)")
    let socket = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
    let result = withUnsafePointer(to: &address) {
      $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
        connect(socket, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
      }
    }
    precondition(result == 0, "the test doesn't listen on \(path): \(String(cString: strerror(errno)))")
    var on: Int32 = 1
    setsockopt(socket, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
    return socket
  }

  private static func lines(of socket: Int32) -> AsyncStream<Data> {
    AsyncStream { lines in
      Thread.detachNewThread {
        var rest = Data()
        var chunk = [UInt8](repeating: 0, count: 65_536)
        while true {
          let count = read(socket, &chunk, chunk.count)
          if count < 0, errno == EINTR { continue }
          // The test has ended, and nothing of this program is of use to anybody else.
          guard count > 0 else { _exit(0) }
          rest.append(contentsOf: chunk[..<count])
          while let end = rest.firstIndex(of: UInt8(ascii: "\n")) {
            lines.yield(Data(rest[rest.startIndex..<end]))
            rest = Data(rest[(end + 1)...])
          }
        }
      }
    }
  }

  private static func write(_ data: Data, to socket: Int32) {
    data.withUnsafeBytes { bytes in
      var sent = 0
      while sent < bytes.count {
        let count = Darwin.write(socket, bytes.baseAddress! + sent, bytes.count - sent)
        if count < 0, errno == EINTR { continue }
        // The test may have ended without waiting for this.
        guard count > 0 else { return }
        sent += count
      }
    }
  }

  /// An error that is `Encodable` keeps its shape. Any other is the text it has for people.
  private static func encoded(_ error: any Error) -> Data {
    if let error = error as? any Encodable, let json = try? rexcTestJSON(error) { return json }
    let text = (error as? any LocalizedError)?.errorDescription ?? String(describing: error)
    return (try? JSONEncoder().encode(text)) ?? Data(#""an error without a text""#.utf8)
  }
}

/// What this end of the calls refuses.
struct RexcTestError: LocalizedError {
  let errorDescription: String?

  init(_ message: String) { errorDescription = message }
}

struct RexcTestRequest: Decodable {
  let command: String
  let arguments: RexcTestArguments
}

struct RexcTestArguments: Decodable {
  let values: KeyedDecodingContainer<RexcTestKey>

  init(from decoder: any Decoder) throws { values = try decoder.container(keyedBy: RexcTestKey.self) }
}

/// The name of an argument or a field.
public struct RexcTestKey: CodingKey, ExpressibleByStringLiteral {
  public let stringValue: String
  public var intValue: Int? { nil }

  public init(stringValue: String) { self.stringValue = stringValue }
  public init(stringLiteral value: String) { stringValue = value }
  public init?(intValue: Int) { nil }
}

/// A tuple whose values have names, as an object.
public struct RexcTestFields: Encodable {
  let fields: [(name: String, value: any Encodable)]

  public init(_ fields: [(String, any Encodable)]) { self.fields = fields.map { ($0.0, $0.1) } }

  public func encode(to encoder: any Encoder) throws {
    var values = encoder.container(keyedBy: RexcTestKey.self)
    for (name, value) in fields { try values.encode(value, forKey: RexcTestKey(stringValue: name)) }
  }
}

/// A tuple whose values have none, as an array.
public struct RexcTestList: Encodable {
  let list: [any Encodable]

  public init(_ list: [any Encodable]) { self.list = list }

  public func encode(to encoder: any Encoder) throws {
    var values = encoder.unkeyedContainer()
    for value in list { try values.encode(value) }
  }
}

/// The values that a test holds by a handle.
final class RexcTestObjects {
  var boxes: [Int: AnyObject] = [:]
  private var last = 0

  func add(_ box: AnyObject) -> Int {
    last += 1
    boxes[last] = box
    return last
  }
}

/// A value that a test holds, which a `mutating` member changes in place.
public final class RexcTestBox<Value> {
  public var value: Value

  init(_ value: Value) { self.value = value }
}

/// One call, for the generated code that answers it.
public struct RexcTestCall {
  public let command: String
  let arguments: RexcTestArguments
  let objects: RexcTestObjects

  // What these return is new or, if it is a handle's, used by one call at a time. So each is `sending`, and a member that isn't
  // on the main actor can have it.

  public func argument<Value: Decodable>(_ name: String, as type: Value.Type) throws -> sending Value {
    do {
      nonisolated(unsafe) let value = try arguments.values.decode(type, forKey: .init(stringValue: name))
      return value
    } catch {
      throw RexcTestError("`\(name)` of \(command) is not \(type): \(error)")
    }
  }

  /// An argument that may be null or left out.
  public func argument<Value: Decodable>(_ name: String, as type: Value?.Type) throws -> sending Value? {
    guard arguments.values.contains(.init(stringValue: name)),
      try !arguments.values.decodeNil(forKey: .init(stringValue: name))
    else { return nil }
    return try argument(name, as: Value.self)
  }

  /// The value behind a handle: the one that the call is made on, or the argument `name`.
  public func object<Value>(_ type: Value.Type, _ name: String = "$self") throws -> sending RexcTestBox<Value> {
    let id = try argument(name, as: Int.self)
    guard let box = objects.boxes[id] as? RexcTestBox<Value> else {
      throw RexcTestError("\(command) got a \(type) that was disposed")
    }
    nonisolated(unsafe) let found = box
    return found
  }

  public func answer(_ value: some Encodable) throws -> Data {
    do {
      return try rexcTestJSON(value)
    } catch let error as EncodingError {
      throw RexcTestError("JSON can't say what \(command) answers: \(error)")
    }
  }

  public func answer(_: Void) throws -> Data { Data("null".utf8) }

  /// Answers with a handle to `value`.
  public func answer<Value>(object value: Value) throws -> Data {
    try answer(objects.add(RexcTestBox(value)))
  }

  public func answer<Value>(object value: Value?) throws -> Data {
    guard let value else { return try answer(()) }
    return try answer(objects.add(RexcTestBox(value)))
  }

  public func unknown() -> any Error {
    RexcTestError("this program has no `\(command)`: build it again, or generate its clients again")
  }

  func dispose() throws -> Data {
    objects.boxes[try argument("$self", as: Int.self)] = nil
    return try answer(())
  }
}

/// `value` as JSON, unless it has an integer that a number in JavaScript doesn't hold exactly.
private func rexcTestJSON(_ value: some Encodable) throws -> Data {
  let json = try JSONEncoder().encode(value)
  var isText = false
  var isEscaped = false
  var number: [UInt8] = []
  for byte in json + [UInt8(ascii: "\n")] {
    if isText {
      if isEscaped {
        isEscaped = false
      } else if byte == UInt8(ascii: "\\") {
        isEscaped = true
      } else if byte == UInt8(ascii: "\"") {
        isText = false
      }
      continue
    }
    switch byte {
    case UInt8(ascii: "0")...UInt8(ascii: "9"), UInt8(ascii: "-"), UInt8(ascii: "."), UInt8(ascii: "e"), UInt8(ascii: "E"),
      UInt8(ascii: "+"):
      number.append(byte)
      continue
    case UInt8(ascii: "\""):
      isText = true
    default:
      break
    }
    // Swift writes a `Double` that is as large with an exponent.
    let text = String(decoding: number, as: UTF8.self)
    number.removeAll(keepingCapacity: true)
    let isInteger = text.contains(where: \.isNumber) && !text.contains(where: { ".eE".contains($0) })
    if isInteger, Int64(text).map({ $0.magnitude > 9_007_199_254_740_991 }) ?? true {
      throw RexcTestError("the answer has \(text), which JavaScript doesn't hold exactly")
    }
  }
  return json
}
