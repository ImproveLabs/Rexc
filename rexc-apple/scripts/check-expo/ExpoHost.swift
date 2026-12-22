// The parts of expo-modules-core's lifecycle that touch a module, played against the stand-in core of
// `check-expo.mjs`, and exported to C so that the Rust test `tests/expo_host.rs` drives JavaScript and
// Rust in one process: an app context creates the modules that the generated provider lists (as
// `ModuleRegistry.register(moduleType:)` does), decorates their JavaScript objects, calls their
// functions, reports listeners (as `EventListeners` does), and is destroyed on a reload.

import ExpoModulesCore
import Foundation
import RexcAppleFixture
import RexcCore
import RexcCoreC


final class ExpoHost: @unchecked Sendable {
  let runtime = JavaScriptRuntime()
  let appContext: AppContext
  var modules: [String: any AnyModule] = [:]
  var objects: [String: JSObjectStorage] = [:]

  init() {
    appContext = AppContext(runtime: runtime)
    for type in providedModules() {
      let module = registerModule(type, appContext: appContext)
      let runtime = self.runtime
      objects[type._jsName] = JavaScriptActor.assumeIsolated {
        let object = runtime.createObject()
        try! module._decorateModule(object: object, in: runtime)
        return object.storage
      }
      modules[type._jsName] = module
      // As the real core's module native state: while this app context binds a `Module` subclass, its listening hooks
      // are this context's.
      if let base = module as? BaseModule, base._eventDispatcher._listening != nil {
        base._eventDispatcher._boundHooks = { [weak module] event, isListening in
          if isListening { module?.didStartListening(event: event) } else { module?.didStopListening(event: event) }
        }
        boundDispatchers.append(base._eventDispatcher)
      }
    }
  }

  private var boundDispatchers: [EventDispatcher] = []
  private var javaScriptListeners: [String: Int] = [:]

  /// A JavaScript listener added or removed, as Expo's `ModuleEventEmitterNativeState.listeningDidChange` reports it:
  /// through Rexc's gate when the module has one (a `Module` subclass), else straight to the module's hooks.
  func listen(_ name: String, _ event: String, _ isListening: Bool) {
    let module = modules[name]!
    javaScriptListeners["\(name).\(event)", default: 0] += isListening ? 1 : -1
    if let base = module as? BaseModule, let gate = base._eventDispatcher._listening, !gate(event, isListening) {
      return
    }
    if isListening { module.didStartListening(event: event) } else { module.didStopListening(event: event) }
  }

  deinit {
    // The runtime goes away: as the real holder ends its event target, and its listeners leave without removeListener.
    for dispatcher in boundDispatchers {
      dispatcher._boundHooks = nil
    }
    for (key, count) in javaScriptListeners where count > 0 {
      let parts = key.split(separator: ".", maxSplits: 1).map(String.init)
      if let base = modules[parts[0]] as? BaseModule, let gate = base._eventDispatcher._listening {
        for _ in 0..<count { _ = gate(parts[1], false) }
      }
    }
  }

  func call(_ module: String, _ function: String, _ arguments: [JSStorage]) throws -> JSStorage {
    let body = objects[module]!.hostFunctions[function]!
    let runtime = self.runtime
    return try JavaScriptActor.assumeIsolated {
      let slot = JavaScriptValue.Slot()
      try body(JavaScriptBorrowedValue(storage: .undefined), JavaScriptValuesBuffer(arguments), slot, runtime)
      return slot.takeStorage()
    }
  }
}

private func string(_ storage: JSStorage) -> String {
  switch storage {
  case .undefined: return "undefined"
  case .null: return "null"
  case .bool(let value): return "\(value)"
  case .number(let value): return "\(value)"
  case .string(let value): return "'\(value)'"
  case .array(let values): return "[\(values.map(string).joined(separator: ", "))]"
  case .object(let object): return "{\(object.properties.keys.sorted().map { "\($0): \(string(object.properties[$0]!))" }.joined(separator: ", "))}"
  }
}

@c(rexc_check_expo_start)
public func rexc_check_expo_start() -> UnsafeMutableRawPointer {
  Unmanaged.passRetained(ExpoHost()).toOpaque()
}

/// Destroys the app context, as a reload does: Expo drops its modules (the adapters) and the runtime.
@c(rexc_check_expo_stop)
public func rexc_check_expo_stop(_ host: UnsafeMutableRawPointer) {
  Unmanaged<ExpoHost>.fromOpaque(host).release()
}

/// Calls `module.function(argument)` from JavaScript; the result as JavaScript would print it.
@c(rexc_check_expo_call)
public func rexc_check_expo_call(
  _ host: UnsafeMutableRawPointer,
  _ function: UnsafePointer<CChar>,
  _ argument: UnsafePointer<CChar>?
) -> UnsafeMutablePointer<CChar> {
  rexc_check_expo_call_module(host, nil, function, argument)
}

