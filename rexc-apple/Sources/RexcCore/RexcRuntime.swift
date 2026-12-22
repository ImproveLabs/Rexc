import Foundation
import Synchronization
#if canImport(ExpoModulesCore)
// With Expo, `CodedError` and `Exception` are Expo's own.
import ExpoModulesCore
#endif

// MARK: - Modules

/// A class that `@RexcModule` turns into a module that Rust calls through its vtable. Its Spec (`RexcModuleSpec`,
/// expanded by `@RexcSpec`) supplies the members Rust and JavaScript call and the events; `@RexcModule` supplies the
/// instance's storage and registration.
#if canImport(ExpoModulesCore)
/// With Expo, a module is an Expo module.
public typealias _RexcModuleBase = AnyModule
#else
public typealias _RexcModuleBase = AnyObject
#endif

public protocol RexcModule: _RexcModuleBase, Sendable {
  /// The module name, the same as the JavaScript name of an Expo module (`_jsName`).
  static var _rexcName: String { get }
  /// The table of C entry points that the module's `rexc_apple_<Name>_vtable` symbol returns.
  static var _rexcVTable: RexcVTable { get }
  /// Creates the one instance of the module (see `RexcRegistry`): `init()`, or for a subclass of Expo's `Module`,
  /// `init(_detached:)`, which needs no app context.
  static func _rexcCreate() -> any RexcModule
  /// The events of the module, which `@Event` sends through and both hosts listen to.
  var _rexcEvents: RexcEventDispatcher { get }
  /// The closures Rust installs into the module's Spec (`#[rexc(installed)]`).
  var _rexcInstalled: RexcInstalledClosures { get }

  /// Called once, when the registry has created the instance. A subclass of Expo's `Module` doesn't get it from Rexc:
  /// its `didCreate()` is Expo's hook, which Expo calls when an app context registers the module.
  func didCreate()

  /// Connects what the module needs once it exists: for a subclass of Expo's `Module`, its event dispatcher.
  func _rexcConnect()

  /// Runs the listener hooks of an `observed` event (`<event>Observed()`, `<event>Unobserved()`) when the listeners
  /// of every host together start or stop. `@RexcSpec` implements it.
  func _rexcListening(event: String, _ isListening: Bool)
}

extension RexcModule {
  public func didCreate() {}
  public func _rexcConnect() {}
  public func _rexcListening(event: String, _ isListening: Bool) {}
}

/// The protocol a Spec refines: a module declared in Rust (REXC.md, section 6.4). `@RexcSpec`, attached to the
/// generated protocol, implements its events and binds its members for Rust, JavaScript, and Bun and Node; the
/// implementing class is `@RexcModule public final class X: XSpec`.
public protocol RexcModuleSpec: RexcModule {
  #if canImport(ExpoModulesCore)
  /// Binds the Spec's members into the module's JavaScript object (Expo's expansion of the requirements). The class's
  /// `_decorateModule` calls it before binding its own `@JS` members.
  @JavaScriptActor
  func _rexcDecorateSpec(object: borrowing JavaScriptObject, in runtime: JavaScriptRuntime) throws
  #endif
}

#if canImport(ExpoModulesCore)
extension RexcModuleSpec {
  /// A Rust-only module binds nothing.
  @JavaScriptActor
  public func _rexcDecorateSpec(object: borrowing JavaScriptObject, in runtime: JavaScriptRuntime) throws {}
}
#endif

extension RexcModule {

  /// Whether the module is a subclass of Expo's `Module` (`BaseModule`).
  var _rexcIsExpoModuleSubclass: Bool {
    #if canImport(ExpoModulesCore)
    return self is BaseModule
    #else
    return false
    #endif
  }
}

/// The registry that creates and owns the one instance of each module. Rust asks for an instance
/// through the module's vtable (`instance`), and the Expo adapter asks the same registry, so both
/// hosts get the instance that Rexc created; neither JavaScript nor Expo ever creates one. Instances
/// live for the process, across JavaScript reloads.
public final class RexcRegistry: Sendable {
  public static let shared = RexcRegistry()

  private let instances = Mutex<[ObjectIdentifier: any RexcModule]>([:])
  private let creations = Mutex<[ObjectIdentifier: Int]>([:])
  /// Held while a module is created, so each module's `init` runs once however many threads ask for it first.
  /// Recursive, so that an `init` may reach other modules on its own thread.
  private let creationLock = NSRecursiveLock()
  /// The modules whose `init` is running, to report a module that reaches itself while it initializes.
  private let creating = Mutex<Set<ObjectIdentifier>>([])

  /// The instance of `type`, created on first use. `init` runs exactly once: a thread that asks while another
  /// creates the module waits for that instance.
  public func instance<M: RexcModule>(of type: M.Type) -> M {
    let id = ObjectIdentifier(type)
    if let existing = instances.withLock({ $0[id] }) {
      return existing as! M
    }
    return creationLock.withLock {
      if let existing = instances.withLock({ $0[id] }) {
        return existing as! M
      }
      let isCycle = creating.withLock { !$0.insert(id).inserted }
      precondition(!isCycle, "Rexc: the module '\(M._rexcName)' reaches itself while it initializes")
      defer { _ = creating.withLock { $0.remove(id) } }
      let created = M._rexcCreate() as! M
      created._rexcEvents.attach(owner: created)
      created._rexcConnect()
      instances.withLock { $0[id] = created }
      creations.withLock { $0[id, default: 0] += 1 }
      if !created._rexcIsExpoModuleSubclass {
        created.didCreate()
      }
      return created
    }
  }

