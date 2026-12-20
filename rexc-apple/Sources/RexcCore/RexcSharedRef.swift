import Foundation
#if canImport(ExpoModulesCore)
import ExpoModulesCore
#endif

// Platform objects (DESIGN.md, "Platform objects"): a `@Rexc` member, closure or event that declares Expo's
// `SharedRef<T>` passes Rust a reference to `ref`, the object it carries, for any class `T`. In the call's buffer the
// object is its pointer, an Int64, after a presence byte when optional; arguments and payloads are lent, results
// are given (`RexcHandles`). Swift wraps an object Rust hands over in a new `SharedRef<T>`.

#if !canImport(ExpoModulesCore)
/// Expo's `SharedRef<RefType>`: a native object held by reference. With expo-modules-core it is Expo's own class, which
/// JavaScript also receives; without it, only Rust takes one.
open class SharedRef<RefType>: @unchecked Sendable {
  /// The object it carries, which is what crosses to Rust.
  public let ref: RefType

  public init(_ ref: RefType) {
    self.ref = ref
  }
}
#endif


extension SharedRef: RexcEncodable where RefType: AnyObject {
  /// The object's pointer: +0 into a lending writer (the caller keeps `self` for the call), +1 into a giving one.
  @inlinable
  public func rexcEncode(into writer: inout RexcWriter) {
    let pointer = writer.handles == .given
      ? Unmanaged.passRetained(ref).toOpaque()
      : Unmanaged.passUnretained(ref).toOpaque()
    writer.writeFixed(Int64(Int(bitPattern: pointer)))
  }
}

/// A `SharedRef<T>` read from a buffer: the generated code decodes one through it, since Expo's `SharedRef` is an open
/// class that can't take an initializer requirement.
public struct _RexcRef<T: AnyObject>: RexcDecodable {
  public let value: SharedRef<T>

  @inlinable
  public init(rexcFrom reader: inout RexcReader) throws(RexcDecodeError) {
    value = SharedRef(try _rexcReadObject(&reader, as: T.self))
  }
}

/// A `SharedRef<T>?` read from a buffer: a presence byte, then the object.
public struct _RexcOptionalRef<T: AnyObject>: RexcDecodable {
  public let value: SharedRef<T>?

  @inlinable
  public init(rexcFrom reader: inout RexcReader) throws(RexcDecodeError) {
    value = try reader.readFixed(UInt8.self) == 0 ? nil : SharedRef(try _rexcReadObject(&reader, as: T.self))
  }
}

/// Reads an object pointer, takes Swift's own reference to it (adopting a given one), and checks its class: an object
/// of another class fails with Expo's `ERR_ARGUMENT_CAST` before the member runs. A Core Foundation `T` can't be
/// checked (Swift's cast to one always succeeds).
@inlinable
func _rexcReadObject<T: AnyObject>(_ reader: inout RexcReader, as type: T.Type) throws(RexcDecodeError) -> T {
  let bits = try reader.readFixed(Int64.self)
  guard let pointer = UnsafeRawPointer(bitPattern: Int(bits)) else {
    throw RexcDecodeError.invalid("a SharedRef pointer was null")
  }
  let unmanaged = Unmanaged<AnyObject>.fromOpaque(pointer)
  let object = reader.handles == .given ? unmanaged.takeRetainedValue() : unmanaged.takeUnretainedValue()
  guard let typed = object as? T else {
    throw RexcDecodeError.coded(
      code: "ERR_ARGUMENT_CAST",
      message: "Rexc: a SharedRef<\(T.self)> was given an object of class \(Swift.type(of: object))"
    )
  }
  return typed
}

@inlinable
public func _rexcDirectSharedRef<T: AnyObject>(
  _ raw: UnsafeMutableRawPointer?,
  as _: T.Type
) throws(RexcDecodeError) -> SharedRef<T> {
  guard let raw else {
    throw RexcDecodeError.invalid("a SharedRef pointer was null")
  }
  let object = Unmanaged<AnyObject>.fromOpaque(raw).takeUnretainedValue()
  guard let typed = object as? T else {
    throw RexcDecodeError.coded(
      code: "ERR_ARGUMENT_CAST",
      message: "Rexc: a SharedRef<\(T.self)> was given an object of class \(Swift.type(of: object))"
    )
  }
  return SharedRef(typed)
}

@inlinable
public func _rexcDirectOptSharedRef<T: AnyObject>(
  _ raw: UnsafeMutableRawPointer?,
  as _: T.Type
) throws(RexcDecodeError) -> SharedRef<T>? {
  guard let raw else { return nil }
  return try _rexcDirectSharedRef(raw, as: T.self)
}

@inlinable
public func _rexcDirectSharedRefToRaw<T: AnyObject>(_ ref: SharedRef<T>) -> UnsafeMutableRawPointer? {
  Unmanaged.passRetained(ref.ref).toOpaque()
}

@inlinable
public func _rexcDirectOptSharedRefToRaw<T: AnyObject>(_ ref: SharedRef<T>?) -> UnsafeMutableRawPointer? {
  ref.map { Unmanaged.passRetained($0.ref).toOpaque() }
}
