// The runtime of the Node half (spike/node-host). A library whose modules are built with RexcNodeAPI is
// itself a Node-API add-on: `require("libX.dylib")` (or the same file named `X.node`) runs
// `napi_register_module_v1` below, whose `module(className)` finds the function
// `@RexcModule` generated for that class (`rexc_node_<Class>_definition`, see RexcNodeMacros.swift in
// RexcMacrosCore) and builds the module's JavaScript object from it: one Node-API function per member,
// each converting its arguments by their static Swift types (Values.swift), calling the member, and
// converting the result. This is the design of Expo's `_decorateModule` over JSI.
//
// - async members return promises; the Swift task runs on the global executor, and its result is
//   converted on the JavaScript thread, which it reaches through one thread-safe function per
//   environment (a mailbox drained in batches);
// - a trailing `{ signal }` cancels: the promise rejects at once with the signal's reason, and the
//   task is cancelled;
// - events are subscribed in Rexc's `RexcEventDispatcher` while JavaScript has listeners; the payload is
//   decoded from Rexc's bytes by its static type on the sending thread and converted on the JavaScript
//   thread;
// - nothing keeps the event loop alive but pending calls and subscriptions.
//
// The JavaScript contract (descriptor, `init`, `unsubscribe`, `stats`) is the one `hosts/node/src/index.ts`
// uses for the table host, so the same TypeScript runtime and tests serve both.

import RexcCNodeAPI
import Foundation
import RexcCore
import Synchronization

// MARK: - What the generated code builds

/// A JavaScript value to make later, on the JavaScript thread, from a Swift value made on any thread.
public struct RexcNodeValue: Sendable {
  @usableFromInline let make: @Sendable (OpaquePointer) throws(RexcNodeError) -> OpaquePointer

  @inlinable
  public init<T: RexcNodeRepresentable & Sendable>(_ value: T) {
    make = { env throws(RexcNodeError) in try value._rexcNodeEncode(env) }
  }

  @usableFromInline
  init(make: @escaping @Sendable (OpaquePointer) throws(RexcNodeError) -> OpaquePointer) {
    self.make = make
  }

  public static let undefined = RexcNodeValue { env throws(RexcNodeError) in
    var value: OpaquePointer?
    napi_get_undefined(env, &value)
    return value!
  }
}

/// The body of an async member, once its arguments are converted.
public typealias RexcNodeOperation = @Sendable () async throws -> RexcNodeValue

/// The body of a `@MainActor` async member: its task starts on the main actor, with no hop through the global
/// executor first.
public typealias RexcNodeMainOperation = @MainActor @Sendable () async throws -> RexcNodeValue

/// How an async call's task starts.
enum RexcNodeStart {
  case global(RexcNodeOperation)
  case main(RexcNodeMainOperation)
}

/// A result that JavaScript can't represent (an Int beyond 2^53): the member's call fails with it, as in Expo.
public struct RexcNodeResultError: CodedError, Sendable {
  public let code: String
  public let description: String

  @inlinable
  public init(code: String, description: String) {
    self.code = code
    self.description = description
  }
}

/// The arguments of one call, for the generated code.
public struct RexcNodeArguments {
  public let env: OpaquePointer
  @usableFromInline let values: UnsafeBufferPointer<OpaquePointer?>
  @usableFromInline let member: StaticString

  @usableFromInline
  init(env: OpaquePointer, values: UnsafeBufferPointer<OpaquePointer?>, member: StaticString) {
    self.env = env
    self.values = values
    self.member = member
  }

  /// Argument `index` as a `T`; a missing one is `undefined`, which only an optional accepts.
  @inlinable
  public func decode<T: RexcNodeRepresentable>(_ index: Int, _ name: StaticString, _ type: T.Type) throws(RexcNodeError) -> T {
    let value: OpaquePointer
    if index < values.count, let given = values[index] {
      value = given
    } else {
      var undefined: OpaquePointer?
      napi_get_undefined(env, &undefined)
      value = undefined!
    }
    do {
      return try T._rexcNodeDecode(value, env)
    } catch {
      throw error.at("argument '\(name)' of \(member)")
    }
  }

  /// The result of a synchronous member or getter.
  @inlinable
  public func encode<T: RexcNodeRepresentable>(_ value: T) throws -> OpaquePointer {
    do {
      return try value._rexcNodeEncode(env)
    } catch {
      if error.kind == .pending { throw error }
      throw RexcNodeResultError(code: error.code, description: error.message)
    }
  }

  /// The result of a member that returns nothing.
  @inlinable
  public var undefined: OpaquePointer {
    var value: OpaquePointer?
    napi_get_undefined(env, &value)
    return value!
  }
}

/// One `@Rexc` member: its JavaScript name, how many arguments it takes, and its generated body.
public struct RexcNodeMember: Sendable {
  public typealias Body = @Sendable (borrowing RexcNodeArguments) throws -> OpaquePointer
  public typealias AsyncBody = @Sendable (borrowing RexcNodeArguments) throws -> RexcNodeOperation
  public typealias MainAsyncBody = @Sendable (borrowing RexcNodeArguments) throws -> RexcNodeMainOperation

  enum Kind: Sendable {
    case function(Body)
    case getter(Body)
    case async(AsyncBody)
    case asyncOnMain(MainAsyncBody)
  }

  let name: StaticString
  let required: Int
  let parameters: Int
  let kind: Kind

