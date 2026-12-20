// The declarations of the Rexc macros. Each has two variants, chosen when RexcCore compiles: with
// expo-modules-core, the implementation emits Expo's own expansion (by calling Expo's macro code)
// plus the Rust half; without it, only the Rust half. The variant is the implementation type, so the
// macro code always knows which half to emit, in every role.

#if canImport(ExpoModulesCore)
// A module file imports only RexcCore: with Expo, Expo's names (AnyModule, AppContext, JavaScriptValue…) that the
// expansion and `@JS` members use come with it.
@_exported import ExpoModulesCore

/// Binds a Spec: the protocol Rexc generates from a module declared in Rust (REXC.md, Appendix A). It implements the
/// events (the emit functions and the listener hooks' defaults) and generates, from the requirements, the Rust half
/// (the vtable and one C thunk per member, calling `implementation`), Expo's JavaScript half (Expo's own expansion of
/// the requirements, without the `rs` ones) and, without Expo, the Bun and Node half under `REXC_NODE`.
@attached(extension, names: arbitrary)
@attached(peer, names: prefixed(_rexcSpec_), prefixed(_rexcNode_))
public macro RexcSpec(
  name: String,
  implementation: AnyObject.Type,
  fingerprints: [String: String],
  events: [String] = [],
  observed: [String] = [],
  installed: [String] = [],
  rs: [String] = [],
  js: [String] = [],
  rsModule: Bool = false,
  jsModule: Bool = false
) = #externalMacro(module: "RexcMacros", type: "RexcExpoSpecMacro")

/// The class that implements a Spec: `@RexcModule public final class X: XSpec`. It is an Expo module whose JavaScript
/// object binds the Spec's members and then the class's own `@JS` members, registered with Rexc so that Rust and every
/// JavaScript runtime share its one instance.
@attached(
  member,
  names: named(_jsName),
  named(_classTypes),
  named(_viewTypes),
  named(appContext),
  named(init),
  named(_decorateModule),
  named(_assertTypesConformance),
  named(_rexcEvents),
  named(_rexcInstalled),
  named(_rexcAttach),
  named(_RexcExpoModule),
  named(_rexcCreate),
  named(_rexcConnect)
)
@attached(memberAttribute)
@attached(extension, conformances: AnyModule, Sendable, RexcExpoAttachable, _SharedInstanceModule)
@attached(peer, names: prefixed(_rexcVTable_))
public macro RexcModule(
  classes: [Any.Type] = [],
  views: [Any.Type] = []
) = #externalMacro(module: "RexcMacros", type: "RexcExpoModuleMacro")

/// Not a Rexc attribute any more: a member Rust calls is declared in Rust, and its Spec's requirement is implemented
/// here. The macro reports that.
@attached(peer)
public macro Rexc(_ arguments: Any...) = #externalMacro(module: "RexcMacros", type: "RexcMemberMacro")

/// `@Record`, plus the binary encoding that Rust reads and writes.
@attached(
  member,
  names: named(_assertTypesConformance),
  named(init),
  named(from),
  named(toDictionary),
  named(toObject),
  named(_PropNames),
  named(decode),
  named(encode),
  named(_rexcContiguousStride),
  named(_rexcContiguousDecodeStride),
  named(rexcEncode)
)
@attached(extension, conformances: Record, RexcEncodable, RexcDecodable, Sendable)
public macro RexcRecord() = #externalMacro(module: "RexcMacros", type: "RexcExpoRecordMacro")

/// `@Union`, plus the binary encoding that Rust reads and writes (an Int32 case index, then the case's value).
@attached(
  member,
  names: named(_assertTypesConformance),
  named(decodableKinds),
  named(decode),
  named(encode),
  named(`as`),
  named(_payloadTypeName),
  named(init),
  named(rexcEncode)
)
@attached(extension, conformances: JavaScriptDecodable, JavaScriptEncodable, RexcEncodable, RexcDecodable, Sendable)
public macro RexcUnion() = #externalMacro(module: "RexcMacros", type: "RexcExpoUnionMacro")

#else

/// Binds a Spec: the protocol Rexc generates from a module declared in Rust (REXC.md, Appendix A). It implements the
/// events (the emit functions and the listener hooks' defaults) and generates, from the requirements, the Rust half
/// (the vtable and one C thunk per member, calling `implementation`), Expo's JavaScript half (Expo's own expansion of
/// the requirements, without the `rs` ones) and, without Expo, the Bun and Node half under `REXC_NODE`.
@attached(extension, names: arbitrary)
@attached(peer, names: prefixed(_rexcSpec_), prefixed(_rexcNode_))
public macro RexcSpec(
  name: String,
  implementation: AnyObject.Type,
  fingerprints: [String: String],
  events: [String] = [],
  observed: [String] = [],
  installed: [String] = [],
  rs: [String] = [],
  js: [String] = [],
  rsModule: Bool = false,
  jsModule: Bool = false
) = #externalMacro(module: "RexcMacros", type: "RexcSpecMacro")

/// The class that implements a Spec: `@RexcModule public final class X: XSpec`, registered with Rexc.
@attached(member, names: named(init), named(_rexcEvents), named(_rexcInstalled), named(_rexcCreate))
@attached(extension, conformances: Sendable)
@attached(peer, names: prefixed(_rexcVTable_))
public macro RexcModule() = #externalMacro(module: "RexcMacros", type: "RexcModuleMacro")

/// Not a Rexc attribute any more: a member Rust calls is declared in Rust, and its Spec's requirement is implemented
/// here. The macro reports that.
@attached(peer)
public macro Rexc(_ arguments: Any...) = #externalMacro(module: "RexcMacros", type: "RexcMemberMacro")

@attached(
  member,
  names: named(init),
  named(_rexcContiguousStride),
  named(_rexcContiguousDecodeStride),
  named(rexcEncode)
)
// spike/node-host: the implementation adds the Node half's conformance (RexcNodeMacros.swift).
@attached(
  extension,
  conformances: RexcEncodable, RexcDecodable, Sendable, RexcNodeRepresentable,
  names: named(init), named(_rexcNodeDecode), named(_rexcNodeEncode)
)
public macro RexcRecord() = #externalMacro(module: "RexcMacros", type: "RexcNodeRecordMacro")

/// An enum whose cases may carry values, crossing to Rust as an Int32 case index, then the case's values: a tag carries
/// none, `case circle(Double)` its one value, `case segment(from: Point, to: Point)` its labeled values as a record's
/// fields. Bun and Node can't pass one yet (`ERR_REXC_NOT_ON_NODE`).
@attached(member, names: named(init), named(rexcEncode))
@attached(
  extension,
  conformances: RexcEncodable, RexcDecodable, Sendable, RexcNodeRepresentable,
  names: named(_rexcNodeDecode), named(_rexcNodeEncode)
)
public macro RexcUnion() = #externalMacro(module: "RexcMacros", type: "RexcUnionMacro")

#endif