  /// The instance of `type` if Rexc has created it.
  public func existingInstance<M: RexcModule>(of type: M.Type) -> M? {
    instances.withLock { $0[ObjectIdentifier(type)] } as? M
  }

  /// How many instances the registry has created, for tests that check nothing was created twice.
  public var creationCount: Int { creations.withLock { $0.values.reduce(0, +) } }

  /// How many instances of `type` the registry has created: one at most.
  public func creationCount<M: RexcModule>(of type: M.Type) -> Int {
    creations.withLock { $0[ObjectIdentifier(type)] ?? 0 }
  }
}

/// The vtable of a module (REXC.md, Appendix B), kept for the process. `@RexcSpec` builds it from one
/// `@convention(c)` thunk per member of the Spec, each with the fingerprint the Spec pins, and one entry per event.
public final class RexcVTable: @unchecked Sendable {
  /// One member of the table.
  public struct Member {
    public let name: String
    @usableFromInline let staticName: StaticString?
    public let fingerprint: UInt64
    public let entry: UnsafeRawPointer?
    public let kind: Int32
    public let abi: Int32

    public init(_ name: String, fingerprint: UInt64, entry: UnsafeRawPointer?, kind: Int32, abi: Int32) {
      self.name = name
      self.staticName = nil
      self.fingerprint = fingerprint
      self.entry = entry
      self.kind = kind
      self.abi = abi
    }

    public init(_ name: StaticString, fingerprint: UInt64, entry: UnsafeRawPointer?, kind: Int32, abi: Int32) {
      self.name = "\(name)"
      self.staticName = name
      self.fingerprint = fingerprint
      self.entry = entry
      self.kind = kind
      self.abi = abi
    }

    public static func function(_ name: StaticString, _ fingerprint: UInt64, _ abi: Int32, _ entry: UnsafeRawPointer) -> Member {
      Member(name, fingerprint: fingerprint, entry: entry, kind: Int32(REXC_MEMBER_FUNCTION), abi: abi)
    }

    @_disfavoredOverload
    public static func function(_ name: String, _ fingerprint: UInt64, _ abi: Int32, _ entry: UnsafeRawPointer) -> Member {
      Member(name, fingerprint: fingerprint, entry: entry, kind: Int32(REXC_MEMBER_FUNCTION), abi: abi)
    }

    public static func getter(_ name: StaticString, _ fingerprint: UInt64, _ abi: Int32, _ entry: UnsafeRawPointer) -> Member {
      Member(name, fingerprint: fingerprint, entry: entry, kind: Int32(REXC_MEMBER_GETTER), abi: abi)
    }

    @_disfavoredOverload
    public static func getter(_ name: String, _ fingerprint: UInt64, _ abi: Int32, _ entry: UnsafeRawPointer) -> Member {
      Member(name, fingerprint: fingerprint, entry: entry, kind: Int32(REXC_MEMBER_GETTER), abi: abi)
    }

    public static func setter(_ name: String, _ fingerprint: UInt64, _ abi: Int32, _ entry: UnsafeRawPointer) -> Member {
      Member("set:" + name, fingerprint: fingerprint, entry: entry, kind: Int32(REXC_MEMBER_SETTER), abi: abi)
    }

    public static func event(_ name: StaticString, _ fingerprint: UInt64) -> Member {
      Member(name, fingerprint: fingerprint, entry: nil, kind: Int32(REXC_MEMBER_EVENT), abi: 0)
    }

    @_disfavoredOverload
    public static func event(_ name: String, _ fingerprint: UInt64) -> Member {
      Member(name, fingerprint: fingerprint, entry: nil, kind: Int32(REXC_MEMBER_EVENT), abi: 0)
    }
  }

  public let table: UnsafeMutablePointer<rexc_vtable>
  public let members: [Member]

  public init(
    instance: @convention(c) () -> UnsafeRawPointer?,
    members: [Member]
  ) {
    self.members = members
    let storage = UnsafeMutablePointer<rexc_member>.allocate(capacity: Swift.max(members.count, 1))
    for (index, member) in members.enumerated() {
      let cName: UnsafePointer<CChar>
      if let staticName = member.staticName, staticName.hasPointerRepresentation {
        cName = UnsafeRawPointer(staticName.utf8Start).assumingMemoryBound(to: CChar.self)
      } else {
        cName = UnsafePointer(strdup(member.name)!)
      }
      storage.advanced(by: index).initialize(
        to: rexc_member(
          name: cName,
          fingerprint: member.fingerprint,
          entry: member.entry,
          kind: UInt32(member.kind),
          abi: UInt32(member.abi)
        )
      )
    }
    table = .allocate(capacity: 1)
    table.initialize(
      to: rexc_vtable(
        abi_version: UInt32(REXC_VTABLE_ABI_VERSION),
        count: UInt32(members.count),
        instance: instance,
        members: UnsafePointer(storage)
      )
    )
  }

  public var pointer: UnsafeRawPointer { UnsafeRawPointer(table) }

  /// The thunk of the member named `name` (`set:<name>` for a setter), for tests that call through the table as Rust
  /// does.
  public func entry(_ name: String) -> UnsafeRawPointer? {
    members.first { $0.name == name && $0.kind != Int32(REXC_MEMBER_EVENT) }?.entry
  }

  /// The instance the table's `instance` function returns.
  public var instance: UnsafeRawPointer { table.pointee.instance()! }
}