  public static func function(_ name: StaticString, required: Int, parameters: Int, _ body: @escaping Body) -> RexcNodeMember {
    RexcNodeMember(name: name, required: required, parameters: parameters, kind: .function(body))
  }

  public static func getter(_ name: StaticString, _ body: @escaping Body) -> RexcNodeMember {
    RexcNodeMember(name: name, required: 0, parameters: 0, kind: .getter(body))
  }

  public static func async(_ name: StaticString, required: Int, parameters: Int, _ body: @escaping AsyncBody) -> RexcNodeMember {
    RexcNodeMember(name: name, required: required, parameters: parameters, kind: .async(body))
  }

  /// An async member isolated to the main actor: its task starts there (see `callAsync`).
  public static func asyncOnMain(_ name: StaticString, required: Int, parameters: Int, _ body: @escaping MainAsyncBody) -> RexcNodeMember {
    RexcNodeMember(name: name, required: required, parameters: parameters, kind: .asyncOnMain(body))
  }
}

/// One `@Event`: its name, and how its payload goes from Rexc's bytes to a JavaScript value.
public struct RexcNodeEvent: Sendable {
  let name: String
  /// Runs on the sending thread. nil when the bytes don't decode (reported in JavaScript).
  let payload: (@Sendable (UnsafePointer<UInt8>?, Int) -> Result<RexcNodeValue, RexcDecodeError>)?

  public static func payload<T: RexcDecodable & RexcNodeRepresentable & Sendable>(_ name: String, _ type: T.Type) -> RexcNodeEvent {
    RexcNodeEvent(name: name) { pointer, count in
      var reader = RexcReader(UnsafeRawPointer(pointer), count)
      do throws(RexcDecodeError) {
        return .success(RexcNodeValue(try T(rexcFrom: &reader)))
      } catch {
        return .failure(error)
      }
    }
  }

  public static func bare(_ name: String) -> RexcNodeEvent {
    RexcNodeEvent(name: name, payload: nil)
  }
}

/// A module's Node half: made once per process by the generated `rexc_node_<Class>_definition`.
public final class RexcNodeDefinition: Sendable {
  let name: String
  let className: String
  let fingerprints: [[String]]
  let dispatcher: RexcEventDispatcher
  let events: [RexcNodeEvent]
  let members: [MemberBox]

  public init(
    name: String, className: String, vtable: RexcVTable, dispatcher: RexcEventDispatcher,
    events: [RexcNodeEvent], members: [RexcNodeMember]
  ) {
    self.name = name
    self.className = className
    self.fingerprints = vtable.members.map { member in
      let hex = String(member.fingerprint, radix: 16)
      return [member.name, String(member.kind), String(repeating: "0", count: 16 - hex.count) + hex]
    }
    self.dispatcher = dispatcher
    self.events = events
    self.members = members.map { MemberBox($0, module: name) }
  }

  private static let made = Mutex<[ObjectIdentifier: RexcNodeDefinition]>([:])

  /// The definition of `type`, made on first use with its one instance (`RexcRegistry`), and kept for
  /// the life of the process, as the functions that point at it are.
  public static func of<M: RexcModule>(_ type: M.Type, _ make: (M) -> RexcNodeDefinition) -> UnsafeRawPointer {
    if let existing = made.withLock({ $0[ObjectIdentifier(type)] }) {
      return UnsafeRawPointer(Unmanaged.passUnretained(existing).toOpaque())
    }
    let module = _rexcSelf(_rexcInstancePointer(type), as: type)
    let definition = make(module)
    let kept = made.withLock { made in
      if let existing = made[ObjectIdentifier(type)] { return existing }
      made[ObjectIdentifier(type)] = definition
      return definition
    }
    return UnsafeRawPointer(Unmanaged.passUnretained(kept).toOpaque())
  }
}

final class MemberBox: Sendable {
  let member: RexcNodeMember
  let module: String
  let label: String

  init(_ member: RexcNodeMember, module: String) {
    self.member = member
    self.module = module
    self.label = member.name.description
  }
}

// MARK: - Mailbox

struct Failure: Sendable {
  let code: String
  let message: String

  init(code: String, message: String) {
    self.code = code
    self.message = message
  }

  /// A thrown Swift error as Expo shows it: an `Exception` or any `CodedError` keeps its code.
  init(_ error: any Error) {
    if let coded = error as? any CodedError {
      self.init(code: coded.code, message: (coded as? Exception)?.message ?? coded.description)
    } else if error is CancellationError {
      self.init(code: "ERR_CANCELLED", message: "The task was cancelled")
    } else if let decode = error as? RexcDecodeError {
      self.init(code: "ERR_REXC_DECODE", message: decode.description)
    } else {
      self.init(code: "ERR_UNKNOWN", message: String(describing: error))
    }
  }
}

enum Message: Sendable {
  case complete(call: UInt64, Result<RexcNodeValue, FailureBox>)
  case event(subscription: UInt64, payload: Result<RexcNodeValue, RexcDecodeError>?)
}

struct FailureBox: Error, Sendable {
  let failure: Failure
}

/// The queue of one environment. Any thread posts; the JavaScript thread drains the whole queue in one
/// thread-safe-function call, so a burst of events costs one wake-up.
final class Mailbox: @unchecked Sendable {
  struct State {
    var queue: [Message] = []
    var scheduled = false
    var closed = false
  }