/// Calls `module.function(argument)` from JavaScript, on the named module.
@c(rexc_check_expo_call_module)
public func rexc_check_expo_call_module(
  _ host: UnsafeMutableRawPointer,
  _ module: UnsafePointer<CChar>?,
  _ function: UnsafePointer<CChar>,
  _ argument: UnsafePointer<CChar>?
) -> UnsafeMutablePointer<CChar> {
  let host = Unmanaged<ExpoHost>.fromOpaque(host).takeUnretainedValue()
  let arguments: [JSStorage] = argument.map { [.string(String(cString: $0))] } ?? []
  do {
    return strdup(string(try host.call(module.map { String(cString: $0) } ?? "Clipboard", String(cString: function), arguments)))
  } catch {
    return strdup("threw \(error)")
  }
}

/// JavaScript gets the same Rexc buffer twice, as two ArrayBuffers, and the first is collected: what handing the second
/// back gives, then how many blocks are left once it is collected too.
@c(rexc_check_expo_same_buffer_twice)
public func rexc_check_expo_same_buffer_twice(_ host: UnsafeMutableRawPointer) -> UnsafeMutablePointer<CChar> {
  let host = Unmanaged<ExpoHost>.fromOpaque(host).takeUnretainedValue()
  do {
    _ = try host.call("RexcBuffers", "freshFrame", [])
    let blocks = rexc_buffer_live_blocks()
    guard case .number(let first) = try host.call("RexcBuffers", "frame", []),
          case .number(let second) = try host.call("RexcBuffers", "frame", []) else { return strdup("no buffer") }
    ArrayBuffer.collect(first)
    let given = (try? host.call("RexcBuffers", "take", [.number(second)])).map { _ in "taken" } ?? "refused"
    ArrayBuffer.collect(second)
    return strdup("\(given), \(rexc_buffer_live_blocks() - blocks) left")
  } catch {
    return strdup("threw \(error)")
  }
}

/// A JavaScript listener added (`true`) or removed, as Expo's `EventListeners` reports it to the module.
@c(rexc_check_expo_listen)
public func rexc_check_expo_listen(_ host: UnsafeMutableRawPointer, _ event: UnsafePointer<CChar>, _ listening: Bool) {
  Unmanaged<ExpoHost>.fromOpaque(host).takeUnretainedValue().listen("Clipboard", String(cString: event), listening)
}

/// A JavaScript listener of the named module added or removed.
@c(rexc_check_expo_listen_module)
public func rexc_check_expo_listen_module(
  _ host: UnsafeMutableRawPointer,
  _ module: UnsafePointer<CChar>,
  _ event: UnsafePointer<CChar>,
  _ listening: Bool
) {
  Unmanaged<ExpoHost>.fromOpaque(host).takeUnretainedValue().listen(String(cString: module), String(cString: event), listening)
}

/// Whether the module that this app context registered under the name is the instance that the Rexc registry owns
/// (for a `Module` subclass), and the app context it holds now is this host's.
@c(rexc_check_expo_counter_is_shared)
public func rexc_check_expo_counter_is_shared(_ host: UnsafeMutableRawPointer) -> Bool {
  let host = Unmanaged<ExpoHost>.fromOpaque(host).takeUnretainedValue()
  guard let registered = host.modules["Counter"] as? Counter, let owned = RexcRegistry.shared.existingInstance(of: Counter.self) else {
    return false
  }
  return registered === owned && owned.appContext === host.appContext
}

/// How many `Counter` instances the Rexc registry has created in this process.
@c(rexc_check_expo_counter_creations)
public func rexc_check_expo_counter_creations() -> Int {
  RexcRegistry.shared.creationCount(of: Counter.self)
}

/// The events that reached this host's JavaScript, one per line.
@c(rexc_check_expo_events)
public func rexc_check_expo_events(_ host: UnsafeMutableRawPointer) -> UnsafeMutablePointer<CChar> {
  strdup(Unmanaged<ExpoHost>.fromOpaque(host).takeUnretainedValue().appContext.emittedEvents.joined(separator: "\n"))
}

/// How many `Clipboard` instances the Rexc registry has created in this process.
@c(rexc_check_expo_creations)
public func rexc_check_expo_creations() -> Int {
  RexcRegistry.shared.creationCount(of: Clipboard.self)
}

@c(rexc_check_free)
public func rexc_check_free(_ pointer: UnsafeMutablePointer<CChar>) {
  free(pointer)
}

/// The JavaScript names of the modules that this host's app context registered.
@c(rexc_check_expo_modules)
public func rexc_check_expo_modules(_ host: UnsafeMutableRawPointer) -> UnsafeMutablePointer<CChar> {
  strdup(Unmanaged<ExpoHost>.fromOpaque(host).takeUnretainedValue().modules.keys.sorted().joined(separator: ","))
}