@inlinable
public func _rexcInstancePointer<M: RexcModule>(_ type: M.Type) -> UnsafeRawPointer {
  UnsafeRawPointer(Unmanaged.passUnretained(RexcRegistry.shared.instance(of: type)).toOpaque())
}

@inlinable @inline(__always)
public func _rexcSelf<M: RexcModule>(_ pointer: UnsafeRawPointer, as type: M.Type) -> M {
  Unmanaged<M>.fromOpaque(pointer).takeUnretainedValue()
}

@inlinable @inline(__always)
public func _rexcWithSelf<M: RexcModule, R>(_ pointer: UnsafeRawPointer, as _: M.Type, _ body: (M) throws -> R) rethrows -> R {
  try Unmanaged<M>.fromOpaque(pointer)._withUnsafeGuaranteedRef(body)
}

// MARK: - Errors

/// A declared error whose associated values use the Rexc binary codec.
public protocol RexcErrorFields: CodedError {
  func rexcEncodeErrorFields(into writer: inout RexcWriter)
}

/// Writes a thrown error as Rust's `RexcError`: its code and its message. An Expo `Exception` or any
/// `CodedError` keeps its code, as JavaScript receives it.
public func _rexcEncodeError(_ error: any Error, into writer: inout RexcWriter) {
  if let coded = error as? any CodedError {
    coded.code.rexcEncode(into: &writer)
    _rexcErrorMessage(coded).rexcEncode(into: &writer)
    (coded as? any RexcErrorFields)?.rexcEncodeErrorFields(into: &writer)
  } else if error is CancellationError {
    "ERR_CANCELLED".rexcEncode(into: &writer)
    "The task was cancelled".rexcEncode(into: &writer)
  } else if case .coded(let code, let message) = error as? RexcDecodeError {
    code.rexcEncode(into: &writer)
    message.rexcEncode(into: &writer)
  } else if let decode = error as? RexcDecodeError {
    "ERR_REXC_DECODE".rexcEncode(into: &writer)
    decode.description.rexcEncode(into: &writer)
  } else {
    "ERR_UNKNOWN".rexcEncode(into: &writer)
    String(describing: error).rexcEncode(into: &writer)
  }
}

private func _rexcErrorMessage(_ error: any CodedError) -> String {
  if let exception = error as? Exception {
    return exception.message
  }
  return error.description
}

// MARK: - Call thunks

/// The body of a buffer thunk: runs `body`, writes its result or its error into `out`, and returns
/// the status. `body` decodes the arguments itself, from the reader it creates.
@inlinable
public func _rexcCall<R: RexcEncodable>(
  _ out: UnsafeMutablePointer<rexc_buf>,
  _ body: () throws -> R
) -> Int32 {
  do {
    let result = try body()
    var writer = RexcWriter(out: out)
    result.rexcEncode(into: &writer)
    writer.finish(into: out)
    return Int32(REXC_OK)
  } catch {
    var writer = RexcWriter(out: out)
    _rexcEncodeError(error, into: &writer)
    writer.finish(into: out)
    return error is RexcDecodeError ? Int32(REXC_DECODE_ERROR) : Int32(REXC_ERROR)
  }
}

/// A scalar the direct convention passes as a C value, with the zero a failed call returns.
public protocol _RexcDirectValue {
  static var _rexcZero: Self { get }
}

extension Bool: _RexcDirectValue { @inlinable public static var _rexcZero: Bool { false } }
extension Int: _RexcDirectValue { @inlinable public static var _rexcZero: Int { 0 } }
extension Int8: _RexcDirectValue { @inlinable public static var _rexcZero: Int8 { 0 } }
extension Int16: _RexcDirectValue { @inlinable public static var _rexcZero: Int16 { 0 } }
extension Int32: _RexcDirectValue { @inlinable public static var _rexcZero: Int32 { 0 } }
extension Int64: _RexcDirectValue { @inlinable public static var _rexcZero: Int64 { 0 } }
extension UInt: _RexcDirectValue { @inlinable public static var _rexcZero: UInt { 0 } }
extension UInt8: _RexcDirectValue { @inlinable public static var _rexcZero: UInt8 { 0 } }
extension UInt16: _RexcDirectValue { @inlinable public static var _rexcZero: UInt16 { 0 } }
extension UInt32: _RexcDirectValue { @inlinable public static var _rexcZero: UInt32 { 0 } }
extension UInt64: _RexcDirectValue { @inlinable public static var _rexcZero: UInt64 { 0 } }
extension Float: _RexcDirectValue { @inlinable public static var _rexcZero: Float { 0 } }
extension Double: _RexcDirectValue { @inlinable public static var _rexcZero: Double { 0 } }
extension Optional: _RexcDirectValue where Wrapped == UnsafeMutableRawPointer {
  @inlinable public static var _rexcZero: UnsafeMutableRawPointer? { nil }
}

/// The body of a direct thunk: the result, or on failure zero with the error written into `error` (REXC.md, Appendix B).
@inlinable @inline(__always)
public func _rexcDirect<R: _RexcDirectValue>(_ out: UnsafeMutablePointer<rexc_buf>, _ body: () throws -> R) -> R {
  do {
    return try body()
  } catch {
    _rexcDirectFailed(error, into: out)
    return R._rexcZero
  }
}

/// `_rexcDirect` for a member that returns nothing.
@inlinable @inline(__always)
public func _rexcDirect(_ out: UnsafeMutablePointer<rexc_buf>, _ body: () throws -> Void) {
  do {
    try body()
  } catch {
    _rexcDirectFailed(error, into: out)
  }
}

