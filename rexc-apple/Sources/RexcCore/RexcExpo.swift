// The Expo half of RexcCore, compiled only where expo-modules-core is present. It lets Expo's
// runtime bind the instance that Rexc owns, and keeps Rust in charge of the module's state.

#if canImport(ExpoModulesCore)
import ExpoModulesCore
import RexcCoreC
import Foundation

/// With Expo, an event payload must also be encodable to JavaScript.
public typealias _RexcJavaScriptPayload = JavaScriptEncodable

/// Lets the Expo adapter hand the module the app context of the runtime that binds it. `@RexcModule`
/// implements it with the `appContext` that `@ExpoModule`'s expansion declares.
public protocol RexcExpoAttachable: AnyModule {
  func _rexcAttach(appContext: AppContext?)
}

/// The module that Expo registers for a `@RexcModule` class: an adapter over the instance that the
/// Rexc registry owns. Expo creates one adapter per app context (so a JavaScript reload creates a new
/// adapter); the module instance stays the same, and Rust keeps calling it throughout.
///
/// - The JavaScript object is decorated by the module's own `_decorateModule` (Expo's expansion), so
///   JavaScript calls the shared instance exactly as it calls an `@ExpoModule`.
/// - Expo's listener hooks are reported into the module's `RexcEventDispatcher`, which keeps the one
///   count across both hosts and calls the module's hooks; Expo never calls them directly.
/// - `@Event` sends through the dispatcher, which forwards to this adapter's `_eventDispatcher` (the one
///   that Expo links to the JavaScript object) while the adapter is bound.
public final class RexcExpoModule<M: RexcModule & RexcExpoAttachable>: BaseModule, AnyModule, @unchecked Sendable {
  public let module: M
  private let lock = NSLock()
  private var javaScriptEvents: [String: Int] = [:]

  public required init(appContext: AppContext) {
    module = RexcRegistry.shared.instance(of: M.self)
    super.init(appContext: appContext)
    module._rexcAttach(appContext: appContext)
    module._rexcEvents.bindJavaScript(self._eventDispatcher)
  }

  deinit {
    module._rexcEvents.unbindJavaScript(self._eventDispatcher)
    // The runtime is gone: its listeners leave without `removeListener`.
    for (event, count) in javaScriptEvents where count > 0 {
      module._rexcEvents.javaScriptListening(event: event, false)
    }
  }

  public static var _jsName: String { M._jsName }
  public static var _classTypes: [any AnyJavaScriptClass.Type] { M._classTypes }
  public static var _viewTypes: [any AnyNativeView.Type] { M._viewTypes }

  public func definition() -> ModuleDefinition {
    module.definition()
  }

  @JavaScriptActor
  public func _decorateModule(object: borrowing JavaScriptObject, in runtime: JavaScriptRuntime) throws {
    try module._decorateModule(object: object, in: runtime)
  }

  public override func didStartListening(event: String) {
    lock.withLock { javaScriptEvents[event, default: 0] += 1 }
    module._rexcEvents.javaScriptListening(event: event, true)
  }

  public override func didStopListening(event: String) {
    lock.withLock { javaScriptEvents[event, default: 0] -= 1 }
    module._rexcEvents.javaScriptListening(event: event, false)
  }
}

// MARK: - Subclasses of Module

/// A `@RexcModule` subclass of Expo's `Module` is registered as itself, not through `RexcExpoModule`: Expo's registry
/// asks it for its one instance (`_SharedInstanceModule`, from Rexc's patch of expo-modules-core) and attaches the app
/// context to it. So JavaScript, Expo's registry and Rust all see the one object, with its own `definition()`, lifecycle
/// hooks, `appContext` and `_eventDispatcher`.
extension RexcModule where Self: BaseModule & AnyModule {
  public static func _sharedInstance(attachingTo appContext: AppContext) -> AnyModule {
    let module = RexcRegistry.shared.instance(of: Self.self)
    module._attach(appContext: appContext)
    return module
  }

  /// Connects the module's Expo event dispatcher to Rexc: the Spec's events reach JavaScript through it, and the
  /// listening hooks run when the listeners of both hosts together start or stop.
  public func _rexcConnectExpoEvents() {
    let events = _rexcEvents
    let dispatcher = _eventDispatcher
    events.bindJavaScript(dispatcher)
    // A change of JavaScript's listeners: Expo runs the hooks when the total started or stopped.
    dispatcher._listening = { event, isListening in
      events.javaScriptListening(event: event, isListening, runsHooks: false)
    }
    // A change of Rust's listeners: run Expo's hooks as JavaScript's listeners would, or only the module's own
    // when no app context has bound it.
    events.hookRunner = { event, isListening in
      _ = dispatcher._runListeningHooks(event: event, isListening: isListening)
    }
  }
}