  let state = Mutex(State())
  /// Set once, before the mailbox is shared.
  nonisolated(unsafe) var function: napi_threadsafe_function?

  func post(_ message: Message) {
    state.withLock { state in
      if state.closed { return }
      state.queue.append(message)
      if !state.scheduled {
        state.scheduled = true
        napi_call_threadsafe_function(function, nil, napi_tsfn_nonblocking)
      }
    }
  }
}

/// Event subscriptions by id: Rexc's context for a callback is the id, never a pointer, so a delivery that
/// races an unsubscription finds nothing and does nothing.
private struct Sink {
  let mailbox: Mailbox
  let event: RexcNodeEvent
}

private let sinks = Mutex<[UInt64: Sink]>([:])
private let nextSubscription = Atomic<UInt64>(1)

private let onEvent: rexc_event_fn = { context, pointer, length in
  let id = UInt64(UInt(bitPattern: context))
  guard let sink = sinks.withLock({ $0[id] }) else { return }
  sink.mailbox.post(.event(subscription: id, payload: sink.event.payload?(pointer, length)))
}

// MARK: - Host (one per JavaScript environment)

struct Pending {
  /// nil once JavaScript aborted the call.
  var deferred: napi_deferred?
  let task: Task<Void, Never>
  let member: MemberBox
  var abortCleanup: napi_ref?
}

struct Subscription {
  let definition: RexcNodeDefinition
  var token: UInt64
  let target: napi_ref
  let name: String
}

final class Host {
  let mailbox = Mailbox()
  var alive = 0
  var nextCall: UInt64 = 0
  var pending: [UInt64: Pending] = [:]
  var subscriptions: [UInt64: Subscription] = [:]
  var descriptors: [String: napi_ref] = [:]
  var recordFactories: [ObjectIdentifier: napi_ref] = [:]
  var dispatch: napi_ref?
  var onAbort: napi_ref?
  var closed = false
  var callsCompleted: UInt64 = 0
  var eventsDelivered: UInt64 = 0

  func retain(_ env: OpaquePointer) {
    alive += 1
    if alive == 1 { napi_ref_threadsafe_function(env, mailbox.function) }
  }

  func release(_ env: OpaquePointer) {
    alive -= 1
    if alive == 0 { napi_unref_threadsafe_function(env, mailbox.function) }
  }
}

@inline(__always)
private func host(_ env: OpaquePointer) -> Host {
  var data: UnsafeMutableRawPointer?
  napi_get_instance_data(env, &data)
  return Unmanaged<Host>.fromOpaque(data!).takeUnretainedValue()
}

/// Returns (and caches per env) a JS literal factory `(function(a0,a1,...){return {"f0":a0,"f1":a1,...};})` for a
/// `@RexcRecord` type so record encoding makes one `napi_call_function` instead of N `napi_set_named_property` calls.
@usableFromInline
func _rexcNodeRecordFactory(_ env: OpaquePointer, _ id: ObjectIdentifier, _ fields: StaticString) throws(RexcNodeError) -> OpaquePointer {
  let h = host(env)
  if let ref = h.recordFactories[id] {
    return try dereference(env, ref)
  }
  let names = fields.description.split(separator: ",")
  let params = names.indices.map { "a\($0)" }.joined(separator: ",")
  let pairs = names.enumerated().map { idx, name in "\"\(name)\":a\(idx)" }.joined(separator: ",")
  let source = "(function(\(params)){return {\(pairs)};})"
  var script: OpaquePointer?
  let status = source.withCString { cstr in
    napi_create_string_utf8(env, cstr, source.utf8.count, &script)
  }
  try made(env, status)
  var fn: OpaquePointer?
  try made(env, napi_run_script(env, script, &fn))
  h.recordFactories[id] = try reference(env, fn!)
  return fn!
}

// MARK: - JavaScript helpers

private func string(_ env: OpaquePointer, _ text: String) throws(RexcNodeError) -> OpaquePointer {
  try text._rexcNodeEncode(env)
}

private func newObject(_ env: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
  var value: OpaquePointer?
  try made(env, napi_create_object(env, &value))
  return value!
}

private func set(_ env: OpaquePointer, _ object: OpaquePointer, _ name: String, _ value: OpaquePointer) throws(RexcNodeError) {
  try made(env, napi_set_named_property(env, object, name, value))
}

private func get(_ env: OpaquePointer, _ object: OpaquePointer, _ name: String) throws(RexcNodeError) -> OpaquePointer {
  var value: OpaquePointer?
  try made(env, napi_get_named_property(env, object, name, &value))
  return value!
}

private func undefinedValue(_ env: OpaquePointer) -> OpaquePointer {
  var value: OpaquePointer?
  napi_get_undefined(env, &value)
  return value!
}

private func reference(_ env: OpaquePointer, _ value: OpaquePointer) throws(RexcNodeError) -> napi_ref {
  var ref: napi_ref?
  try made(env, napi_create_reference(env, value, 1, &ref))
  return ref!
}

private func dereference(_ env: OpaquePointer, _ ref: napi_ref) throws(RexcNodeError) -> OpaquePointer {
  var value: OpaquePointer?
  try made(env, napi_get_reference_value(env, ref, &value))
  return value!
}

private func function(_ env: OpaquePointer, _ name: String, _ callback: napi_callback, _ data: UnsafeMutableRawPointer?) throws(RexcNodeError) -> OpaquePointer {
  var value: OpaquePointer?
  try made(env, napi_create_function(env, name, name.utf8.count, callback, data, &value))
  return value!
}