/// Writes the error of a failed direct call, as the buffer convention encodes one.
@inline(never)
public func _rexcDirectFailed(_ error: any Error, into out: UnsafeMutablePointer<rexc_buf>) {
  var writer = RexcWriter()
  _rexcEncodeError(error, into: &writer)
  writer.finish(into: out)
  if error is RexcDecodeError {
    out.pointee.cap = Int.max
  }
}

/// The handle of a running async call, which Rust cancels when it drops the future.
public final class RexcTaskHandle: @unchecked Sendable {
  @exclusivity(unchecked) var task: Task<Void, Never>?
  let state = Synchronization.Atomic<UInt8>(0)

  init() {}

  init(task: Task<Void, Never>) {
    self.task = task
  }
}

/// Starts an async call. The completion runs exactly once, on the thread that finishes the task,
/// with REXC_OK and the encoded result, REXC_ERROR and the encoded error, or REXC_CANCELLED. Returns a
/// retained handle for `rexc_apple_task_cancel` and `rexc_apple_task_release`, or `nil` if the task completed inline.
public func _rexcStartAsync<R: RexcEncodable & Sendable>(
  context: UnsafeMutableRawPointer?,
  complete: rexc_complete_fn,
  _ body: @escaping @Sendable () async throws -> R
) -> UnsafeMutableRawPointer? {
  let completion = RexcCompletion(context: context, complete: complete)
  if #available(macOS 26, iOS 26, tvOS 26, watchOS 26, visionOS 26, *) {
    let handle = RexcTaskHandle()
    let task = Task.immediate {
      await _rexcFinish(completion, body)
      handle.state.store(1, ordering: .releasing)
    }
    if handle.state.exchange(2, ordering: .acquiringAndReleasing) == 1 {
      return nil
    }
    handle.task = task
    return Unmanaged.passRetained(handle).toOpaque()
  } else {
    let task = Task {
      await _rexcFinish(completion, body)
    }
    return Unmanaged.passRetained(RexcTaskHandle(task: task)).toOpaque()
  }
}

/// `_rexcStartAsync` for a member isolated to the main actor: the task starts on the main actor, with no job on the
/// global executor first. From the main thread (macOS and iOS 26 and later) the body starts at once, on the caller's
/// stack, and runs until it first suspends; from another thread it is one job on the main queue.
public func _rexcStartAsyncOnMain<R: RexcEncodable & Sendable>(
  context: UnsafeMutableRawPointer?,
  complete: rexc_complete_fn,
  _ body: @escaping @MainActor @Sendable () async throws -> R
) -> UnsafeMutableRawPointer? {
  let completion = RexcCompletion(context: context, complete: complete)
  if #available(macOS 26, iOS 26, tvOS 26, watchOS 26, visionOS 26, *), pthread_main_np() != 0 {
    let handle = RexcTaskHandle()
    let task = Task.immediate { @MainActor in
      await _rexcFinishMain(completion, body)
      handle.state.store(1, ordering: .releasing)
    }
    if handle.state.exchange(2, ordering: .acquiringAndReleasing) == 1 {
      return nil
    }
    handle.task = task
    return Unmanaged.passRetained(handle).toOpaque()
  } else {
    let task = Task { @MainActor in
      await _rexcFinishMain(completion, body)
    }
    return Unmanaged.passRetained(RexcTaskHandle(task: task)).toOpaque()
  }
}

private func _rexcFinish<R: RexcEncodable & Sendable>(
  _ completion: RexcCompletion, _ body: @Sendable () async throws -> R
) async {
  var resultValue: R?
  var caughtError: (any Error)?
  let status: Int32
  do {
    let result = try await body()
    try Task.checkCancellation()
    resultValue = result
    status = Int32(REXC_OK)
  } catch {
    caughtError = error
    status = Task.isCancelled || error is CancellationError ? Int32(REXC_CANCELLED) : Int32(REXC_ERROR)
  }
  withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 256) { scratch in
    var writer = RexcWriter(stackScratch: scratch)
    if let resultValue {
      resultValue.rexcEncode(into: &writer)
    } else if let caughtError {
      _rexcEncodeError(caughtError, into: &writer)
    }
    writer.withBorrowedBytes { ptr, len in
      completion.complete(completion.context, status, ptr, len)
    }
  }
}

@MainActor
private func _rexcFinishMain<R: RexcEncodable & Sendable>(
  _ completion: RexcCompletion, _ body: @MainActor @Sendable () async throws -> R
) async {
  var resultValue: R?
  var caughtError: (any Error)?
  let status: Int32
  do {
    let result = try await body()
    try Task.checkCancellation()
    resultValue = result
    status = Int32(REXC_OK)
  } catch {
    caughtError = error
    status = Task.isCancelled || error is CancellationError ? Int32(REXC_CANCELLED) : Int32(REXC_ERROR)
  }
  withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 256) { scratch in
    var writer = RexcWriter(stackScratch: scratch)
    if let resultValue {
      resultValue.rexcEncode(into: &writer)
    } else if let caughtError {
      _rexcEncodeError(caughtError, into: &writer)
    }
    writer.withBorrowedBytes { ptr, len in
      completion.complete(completion.context, status, ptr, len)
    }
  }
}