extension RexcEventDispatcher {
  func bindJavaScript(_ dispatcher: EventDispatcher) {
    javaScriptSinkLock.withLock {
      javaScriptSink = dispatcher
      hasJavaScriptSink.store(true, ordering: .releasing)
    }
  }

  func unbindJavaScript(_ dispatcher: EventDispatcher) {
    javaScriptSinkLock.withLock {
      if javaScriptSink === dispatcher {
        javaScriptSink = nil
        hasJavaScriptSink.store(false, ordering: .releasing)
      }
    }
  }

  @usableFromInline
  var javaScriptDispatcher: EventDispatcher? {
    guard hasJavaScriptSink.load(ordering: .acquiring) else { return nil }
    return javaScriptSinkLock.withLock { javaScriptSink as? EventDispatcher }
  }

  @inlinable
  func _dispatchToJavaScript(_ event: String) {
    javaScriptDispatcher?._dispatch(event)
  }

  @inlinable
  func _dispatchToJavaScript<Payload: JavaScriptEncodable>(_ event: String, _ payload: sending Payload) {
    javaScriptDispatcher?._dispatch(event, payload)
  }
}

// MARK: - RexcBuffer in JavaScript

/// The buffers JavaScript holds, by base address.
final class RexcGivenBuffers: @unchecked Sendable {
  private struct Given {
    let block: OpaquePointer
    let count: Int
    /// The ArrayBuffers over it: each time a buffer crosses, JavaScript gets another.
    var holders = 0
  }

  private let lock = NSLock()
  private var given: [UnsafeMutableRawPointer: Given] = [:]

  /// Takes a reference to the block for one more ArrayBuffer over it, until `leave`.
  func enter(_ block: OpaquePointer, base: UnsafeMutableRawPointer, count: Int) {
    rexc_buffer_retain(block)
    lock.withLock { given[base, default: Given(block: block, count: count)].holders += 1 }
  }

  func leave(base: UnsafeMutableRawPointer) {
    let block = lock.withLock { () -> OpaquePointer? in
      guard var entry = given[base] else { return nil }
      entry.holders -= 1
      given[base] = entry.holders == 0 ? nil : entry
      return entry.block
    }
    if let block { rexc_buffer_release(block) }
  }

  /// A new reference to the block an ArrayBuffer is over, or nil for one Rexc did not make.
  func block(at bytes: UnsafeMutableRawBufferPointer) -> OpaquePointer? {
    lock.withLock {
      guard let base = bytes.baseAddress, let entry = given[base], entry.count == bytes.count else { return nil }
      rexc_buffer_retain(entry.block)
      return entry.block
    }
  }
}

/// JavaScript sees a `RexcBuffer` as an `ArrayBuffer` over the same memory (Expo's zero-copy `wrap`), which holds
/// one reference to the block while JavaScript holds the `ArrayBuffer`. JavaScript can hand it back: the
/// decoder finds the block by the `ArrayBuffer`'s base address among the buffers Rexc gave JavaScript, so
/// an `ArrayBuffer` that Rexc did not make is refused (`ERR_REXC_BUFFER_NOT_REXC`), never read as a block.
/// Android gives JavaScript an opaque `SharedObject` instead, since its buffer is a Kotlin `ByteBuffer`.
extension RexcBuffer: JavaScriptEncodable, JavaScriptDecodable {
  private static let given = RexcGivenBuffers()

  public static var decodableKinds: JavaScriptValueKinds { .object }

  
  public static func encode(_ value: borrowing RexcBuffer, in runtime: borrowing JavaScriptRuntime) throws -> JavaScriptValue {
    let base = value.baseAddress
    let count = value.count
    given.enter(value.block, base: base, count: count)
    let arrayBuffer = try ArrayBuffer.wrap(dataWithoutCopy: UnsafeMutableRawBufferPointer(start: base, count: count)) {
      given.leave(base: base)
    }
    return try ArrayBuffer.encode(arrayBuffer, in: runtime)
  }

  
  public static func decode(_ value: borrowing JavaScriptBorrowedValue, in runtime: borrowing JavaScriptRuntime) throws -> RexcBuffer {
    let arrayBuffer = try ArrayBuffer.decode(value, in: runtime)
    let found = arrayBuffer.withUnsafeMutableBytes { given.block(at: $0) }
    guard let found else {
      throw RexcDecodeError.coded(code: "ERR_REXC_BUFFER_NOT_REXC", message: "This ArrayBuffer is not a RexcBuffer: pass one that a Rexc member returned")
    }
    let buffer = RexcBuffer(adopting: found)
    if buffer.isClosed {
      throw RexcDecodeError.coded(code: "ERR_REXC_BUFFER_CLOSED", message: "The RexcBuffer was closed")
    }
    return buffer
  }
}