private func takeException(_ env: OpaquePointer) -> OpaquePointer {
  var value: OpaquePointer?
  napi_get_and_clear_last_exception(env, &value)
  return value ?? undefinedValue(env)
}

/// A JavaScript error with Expo's `code`: Error, TypeError or RangeError.
private func makeError(_ env: OpaquePointer, _ kind: RexcNodeError.Kind?, code: String, message: String) -> OpaquePointer {
  var codeValue: OpaquePointer?
  var messageValue: OpaquePointer?
  var error: OpaquePointer?
  _ = code.withCString { napi_create_string_utf8(env, $0, code.utf8.count, &codeValue) }
  _ = message.withCString { napi_create_string_utf8(env, $0, message.utf8.count, &messageValue) }
  switch kind {
  case .type: napi_create_type_error(env, codeValue, messageValue, &error)
  case .range: napi_create_range_error(env, codeValue, messageValue, &error)
  default: napi_create_error(env, codeValue, messageValue, &error)
  }
  return error!
}

/// What a thrown Swift error becomes in JavaScript: a conversion error as itself, any other error as
/// the member's failure, worded as Expo words it.
private func javaScriptError(_ env: OpaquePointer, _ box: MemberBox, _ error: any Error) -> OpaquePointer? {
  if let conversion = error as? RexcNodeError {
    if conversion.kind == .pending { return nil }
    return makeError(env, conversion.kind, code: conversion.code, message: conversion.description)
  }
  let failure = Failure(error)
  let prefix: String
  if case .getter = box.member.kind {
    prefix = "Getting the '\(box.label)' property has failed"
  } else {
    prefix = "Calling the '\(box.label)' function has failed"
  }
  return makeError(env, nil, code: failure.code, message: "\(prefix)\n→ Caused by: \(failure.message)")
}

// MARK: - Calls

private let maxInlineArguments = 16

/// The arguments of a call, in a stack buffer.
@inline(__always)
private func withArguments<R>(
  _ env: OpaquePointer, _ info: napi_callback_info?,
  _ body: (UnsafeBufferPointer<OpaquePointer?>, UnsafeMutableRawPointer?) -> R
) -> R {
  withUnsafeTemporaryAllocation(of: OpaquePointer?.self, capacity: maxInlineArguments) { slots in
    var count = maxInlineArguments
    var data: UnsafeMutableRawPointer?
    napi_get_cb_info(env, info, &count, slots.baseAddress, nil, &data)
    if count <= maxInlineArguments {
      return body(UnsafeBufferPointer(rebasing: slots[..<count]), data)
    }
    var all = [OpaquePointer?](repeating: nil, count: count)
    napi_get_cb_info(env, info, &count, &all, nil, nil)
    return all.withUnsafeBufferPointer { body($0, data) }
  }
}

private func arityError(_ member: RexcNodeMember, _ count: Int) -> RexcNodeError? {
  guard count < member.required || count > member.parameters else { return nil }
  let expected = member.required == member.parameters ? "\(member.required)" : "\(member.required)-\(member.parameters)"
  var error = RexcNodeError(.type, code: "ERR_INVALID_ARGS_NUMBER", "Received \(count) arguments, but \(expected) was expected (\(member.name))")
  error.path = []
  return error
}

/// Specialized getter callback: zero arguments, no stack buffer allocation, no `kind` switch.
private let callGetter: napi_callback = { env, info in
  guard let env else { return nil }
  var count = 0
  var data: UnsafeMutableRawPointer?
  napi_get_cb_info(env, info, &count, nil, nil, &data)
  let box = Unmanaged<MemberBox>.fromOpaque(data!).takeUnretainedValue()
  guard case .getter(let body) = box.member.kind else { return nil }
  do {
    return try body(RexcNodeArguments(env: env, values: UnsafeBufferPointer(start: nil, count: 0), member: box.member.name))
  } catch {
    if let value = javaScriptError(env, box, error) { napi_throw(env, value) }
    return nil
  }
}

/// Specialized fast sync function callback for functions with <= 4 parameters: uses a 5-slot stack tuple
/// instead of a 16-slot temporary allocation, and checks arity inline.
private let callFunctionSmall: napi_callback = { env, info in
  guard let env else { return nil }
  var slots: (OpaquePointer?, OpaquePointer?, OpaquePointer?, OpaquePointer?, OpaquePointer?) = (nil, nil, nil, nil, nil)
  var count = 5
  var data: UnsafeMutableRawPointer?
  let result: OpaquePointer? = withUnsafeMutablePointer(to: &slots) { ptr in
    ptr.withMemoryRebound(to: OpaquePointer?.self, capacity: 5) { buf in
      napi_get_cb_info(env, info, &count, buf, nil, &data)
      let box = Unmanaged<MemberBox>.fromOpaque(data!).takeUnretainedValue()
      let member = box.member
      if _slowPath(count < member.required || count > member.parameters) {
        if let error = arityError(member, count) {
          napi_throw_type_error(env, error.code, error.message)
        }
        return nil
      }
      guard case .function(let body) = member.kind else { return nil }
      do {
        return try body(RexcNodeArguments(env: env, values: UnsafeBufferPointer(start: buf, count: count), member: member.name))
      } catch {
        if let value = javaScriptError(env, box, error) { napi_throw(env, value) }
        return nil
      }
    }
  }
  return result
}