/// A synchronous member isolated to the main actor, called from Rust or JavaScript: it runs at once when the
/// caller is on the main thread (Bun and Node call from it), and otherwise fails naming the member, since a
/// blocking hop to the main thread could deadlock. Its async form, which Rust's generated API offers too, works
/// from any thread.
@inlinable @inline(__always)
public func _rexcOnMain<R>(_ member: StaticString, _ body: @MainActor () throws -> R) throws -> R {
  guard pthread_main_np() != 0 else {
    throw RexcMainThreadError(member: "\(member)")
  }
  // `MainActor.assumeIsolated`, without its `Sendable` bound on the result: the result stays on this (the main) thread.
  return try withoutActuallyEscaping(body) { body in
    try unsafeBitCast(body, to: (() throws -> R).self)()
  }
}

/// Carries a sync `@MainActor` member's receiver and arguments into the closure `_rexcOnMain` runs at once on the
/// calling (main) thread, so they never cross threads.
public struct _RexcUnchecked<Value>: @unchecked Sendable {
  public let value: Value
  @inlinable public init(_ value: Value) { self.value = value }
  /// The value, handed over: the box held the only reference the caller keeps.
  @inlinable public func take() -> sending Value {
    nonisolated(unsafe) let value = value
    return value
  }
}

/// An async member's platform-object result leaves its task in the box (Expo's `SharedRef` isn't `Sendable`), encoded
/// as the value itself.
extension _RexcUnchecked: RexcEncodable where Value: RexcEncodable {
  @inlinable
  public func rexcEncode(into writer: inout RexcWriter) {
    value.rexcEncode(into: &writer)
  }
}

/// See `_rexcOnMain`.
public struct RexcMainThreadError: CodedError, Sendable {
  public let member: String
  @usableFromInline init(member: String) { self.member = member }
  public var code: String { "ERR_REXC_NOT_MAIN_THREAD" }
  public var description: String {
    "'\(member)' is @MainActor and synchronous, so it runs only when called from the main thread; await its async form instead"
  }
}

/// Thrown when reading an installed closure property (`#[rexc(installed)]`) before Rust has installed it.
public struct RexcNotInstalledError: CodedError, Sendable {
  public let module: String
  public let member: String
  @usableFromInline init(module: String, member: String) {
    self.module = module
    self.member = member
  }
  public var code: String { "ERR_REXC_NOT_INSTALLED" }
  public var description: String {
    "'\(module).\(member)' is not installed: Rust has not installed its closures yet"
  }
}

@usableFromInline
final class _RexcInstalledSlot<T: Sendable>: @unchecked Sendable {
  @usableFromInline let value: T
  @usableFromInline init(_ value: T) { self.value = value }
}

@usableFromInline
final class _RexcOverflowSlots: @unchecked Sendable {
  @usableFromInline let count: Int
  @usableFromInline let buffer: UnsafeMutablePointer<Synchronization.Atomic<UnsafeMutableRawPointer?>>

  init(count: Int) {
    self.count = count
    self.buffer = .allocate(capacity: count)
    for i in 0..<count {
      self.buffer.advanced(by: i).initialize(to: Synchronization.Atomic<UnsafeMutableRawPointer?>(nil))
    }
  }

  deinit {
    buffer.deinitialize(count: count)
    buffer.deallocate()
  }
}

/// Stores closures Rust installs into a module's Spec (`#[rexc(installed)]`).
public final class RexcInstalledClosures: @unchecked Sendable {
  public let module: String
  @usableFromInline static var inlineCapacity: Int { 32 }
  @usableFromInline let inlineSlots: UnsafeMutablePointer<Synchronization.Atomic<UnsafeMutableRawPointer?>>
  @usableFromInline let overflowSlots = Synchronization.Atomic<UnsafeMutableRawPointer?>(nil)
  @usableFromInline let activeReaders = Synchronization.Atomic<Int>(0)
  private let lock = NSLock()

  public init(module: String) {
    self.module = module
    let cap = Self.inlineCapacity
    self.inlineSlots = .allocate(capacity: cap)
    for i in 0..<cap {
      self.inlineSlots.advanced(by: i).initialize(to: Synchronization.Atomic<UnsafeMutableRawPointer?>(nil))
    }
  }

  deinit {
    for i in 0..<Self.inlineCapacity {
      if let ptr = inlineSlots[i].load(ordering: .relaxed) {
        Unmanaged<AnyObject>.fromOpaque(ptr).release()
      }
      inlineSlots.advanced(by: i).deinitialize(count: 1)
    }
    inlineSlots.deallocate()
    if let overflowPtr = overflowSlots.load(ordering: .relaxed) {
      let table = Unmanaged<_RexcOverflowSlots>.fromOpaque(overflowPtr).takeRetainedValue()
      for i in 0..<table.count {
        if let ptr = table.buffer[i].load(ordering: .relaxed) {
          Unmanaged<AnyObject>.fromOpaque(ptr).release()
        }
      }
    }
  }

  private func drainReaders() {
    while activeReaders.load(ordering: .sequentiallyConsistent) > 0 {
      sched_yield()
    }
  }