#if REXC_EXPO_JSI
private typealias RexcExpoJsTaskFn = @convention(c) (UnsafeMutableRawPointer?) -> Void
private typealias RexcExpoJsPostFn = @convention(c) (
  UnsafeMutableRawPointer?,
  RexcExpoJsTaskFn,
  UnsafeMutableRawPointer?,
  RexcExpoJsTaskFn
) -> Void
private typealias RexcExpoJsReportFn = @convention(c) (
  UnsafeMutableRawPointer?,
  UnsafeMutableRawPointer,
  UnsafeRawPointer
) -> Void
private typealias RexcExpoJsReleaseHostFn = @convention(c) (UnsafeMutableRawPointer?) -> Void

@_silgen_name("rexc_expo_js_create")
private func rexc_expo_js_create() -> OpaquePointer

@_silgen_name("rexc_expo_js_attach_callbacks")
private func rexc_expo_js_attach_callbacks(
  _ bridge: OpaquePointer,
  _ runtimePointer: UnsafeMutableRawPointer,
  _ context: UnsafeMutableRawPointer?,
  _ post: RexcExpoJsPostFn?,
  _ report: RexcExpoJsReportFn?,
  _ release: RexcExpoJsReleaseHostFn?,
  _ outError: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Bool

@_silgen_name("rexc_expo_js_get")
private func rexc_expo_js_get(
  _ bridge: OpaquePointer,
  _ runtimePointer: UnsafeMutableRawPointer,
  _ name: UnsafePointer<CChar>,
  _ outObjectPointer: UnsafeMutableRawPointer,
  _ outError: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Bool

@_silgen_name("rexc_expo_js_has_module")
private func rexc_expo_js_has_module(_ name: UnsafePointer<CChar>) -> Bool

@_silgen_name("rexc_expo_js_module_names")
private func rexc_expo_js_module_names(
  _ outNames: UnsafeMutablePointer<UnsafeMutablePointer<UnsafePointer<CChar>>?>
) -> Int

@_silgen_name("rexc_expo_js_free_module_names")
private func rexc_expo_js_free_module_names(
  _ names: UnsafeMutablePointer<UnsafePointer<CChar>>?,
  _ count: Int
)

@_silgen_name("rexc_expo_js_close")
private func rexc_expo_js_close(_ bridge: OpaquePointer)

@_silgen_name("rexc_expo_js_destroy")
private func rexc_expo_js_destroy(_ bridge: OpaquePointer)

@_silgen_name("rexc_expo_js_free_string")
private func rexc_expo_js_free_string(_ str: UnsafeMutablePointer<CChar>?)

nonisolated private final class _RexcRustHostTarget: @unchecked Sendable {
  typealias ScheduleFn = @convention(c) (
    UnsafeMutableRawPointer,
    @convention(c) (UnsafeMutableRawPointer?) -> Void,
    UnsafeMutableRawPointer?,
    @convention(c) (UnsafeMutableRawPointer?) -> Void
  ) -> Void
  typealias ReportErrorFn = @convention(c) (UnsafeMutableRawPointer, UnsafeRawPointer) -> Void

  let schedulerPointer: UnsafeMutableRawPointer
  let scheduleFn: ScheduleFn
  let reportErrorFn: ReportErrorFn

  init(scheduler: AnyObject, scheduleFn: UnsafeRawPointer, reportErrorFn: UnsafeRawPointer) {
    self.schedulerPointer = Unmanaged.passRetained(scheduler).toOpaque()
    self.scheduleFn = unsafeBitCast(scheduleFn, to: ScheduleFn.self)
    self.reportErrorFn = unsafeBitCast(reportErrorFn, to: ReportErrorFn.self)
  }

  deinit {
    Unmanaged<AnyObject>.fromOpaque(schedulerPointer).release()
  }
}

nonisolated private final class _RexcRustRuntimeBridge: NSObject, _RexcRustModulesRuntime, @unchecked Sendable {
  private let bridge: OpaquePointer
  private let runtimePointer: UnsafeMutableRawPointer

  init(bridge: OpaquePointer, runtimePointer: UnsafeMutableRawPointer) {
    self.bridge = bridge
    self.runtimePointer = runtimePointer
    super.init()
  }

  deinit {
    rexc_expo_js_destroy(bridge)
  }

  @objc(materializeModuleNamed:intoObjectPointer:errorMessage:)
  func materializeModule(
    named name: String,
    intoObjectPointer objectPointer: UnsafeMutableRawPointer,
    errorMessage: AutoreleasingUnsafeMutablePointer<NSString?>
  ) -> Bool {
    var errorPtr: UnsafeMutablePointer<CChar>?
    let found = name.withCString { cName in
      rexc_expo_js_get(bridge, runtimePointer, cName, objectPointer, &errorPtr)
    }
    if let errorPtr {
      errorMessage.pointee = String(cString: errorPtr) as NSString
      rexc_expo_js_free_string(errorPtr)
      return false
    }
    return found
  }

  @objc
  func close() {
    rexc_expo_js_close(bridge)
  }
}

@objc(_RexcRustModulesBridge)
nonisolated public final class _RexcRustModulesBridge: NSObject, _RexcRustModulesProviding {
  @objc(createRuntimeForPointer:scheduler:scheduleFn:reportErrorFn:errorMessage:)
  public static func createRuntime(
    forPointer runtimePointer: UnsafeMutableRawPointer,
    scheduler: AnyObject?,
    scheduleFn: UnsafeRawPointer?,
    reportErrorFn: UnsafeRawPointer?,
    errorMessage: AutoreleasingUnsafeMutablePointer<NSString?>
  ) -> _RexcRustModulesRuntime? {
    guard let scheduler, let scheduleFn, let reportErrorFn else {
      errorMessage.pointee = "Rexc Rust modules require an async JavaScript scheduler and error reporter"
      return nil
    }
    let bridge = rexc_expo_js_create()
    let target = _RexcRustHostTarget(
      scheduler: scheduler,
      scheduleFn: scheduleFn,
      reportErrorFn: reportErrorFn
    )
    let hostContext = Unmanaged.passRetained(target).toOpaque()
    let postFn: RexcExpoJsPostFn = { hostContext, run, taskContext, destroy in
      guard let hostContext else {
        return
      }
      let target = Unmanaged<_RexcRustHostTarget>.fromOpaque(hostContext).takeUnretainedValue()
      target.scheduleFn(target.schedulerPointer, run, taskContext, destroy)
    }
    let reportFn: RexcExpoJsReportFn = { hostContext, rtPointer, jsErrorPointer in
      guard let hostContext else {
        return
      }
      let target = Unmanaged<_RexcRustHostTarget>.fromOpaque(hostContext).takeUnretainedValue()
      target.reportErrorFn(rtPointer, jsErrorPointer)
    }
    let releaseFn: RexcExpoJsReleaseHostFn = { hostContext in
      guard let hostContext else {
        return
      }
      Unmanaged<_RexcRustHostTarget>.fromOpaque(hostContext).release()
    }
    var errorPtr: UnsafeMutablePointer<CChar>?
    let attached = rexc_expo_js_attach_callbacks(
      bridge,
      runtimePointer,
      hostContext,
      postFn,
      reportFn,
      releaseFn,
      &errorPtr
    )
    if let errorPtr {
      errorMessage.pointee = String(cString: errorPtr) as NSString
      rexc_expo_js_free_string(errorPtr)
    }
    guard attached else {
      rexc_expo_js_destroy(bridge)
      return nil
    }
    return _RexcRustRuntimeBridge(bridge: bridge, runtimePointer: runtimePointer)
  }

  @objc(hasModuleNamed:)
  public static func hasModule(named name: String) -> Bool {
    name.withCString { rexc_expo_js_has_module($0) }
  }

  @objc(getModuleNames)
  public static func getModuleNames() -> [String] {
    var namesPtr: UnsafeMutablePointer<UnsafePointer<CChar>>?
    let count = rexc_expo_js_module_names(&namesPtr)
    guard count > 0, let namesPtr else {
      return []
    }
    defer {
      rexc_expo_js_free_module_names(namesPtr, count)
    }
    return (0..<count).map { String(cString: namesPtr[$0]) }
  }
}
#endif
#endif