private let callMember: napi_callback = { env, info in
  guard let env else { return nil }
  return withArguments(env, info) { values, data -> OpaquePointer? in
    let box = Unmanaged<MemberBox>.fromOpaque(data!).takeUnretainedValue()
    switch box.member.kind {
    case .function(let body):
      if _slowPath(values.count < box.member.required || values.count > box.member.parameters),
        let error = arityError(box.member, values.count)
      {
        napi_throw_type_error(env, error.code, error.message)
        return nil
      }
      do {
        return try body(RexcNodeArguments(env: env, values: values, member: box.member.name))
      } catch {
        if let value = javaScriptError(env, box, error) { napi_throw(env, value) }
        return nil
      }
    case .getter(let body):
      do {
        return try body(RexcNodeArguments(env: env, values: values, member: box.member.name))
      } catch {
        if let value = javaScriptError(env, box, error) { napi_throw(env, value) }
        return nil
      }
    case .async(let body):
      do throws(RexcNodeError) {
        return try callAsync(env, box, { .global(try body($0)) }, values)
      } catch {
        return nil
      }
    case .asyncOnMain(let body):
      do throws(RexcNodeError) {
        return try callAsync(env, box, { .main(try body($0)) }, values)
      } catch {
        return nil
      }
    }
  }
}

/// Runs an async member's body to its result, as the call's completion reports it.
private func settle(_ operation: RexcNodeOperation) async -> Result<RexcNodeValue, FailureBox> {
  do {
    let value = try await operation()
    try Task.checkCancellation()
    return .success(value)
  } catch {
    return .failure(FailureBox(failure: Failure(error)))
  }
}

@MainActor
private func settleOnMain(_ operation: RexcNodeMainOperation) async -> Result<RexcNodeValue, FailureBox> {
  do {
    let value = try await operation()
    try Task.checkCancellation()
    return .success(value)
  } catch {
    return .failure(FailureBox(failure: Failure(error)))
  }
}

private func callAsync(
  _ env: OpaquePointer, _ box: MemberBox, _ body: (borrowing RexcNodeArguments) throws -> RexcNodeStart, _ values: UnsafeBufferPointer<OpaquePointer?>
) throws(RexcNodeError) -> OpaquePointer {
  let host = host(env)
  let member = box.member
  var deferred: napi_deferred?
  var promise: OpaquePointer?
  try made(env, napi_create_promise(env, &deferred, &promise))
  func reject(_ value: OpaquePointer?) throws(RexcNodeError) -> OpaquePointer {
    try made(env, napi_reject_deferred(env, deferred, value ?? takeException(env)))
    return promise!
  }
  // Argument errors reject the promise rather than throw, as a promise-returning function should.
  if values.count < member.required || values.count > member.parameters + 1, let error = arityError(member, values.count) {
    return try reject(makeError(env, .type, code: error.code, message: error.message))
  }
  // A trailing `{ signal }` after the declared parameters.
  var signal: OpaquePointer?
  if values.count == member.parameters + 1, let options = values[member.parameters] {
    let kind = typeOf(env, options)
    if kind == napi_object {
      let value = try get(env, options, "signal")
      let valueKind = typeOf(env, value)
      if valueKind != napi_undefined, valueKind != napi_null {
        signal = value
        var aborted = false
        napi_get_value_bool(env, try get(env, value, "aborted"), &aborted)
        if aborted { return try reject(try get(env, value, "reason")) }
      }
    } else if kind != napi_undefined {
      return try reject(makeError(env, .type, code: "ERR_ARGUMENT_CAST", message: "rexc-node: the options of \(member.name) must be an object like { signal }"))
    }
  }
  let start: RexcNodeStart
  do {
    let arguments = UnsafeBufferPointer(rebasing: values[..<min(values.count, member.parameters)])
    start = try body(RexcNodeArguments(env: env, values: arguments, member: member.name))
  } catch {
    return try reject(javaScriptError(env, box, error))
  }
  /// Used to capture an inline synchronous result when `Task.immediate` finishes on the JS thread before returning.
  final class InlineCapture: @unchecked Sendable {
    var ready = false
    var result: Result<RexcNodeValue, FailureBox>?
  }
  struct ThreadRef: @unchecked Sendable {
    let raw: pthread_t
  }
  host.nextCall += 1
  let call = host.nextCall
  let mailbox = host.mailbox
  let task: Task<Void, Never>
  if #available(macOS 26, iOS 26, *) {
    let capture = InlineCapture()
    let caller = ThreadRef(raw: pthread_self())
    switch start {
    case .global(let operation):
      task = Task.immediate {
        let settled = await settle(operation)
        if pthread_equal(pthread_self(), caller.raw) != 0 && !capture.ready {
          capture.result = settled
          capture.ready = true
        } else {
          mailbox.post(.complete(call: call, settled))
        }
      }
    case .main(let operation):
      task = Task.immediate { @MainActor in
        let settled = await settleOnMain(operation)
        if pthread_equal(pthread_self(), caller.raw) != 0 && !capture.ready {
          capture.result = settled
          capture.ready = true
        } else {
          mailbox.post(.complete(call: call, settled))
        }
      }
    }
    if capture.ready, let settled = capture.result {
      host.callsCompleted += 1
      switch settled {
      case .success(let value):
        do throws(RexcNodeError) {
          try made(env, napi_resolve_deferred(env, deferred, try value.make(env)))
        } catch {
          let rejection = error.kind == .pending ? takeException(env) : makeError(env, nil, code: error.code, message: error.message)
          try made(env, napi_reject_deferred(env, deferred, rejection))
        }
      case .failure(let errBox):
        try made(env, napi_reject_deferred(env, deferred, makeError(env, nil, code: errBox.failure.code, message: errBox.failure.message)))
      }
      return promise!
    }
    // Task suspended; mark ready so any later completion on the JS thread goes through mailbox.
    capture.ready = true
  } else {
    switch start {
    case .global(let operation):
      task = Task {
        mailbox.post(.complete(call: call, await settle(operation)))
      }
    case .main(let operation):
      task = Task { @MainActor in
        mailbox.post(.complete(call: call, await settleOnMain(operation)))
      }
    }
  }
  host.pending[call] = Pending(deferred: deferred, task: task, member: box, abortCleanup: nil)
  host.retain(env)
  if let signal {
    let cancel = try function(env, "cancel", cancelCall, UnsafeMutableRawPointer(bitPattern: UInt(call)))
    var cleanup: OpaquePointer?
    var arguments: [OpaquePointer?] = [signal, cancel]
    try made(env, napi_call_function(env, undefinedValue(env), try dereference(env, host.onAbort!), 2, &arguments, &cleanup))
    host.pending[call]?.abortCleanup = try reference(env, cleanup!)
  }
  return promise!
}