  public func set<T: Sendable>(_ index: Int, _ value: T) {
    let slot = _RexcInstalledSlot(value)
    let raw = Unmanaged.passRetained(slot).toOpaque()
    var toRelease: AnyObject? = nil
    lock.lock()
    if index < Self.inlineCapacity {
      if let oldPtr = inlineSlots[index].exchange(raw, ordering: .sequentiallyConsistent) {
        drainReaders()
        toRelease = Unmanaged<AnyObject>.fromOpaque(oldPtr).takeRetainedValue()
      }
      lock.unlock()
      _ = toRelease
      return
    }
    let overflowIndex = index - Self.inlineCapacity
    let currentPtr = overflowSlots.load(ordering: .relaxed)
    let currentTable = currentPtr.map { Unmanaged<_RexcOverflowSlots>.fromOpaque($0).takeUnretainedValue() }
    if let currentTable, overflowIndex < currentTable.count {
      if let oldPtr = currentTable.buffer[overflowIndex].exchange(raw, ordering: .sequentiallyConsistent) {
        drainReaders()
        toRelease = Unmanaged<AnyObject>.fromOpaque(oldPtr).takeRetainedValue()
      }
      lock.unlock()
      _ = toRelease
      return
    }
    let newCount = Swift.max((currentTable?.count ?? 16) * 2, overflowIndex + 1)
    let newTable = _RexcOverflowSlots(count: newCount)
    if let currentTable {
      for i in 0..<currentTable.count {
        newTable.buffer[i].store(currentTable.buffer[i].load(ordering: .relaxed), ordering: .relaxed)
      }
    }
    newTable.buffer[overflowIndex].store(raw, ordering: .relaxed)
    overflowSlots.store(Unmanaged.passRetained(newTable).toOpaque(), ordering: .sequentiallyConsistent)
    if let currentPtr {
      drainReaders()
      toRelease = Unmanaged<_RexcOverflowSlots>.fromOpaque(currentPtr).takeRetainedValue()
    }
    lock.unlock()
    _ = toRelease
  }

  @usableFromInline
  func _getOverflow(_ index: Int) -> UnsafeMutableRawPointer? {
    guard let overflowPtr = overflowSlots.load(ordering: .acquiring) else { return nil }
    let overflowIndex = index - Self.inlineCapacity
    return Unmanaged<_RexcOverflowSlots>.fromOpaque(overflowPtr)._withUnsafeGuaranteedRef { table in
      guard overflowIndex < table.count else { return nil }
      return table.buffer[overflowIndex].load(ordering: .acquiring)
    }
  }

  @inlinable @inline(__always)
  public func get<T: Sendable>(_ index: Int, as type: T.Type = T.self) -> T? {
    activeReaders.wrappingAdd(1, ordering: .sequentiallyConsistent)
    defer { activeReaders.wrappingSubtract(1, ordering: .releasing) }
    let ptr: UnsafeMutableRawPointer?
    if index < Self.inlineCapacity {
      ptr = inlineSlots[index].load(ordering: .acquiring)
    } else {
      ptr = _getOverflow(index)
    }
    guard let ptr else { return nil }
    return Unmanaged<_RexcInstalledSlot<T>>.fromOpaque(ptr)._withUnsafeGuaranteedRef { $0.value }
  }

  @inlinable @inline(__always)
  public func require<T: Sendable>(_ index: Int, member: String, as type: T.Type = T.self) throws -> T {
    if let value: T = get(index, as: type) {
      return value
    }
    throw RexcNotInstalledError(module: module, member: member)
  }
}

@c(rexc_apple_task_cancel)
public func rexc_apple_task_cancel(_ handle: UnsafeMutableRawPointer) {
  Unmanaged<RexcTaskHandle>.fromOpaque(handle).takeUnretainedValue().task?.cancel()
}

@c(rexc_apple_task_release)
public func rexc_apple_task_release(_ handle: UnsafeMutableRawPointer) {
  Unmanaged<RexcTaskHandle>.fromOpaque(handle).release()
}

@c(rexc_apple_buf_free)
public func rexc_apple_buf_free(_ pointer: UnsafeMutablePointer<UInt8>?) {
  free(pointer)
}

// MARK: - Events

/// The listeners of a module's events. A Spec's emit functions send through it (`@RexcSpec`
/// implements each as `_rexcEvents._emit`), and it delivers each event to
/// the Rust subscribers and, when Expo is linked, to JavaScript.
///
/// It keeps the one listener count per event that decides the module's hooks: the first listener
/// from either host calls the Spec's `<event>Observed()`, and the last one to leave its
/// `<event>Unobserved()` (through `_rexcListening`). JavaScript's listeners are reported into it by the Expo adapter;
/// Expo never calls the module's hooks directly.
public final class RexcEventDispatcher: @unchecked Sendable {
  /// A Rust listener. Delivery runs outside the dispatcher's lock (a listener may subscribe, unsubscribe or emit),
  /// so a delivery on one thread can overlap `unsubscribe` on another. An atomic state word decides the order:
  /// bit 0 = removed, bits 1..63 = active deliveries. No delivery starts once `unsubscribe` has marked it removed,
  /// and its context is dropped only when no delivery is running any more, by whichever of the two finishes last.
  @usableFromInline
  final class Subscriber: @unchecked Sendable {
    let token: UInt64
    let context: UnsafeMutableRawPointer?
    let callback: rexc_event_fn
    let drop: rexc_drop_fn?
    /// bit 0: removed, bits 1..63: active_deliveries (+2 per delivery).
    private let state = Synchronization.Atomic<UInt64>(0)

    init(token: UInt64, context: UnsafeMutableRawPointer?, callback: rexc_event_fn, drop: rexc_drop_fn?) {
      self.token = token
      self.context = context
      self.callback = callback
      self.drop = drop
    }