/// The abort listener of one call: rejects at once with the signal's reason, then cancels the task,
/// whose completion only releases the call.
private let cancelCall: napi_callback = { env, info in
  guard let env else { return nil }
  withArguments(env, info) { values, data in
    let call = UInt64(UInt(bitPattern: data))
    let host = host(env)
    guard let pending = host.pending[call], let deferred = pending.deferred else { return }
    host.pending[call]?.deferred = nil
    pending.task.cancel()
    napi_reject_deferred(env, deferred, values.first.flatMap { $0 } ?? undefinedValue(env))
    host.release(env)
  }
  return nil
}

// MARK: - Draining

private let drain: napi_threadsafe_function_call_js = { env, _, context, _ in
  guard let env else { return }
  let host = Unmanaged<Host>.fromOpaque(context!).takeUnretainedValue()
  let messages = host.mailbox.state.withLock { state in
    state.scheduled = false
    let queue = state.queue
    state.queue = []
    return queue
  }
  guard !messages.isEmpty else { return }
  // One handle scope per drained batch (or chunked every 256 messages to bound local handle pressure) avoids
  // opening/closing a scope on every single event or async completion.
  let undef = undefinedValue(env)
  var index = 0
  let total = messages.count
  while index < total {
    let end = min(index + 256, total)
    var scope: napi_handle_scope?
    napi_open_handle_scope(env, &scope)
    let dispatchFn = host.dispatch.flatMap { try? dereference(env, $0) }
    while index < end {
      switch messages[index] {
      case let .complete(call, result): try? complete(env, host, call, result, undef: undef)
      case let .event(subscription, payload): try? deliver(env, host, subscription, payload, dispatchFn: dispatchFn, undef: undef)
      }
      var pending = false
      napi_is_exception_pending(env, &pending)
      if pending { napi_fatal_exception(env, takeException(env)) }
      index += 1
    }
    napi_close_handle_scope(env, scope)
  }
}

private func complete(_ env: OpaquePointer, _ host: Host, _ call: UInt64, _ result: Result<RexcNodeValue, FailureBox>, undef: OpaquePointer) throws(RexcNodeError) {
  guard let pending = host.pending.removeValue(forKey: call) else { return }
  if let cleanup = pending.abortCleanup {
    var ignored: OpaquePointer?
    if let function = try? dereference(env, cleanup) {
      napi_call_function(env, undef, function, 0, nil, &ignored)
    }
    napi_delete_reference(env, cleanup)
  }
  guard let deferred = pending.deferred else { return }
  host.release(env)
  host.callsCompleted += 1
  switch result {
  case .success(let value):
    do throws(RexcNodeError) {
      try made(env, napi_resolve_deferred(env, deferred, try value.make(env)))
    } catch {
      let rejection = error.kind == .pending ? takeException(env) : makeError(env, nil, code: error.code, message: error.message)
      try made(env, napi_reject_deferred(env, deferred, rejection))
    }
  case .failure(let box):
    try made(env, napi_reject_deferred(env, deferred, makeError(env, nil, code: box.failure.code, message: box.failure.message)))
  }
}

private func deliver(
  _ env: OpaquePointer, _ host: Host, _ id: UInt64, _ payload: Result<RexcNodeValue, RexcDecodeError>?,
  dispatchFn: OpaquePointer?, undef: OpaquePointer
) throws(RexcNodeError) {
  guard let subscription = host.subscriptions[id], let dispatchFn else { return }
  let target = try dereference(env, subscription.target)
  let nameVal = try string(env, subscription.name)
  var ignored: OpaquePointer?
  switch payload {
  case .none:
    var args: (OpaquePointer?, OpaquePointer?) = (target, nameVal)
    host.eventsDelivered += 1
    let status = withUnsafePointer(to: &args) { ptr in
      ptr.withMemoryRebound(to: OpaquePointer?.self, capacity: 2) {
        napi_call_function(env, undef, dispatchFn, 2, $0, &ignored)
      }
    }
    try made(env, status)
  case .success(let value)?:
    let encoded = try value.make(env)
    var args: (OpaquePointer?, OpaquePointer?, OpaquePointer?) = (target, nameVal, encoded)
    host.eventsDelivered += 1
    let status = withUnsafePointer(to: &args) { ptr in
      ptr.withMemoryRebound(to: OpaquePointer?.self, capacity: 3) {
        napi_call_function(env, undef, dispatchFn, 3, $0, &ignored)
      }
    }
    try made(env, status)
  case .failure(let error)?:
    napi_throw(env, makeError(env, nil, code: "ERR_REXC_DECODE", message: "rexc-node: event \(subscription.definition.name).\(subscription.name): \(error)"))
    throw .pending
  }
}

/// Runs before the thread-safe function is finalized (cleanup hooks run in reverse order, and this one is
/// added after it): no Swift thread touches the function after this.
private let cleanup: @convention(c) (UnsafeMutableRawPointer?) -> Void = { argument in
  let host = Unmanaged<Host>.fromOpaque(argument!).takeUnretainedValue()
  host.closed = true
  host.mailbox.state.withLock { $0.closed = true }
  for (id, subscription) in host.subscriptions {
    _ = sinks.withLock { $0.removeValue(forKey: id) }
    subscription.definition.dispatcher.unsubscribe(token: subscription.token)
  }
  host.subscriptions = [:]
  host.recordFactories = [:]
  host.descriptors = [:]
  for (_, pending) in host.pending { pending.task.cancel() }
  host.pending = [:]
}

// MARK: - Events

/// `subscribe(eventName, target)`: subscribes in Rexc (which runs `didStartListening` on its count's 0 → 1)
/// and returns the subscription id, or -1 for a name the module doesn't declare.
private let subscribe: napi_callback = { env, info in
  guard let env else { return nil }
  return withArguments(env, info) { values, data -> OpaquePointer? in
    let definition = Unmanaged<RexcNodeDefinition>.fromOpaque(data!).takeUnretainedValue()
    do throws(RexcNodeError) {
      guard values.count >= 2 else { throw RexcNodeError(.type, code: "ERR_INVALID_ARGS_NUMBER", "subscribe(eventName, target)") }
      let name = try String._rexcNodeDecode(values[0]!, env)
      guard let event = definition.events.first(where: { $0.name == name }) else { return try (-1.0)._rexcNodeEncode(env) }
      let host = host(env)
      if host.closed { throw RexcNodeError(.type, code: "ERR_REXC_CLOSED", "the environment is shutting down") }
      let id = nextSubscription.add(1, ordering: .relaxed).oldValue
      sinks.withLock { $0[id] = Sink(mailbox: host.mailbox, event: event) }
      host.subscriptions[id] = Subscription(
        definition: definition,
        token: 0,
        target: try reference(env, values[1]!),
        name: name
      )
      host.retain(env)
      let token = definition.dispatcher.subscribe(event: name, context: UnsafeMutableRawPointer(bitPattern: UInt(id)), callback: onEvent, drop: nil)
      host.subscriptions[id]?.token = token
      return try Double(id)._rexcNodeEncode(env)
    } catch {
      if error.kind != .pending { napi_throw(env, makeError(env, error.kind, code: error.code, message: error.description)) }
      return nil
    }
  }
}

/// `unsubscribe(id)`: Rexc runs `didStopListening` on its count's 1 → 0.
private let unsubscribe: napi_callback = { env, info in
  guard let env else { return nil }
  withArguments(env, info) { values, _ in
    var number = 0.0
    guard let first = values.first, napi_get_value_double(env, first, &number) == napi_ok else { return }
    let id = UInt64(number)
    let host = host(env)
    guard let subscription = host.subscriptions.removeValue(forKey: id) else { return }
    _ = sinks.withLock { $0.removeValue(forKey: id) }
    subscription.definition.dispatcher.unsubscribe(token: subscription.token)
    napi_delete_reference(env, subscription.target)
    host.release(env)
  }
  return nil
}

// MARK: - Exports

/// `init(dispatch, onAbort)`: the TypeScript runtime's event dispatcher and abort helper.
private let initialize: napi_callback = { env, info in
  guard let env else { return nil }
  withArguments(env, info) { values, _ in
    guard values.count >= 2 else {
      napi_throw_type_error(env, "ERR_INVALID_ARGS_NUMBER", "init(dispatch, onAbort)")
      return
    }
    let host = host(env)
    if let dispatch = host.dispatch { napi_delete_reference(env, dispatch) }
    if let onAbort = host.onAbort { napi_delete_reference(env, onAbort) }
    host.dispatch = try? reference(env, values[0]!)
    host.onAbort = try? reference(env, values[1]!)
  }
  return nil
}