    @usableFromInline
    func deliver(_ bytes: UnsafeMutablePointer<UInt8>?, _ count: Int) {
      var prev = state.load(ordering: .acquiring)
      while true {
        if prev & 1 != 0 { return }
        let (exchanged, original) = state.compareExchange(
          expected: prev,
          desired: prev &+ 2,
          ordering: .acquiring
        )
        if exchanged { break }
        prev = original
      }
      callback(context, bytes, count)
      let old = state.subtract(2, ordering: .releasing).oldValue
      if old == 3 { drop?(context) }
    }

    /// Marks the listener removed; drops its context now, or after the deliveries running now end.
    func remove() {
      let old = state.bitwiseOr(1, ordering: .acquiringAndReleasing).oldValue
      if old == 0 { drop?(context) }
    }
  }

  @usableFromInline
  final class _Snapshot: @unchecked Sendable {
    @usableFromInline let byName: [String: [Subscriber]]
    @usableFromInline let bySlot: [[Subscriber]]

    init(byName: [String: [Subscriber]], bySlot: [[Subscriber]]) {
      self.byName = byName
      self.bySlot = bySlot
    }
  }

  struct Counts {
    var rust = 0
    var javaScript = 0
    var total: Int { rust + javaScript }
  }

  public let module: String
  /// Runs the listening hooks when the listeners of both hosts together start or stop. It calls the owner's
  /// `_rexcListening(event:_:)`; a subclass of Expo's `Module` also runs its
  /// `OnStartObserving` and `OnStopObserving` definitions (`_rexcConnectExpoEvents`).
  var hookRunner: (@Sendable (_ event: String, _ isListening: Bool) -> Void)?
  /// Serializes the listener changes with their hooks, so a start is never reported after the stop
  /// that follows it. Recursive, so that a hook may emit an event or subscribe.
  private let lock = NSRecursiveLock()
  private var subscribers: [String: [Subscriber]] = [:]
  private var counts: [String: Counts] = [:]
  private var nextToken: UInt64 = 1
  private weak var owner: (any RexcModule)?
  @usableFromInline let hasRustSubscribers = Synchronization.Atomic<Int>(0)
  @usableFromInline let snapshotPtr = Synchronization.Atomic<UnsafeMutableRawPointer?>(nil)
  /// The emits reading `snapshotPtr` now, each only until it has copied the listeners out (`publishSnapshot`).
  @usableFromInline let snapshotReaders = Synchronization.Atomic<Int>(0)
  private var eventSlots: [String: Int] = [:]
  private var slotNames: [String] = []

  #if canImport(ExpoModulesCore)
  /// The dispatcher of the Expo adapter that is bound to the current JavaScript runtime, if any.
  @usableFromInline let hasJavaScriptSink = Synchronization.Atomic<Bool>(false)
  var javaScriptSink: AnyObject?
  let javaScriptSinkLock = NSLock()
  #endif

  public init(module: String) {
    self.module = module
  }

  deinit {
    if let ptr = snapshotPtr.load(ordering: .relaxed) {
      Unmanaged<_Snapshot>.fromOpaque(ptr).release()
    }
  }

  func attach(owner: any RexcModule) {
    lock.withLock {
      self.owner = owner
      for member in type(of: owner)._rexcVTable.members where member.kind == Int32(REXC_MEMBER_EVENT) {
        if eventSlots[member.name] == nil {
          eventSlots[member.name] = slotNames.count
          slotNames.append(member.name)
        }
      }
      if hasRustSubscribers.load(ordering: .relaxed) > 0 {
        publishSnapshot()
      }
    }
  }

  /// Replaces the listeners that emits see and frees the previous ones, once no emit is reading them. Waiting is safe
  /// under the lock, even when a listener or a hook subscribes: a reader runs no other code while it is counted.
  private func publishSnapshot() {
    let bySlot = slotNames.map { subscribers[$0] ?? [] }
    let snapshot = _Snapshot(byName: subscribers, bySlot: bySlot)
    let raw = Unmanaged.passRetained(snapshot).toOpaque()
    if let oldPtr = snapshotPtr.exchange(raw, ordering: .sequentiallyConsistent) {
      while snapshotReaders.load(ordering: .sequentiallyConsistent) > 0 { sched_yield() }
      Unmanaged<_Snapshot>.fromOpaque(oldPtr).release()
    }
  }

  /// Adds a Rust listener. Returns its token for `unsubscribe`.
  public func subscribe(
    event: String,
    context: UnsafeMutableRawPointer?,
    callback: rexc_event_fn,
    drop: rexc_drop_fn?
  ) -> UInt64 {
    lock.withLock {
      let token = nextToken
      nextToken += 1
      subscribers[event, default: []].append(
        Subscriber(token: token, context: context, callback: callback, drop: drop)
      )
      hasRustSubscribers.add(1, ordering: .releasing)
      publishSnapshot()
      change(event: event) { $0.rust += 1 }
      return token
    }
  }

  public func unsubscribe(token: UInt64) {
    lock.withLock {
      for (event, list) in subscribers {
        guard let index = list.firstIndex(where: { $0.token == token }) else { continue }
        let removed = subscribers[event]!.remove(at: index)
        hasRustSubscribers.subtract(1, ordering: .releasing)
        publishSnapshot()
        change(event: event) { $0.rust -= 1 }
        removed.remove()
        return
      }
    }
  }

  /// Reports a change of JavaScript's listeners: the Expo adapter calls it from Expo's
  /// `didStartListening(event:)` and `didStopListening(event:)`. With `runsHooks` false the caller runs the hooks
  /// itself when this returns true: the listeners of both hosts together started or stopped.
  @discardableResult
  public func javaScriptListening(event: String, _ isListening: Bool, runsHooks: Bool = true) -> Bool {
    lock.withLock {
      change(event: event, runsHooks: runsHooks) { $0.javaScript += isListening ? 1 : -1 }
    }
  }

  /// The listener counts of an event, for tests.
  public func listenerCounts(event: String) -> (rust: Int, javaScript: Int) {
    lock.withLock {
      let counts = counts[event] ?? Counts()
      return (counts.rust, counts.javaScript)
    }
  }

  @discardableResult
  private func change(event: String, runsHooks: Bool = true, _ update: (inout Counts) -> Void) -> Bool {
    var entry = counts[event] ?? Counts()
    let before = entry.total
    update(&entry)
    precondition(entry.rust >= 0 && entry.javaScript >= 0, "Rexc: unbalanced listeners of '\(event)'")
    counts[event] = entry
    let started = before == 0 && entry.total > 0
    let stopped = before > 0 && entry.total == 0
    guard started || stopped else { return false }
    // The Spec's hooks run here in every case; with `runsHooks` false the caller runs Expo's own.
    owner?._rexcListening(event: event, started)
    if runsHooks { hookRunner?(event, started) }
    return true
  }

  /// The Rust listeners of an event now.
  @inlinable
  func targets(_ event: String, slot: Int) -> [Subscriber] {
    snapshotReaders.wrappingAdd(1, ordering: .sequentiallyConsistent)
    defer { snapshotReaders.wrappingSubtract(1, ordering: .releasing) }
    guard let snapRaw = snapshotPtr.load(ordering: .sequentiallyConsistent) else { return [] }
    return Unmanaged<_Snapshot>.fromOpaque(snapRaw)._withUnsafeGuaranteedRef { snap in
      if slot >= 0, slot < snap.bySlot.count {
        return snap.bySlot[slot]
      }
      return snap.byName[event] ?? []
    }
  }

  /// Sends an encoded event to the Rust listeners, on the calling thread.
  @inlinable
  func deliverToRust(_ event: String, slot: Int = -1, encode: (inout RexcWriter) -> Void) {
    guard hasRustSubscribers.load(ordering: .acquiring) > 0 else { return }
    let targets = targets(event, slot: slot)
    guard !targets.isEmpty else { return }
    // A platform object or a buffer in the payload is lent: the caller holds it until every listener has run.
    withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 256) { scratch in
      var writer = RexcWriter(stackScratch: scratch, handles: .lent)
      encode(&writer)
      writer.withBorrowedBytes { ptr, len in
        let mutPtr = UnsafeMutablePointer(mutating: ptr)
        for subscriber in targets {
          subscriber.deliver(mutPtr, len)
        }
      }
    }
  }

  // The emit functions of a Spec's events (`@RexcSpec`) call these.

  /// Sends an event without a payload to Rust and JavaScript.
  @inlinable
  public func _emit(_ event: String, slot: Int = -1) {
    deliverToRust(event, slot: slot) { _ in }
    _dispatchToJavaScript(event)
  }

  /// Sends an event to Rust and JavaScript. The payload is the emit function's argument, which JavaScript's dispatcher
  /// takes over: the caller handed it to the event.
  @inlinable
  public func _emit<Payload: RexcEncodable & _RexcJavaScriptPayload>(_ event: String, slot: Int = -1, _ payload: Payload) {
    deliverToRust(event, slot: slot) { payload.rexcEncode(into: &$0) }
    _dispatchToJavaScript(event, _RexcUnchecked(payload).take())
  }

  /// Sends a Rust-only event (`rs`) without a payload.
  @inlinable
  public func _emitToRust(_ event: String, slot: Int = -1) {
    deliverToRust(event, slot: slot) { _ in }
  }

  /// Sends a Rust-only event (`rs`).
  @inlinable
  public func _emitToRust<Payload: RexcEncodable>(_ event: String, slot: Int = -1, _ payload: Payload) {
    deliverToRust(event, slot: slot) { payload.rexcEncode(into: &$0) }
  }

}

// MARK: - C entry points shared by every module

@c(rexc_apple_event_subscribe)
public func rexc_apple_event_subscribe(
  _ instance: UnsafeRawPointer,
  _ name: UnsafePointer<UInt8>,
  _ nameLength: Int,
  _ context: UnsafeMutableRawPointer?,
  _ callback: rexc_event_fn,
  _ drop: rexc_drop_fn?
) -> UInt64 {
  let module = Unmanaged<AnyObject>.fromOpaque(instance).takeUnretainedValue() as! any RexcModule
  let event = String(decoding: UnsafeBufferPointer(start: name, count: nameLength), as: UTF8.self)
  return module._rexcEvents.subscribe(event: event, context: context, callback: callback, drop: drop)
}

@c(rexc_apple_event_unsubscribe)
public func rexc_apple_event_unsubscribe(_ instance: UnsafeRawPointer, _ token: UInt64) {
  let module = Unmanaged<AnyObject>.fromOpaque(instance).takeUnretainedValue() as! any RexcModule
  module._rexcEvents.unsubscribe(token: token)
}

/// Rust's completion callback and its context, which the task calls exactly once from whichever
/// thread finishes it. Rust's context is thread-safe (an `Arc`), hence `@unchecked`.
struct RexcCompletion: @unchecked Sendable {
  let context: UnsafeMutableRawPointer?
  let complete: rexc_complete_fn
}