/// This image, for finding the generated definitions in it and not in another Rexc library.
nonisolated(unsafe) private let ownImage: UnsafeMutableRawPointer? = {
  var info = Dl_info()
  guard dladdr(#dsohandle, &info) != 0, let path = info.dli_fname else { return nil }
  return dlopen(path, RTLD_NOW | RTLD_NOLOAD)
}()

/// `module(className)`: the descriptor of a module of this library, `{ name, className,
/// object, events, subscribe, fingerprints }`; the same one on every call.
private let moduleExport: napi_callback = { env, info in
  guard let env else { return nil }
  return withArguments(env, info) { values, _ -> OpaquePointer? in
    do throws(RexcNodeError) {
      guard values.count >= 1 else { throw RexcNodeError(.type, code: "ERR_INVALID_ARGS_NUMBER", "module(className)") }
      let className = try String._rexcNodeDecode(values[0]!, env)
      let host = host(env)
      guard let symbol = dlsym(ownImage, "rexc_node_\(className)_definition") else {
        throw RexcNodeError(.type, code: "ERR_REXC_NO_MODULE", "this library has no Rexc module class \(className) with a Node half (rexc_node_\(className)_definition)")
      }
      let make = unsafeBitCast(symbol, to: (@convention(c) () -> UnsafeRawPointer).self)
      let definition = Unmanaged<RexcNodeDefinition>.fromOpaque(make()).takeUnretainedValue()
      if let cached = host.descriptors[className] { return try dereference(env, cached) }
      let descriptor = try newObject(env)
      try set(env, descriptor, "name", try string(env, definition.name))
      try set(env, descriptor, "className", try string(env, definition.className))
      try set(env, descriptor, "fingerprints", try definition.fingerprints._rexcNodeEncode(env))
      try set(env, descriptor, "object", try moduleObject(env, definition))
      try set(env, descriptor, "events", try definition.events.map(\.name)._rexcNodeEncode(env))
      try set(env, descriptor, "subscribe", try function(env, "subscribe", subscribe, Unmanaged.passUnretained(definition).toOpaque()))
      host.descriptors[className] = try reference(env, descriptor)
      return descriptor
    } catch {
      if error.kind != .pending {
        napi_throw(env, makeError(env, nil, code: error.code, message: error.description))
      }
      return nil
    }
  }
}

private func moduleObject(_ env: OpaquePointer, _ definition: RexcNodeDefinition) throws(RexcNodeError) -> OpaquePointer {
  let object = try newObject(env)
  // The names live as long as the definition, which lives as long as the process.
  let descriptors = definition.members.map { box in
    let method: napi_callback?
    let getter: napi_callback?
    switch box.member.kind {
    case .getter:
      method = nil
      getter = callGetter
    case .function where box.member.parameters <= 4:
      method = callFunctionSmall
      getter = nil
    default:
      method = callMember
      getter = nil
    }
    return napi_property_descriptor(
      utf8name: UnsafeRawPointer(box.member.name.utf8Start).assumingMemoryBound(to: CChar.self), name: nil,
      method: method, getter: getter, setter: nil,
      value: nil, attributes: napi_enumerable, data: Unmanaged.passUnretained(box).toOpaque())
  }
  try made(env, napi_define_properties(env, object, descriptors.count, descriptors))
  return object
}

/// `stats()`: what this library's host holds, for tests and leak checks.
private let stats: napi_callback = { env, _ in
  guard let env else { return nil }
  let host = host(env)
  return try? { () throws(RexcNodeError) -> OpaquePointer in
    let result = try newObject(env)
    try set(env, result, "pending", try Double(host.pending.count)._rexcNodeEncode(env))
    try set(env, result, "subscriptions", try Double(host.subscriptions.count)._rexcNodeEncode(env))
    try set(env, result, "alive", try Double(host.alive)._rexcNodeEncode(env))
    try set(env, result, "callsCompleted", try Double(host.callsCompleted)._rexcNodeEncode(env))
    try set(env, result, "eventsDelivered", try Double(host.eventsDelivered)._rexcNodeEncode(env))
    try set(env, result, "sinks", try Double(sinks.withLock { $0.count })._rexcNodeEncode(env))
    return result
  }()
}

private let noop: napi_callback = { _, _ in nil }

private func register(_ env: OpaquePointer, _ exports: OpaquePointer) throws(RexcNodeError) -> OpaquePointer {
  // Never freed: the cleanup hook may run after the instance data's finalizer.
  let host = Unmanaged.passRetained(Host())
  var function: napi_threadsafe_function?
  // A no-op function: Bun requires one even when `call_js` does all the work.
  try made(env, napi_create_threadsafe_function(
    env, try RexcNodeAPI.function(env, "drain", noop, nil), nil, try string(env, "rexc-node"), 0, 1, nil, nil,
    host.toOpaque(), drain, &function))
  try made(env, napi_unref_threadsafe_function(env, function))
  host.takeUnretainedValue().mailbox.function = function
  try made(env, napi_set_instance_data(env, host.toOpaque(), nil, nil))
  try made(env, napi_add_env_cleanup_hook(env, cleanup, host.toOpaque()))

  try set(env, exports, "module", try RexcNodeAPI.function(env, "module", moduleExport, nil))
  try set(env, exports, "init", try RexcNodeAPI.function(env, "init", initialize, nil))
  try set(env, exports, "unsubscribe", try RexcNodeAPI.function(env, "unsubscribe", unsubscribe, nil))
  try set(env, exports, "stats", try RexcNodeAPI.function(env, "stats", stats, nil))
  var version: UInt32 = 0
  try made(env, napi_get_version(env, &version))
  try set(env, exports, "napiVersion", try Double(version)._rexcNodeEncode(env))
  try set(env, exports, "implementation", try string(env, "node-half"))
  return exports
}

@c(napi_register_module_v1)
public func napi_register_module_v1(_ env: OpaquePointer?, _ exports: OpaquePointer?) -> OpaquePointer? {
  guard let env, let exports else { return nil }
  return try? register(env, exports)
}
