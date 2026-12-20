# Plan

Work not done yet, as designs. [docs/STATUS.md](docs/STATUS.md) lists what is done and how it was checked. The
stages still ahead in [REXC.md](REXC.md) section 13 (S7 closures, and S8's objects implemented by the platforms) are
specified there; this file
holds the rest, and the detail of S7's record closure arguments.

## Android

Records as closure arguments without boxing, for closures called every frame at 120 Hz.

### Record closure arguments (REXC.md stage S7)

**Today.** A closure of primitives only crosses without boxing: a Kotlin `fun interface` of `Int`, `Long`, `Float`,
`Double` and `Boolean` calls Rust with 64-bit slots (0 bytes a call; WRITING-A-MODULE.md, section 7). A closure that
takes a record, such as `(KeyEvent) -> Boolean`, still goes through a Kotlin `FunctionN`: its `invoke(Any?)` boxes
the result, and the arguments go through the thread's binary buffer (16 bytes and about 170 ns a call on an emulator).

**Design.** A `fun interface` whose method takes `@Record`s and primitives gets the same descriptor factory, with the
records written into the thread's binary buffer by their generated codec and the primitives in slots: one static
native method `(RustFunction, pointer, slots..., length)`, no `Any?` and no boxed result. The Rust side decodes the
records as a closure does today; only the Kotlin side of the call changes.

### Extern types in the caller API

An opt-in mapping that lets Rust's caller API use a type the app already has instead of the declared struct, as an
attribute on the declaration (not yet in REXC.md section 5):

```rust
#[derive(rexc::Record)]
#[rexc(extern = "glam::Vec2", codec = "crate::codecs::Vec2Codec")]
pub struct Point {
    pub x: f32,
    pub y: f32,
}
```

- **Codec requirement.** The macro does not know the Rust type's layout, so the mapping names a codec type that
  implements `rexc::Encode` and `rexc::Decode` for the record's wire layout (fields in declaration order, Expo's binary
  format). The macro emits a compile-time assertion that the codec's declared canonical text (`const CANONICAL: &str`)
  equals the record's, so a record that changes fails to build rather than misreads.
- **The platforms are unchanged.** Kotlin, Swift and TypeScript see the declared record; the mapping replaces only
  the Rust type in the caller API and the mock.
- Opt-in per record, never inferred.

### Platform objects on Bun and Node

Swift passes `SharedRef<T>` to Rust (DESIGN.md, "Platform objects"), but the Node half has no form for one: such a
member throws `ERR_REXC_NOT_ON_NODE`, and such an event isn't delivered there. A form would wrap the object in a
JavaScript object that holds one retain and releases it in its finalizer.

### JavaScript access to buffer memory

On Android, Expo Modules 2.0 v0.3.2 has no `ArrayBuffer`: a `RexcBuffer` reaches JavaScript as an opaque shared object.
What Expo would need: a JSI `MutableBuffer` over a direct `ByteBuffer`, a converter that returns it as an
`ArrayBuffer`, and Hermes `NativeState` to recover it on the way back. On Apple, Hermes V1 copies an `ArrayBuffer` that
JavaScript passes to native code (`tryGetMutableBuffer` returns null and there is no fallback), so JavaScript can read
and write a `RexcBuffer` but cannot hand it back; Rexc refuses a foreign `ArrayBuffer` with `ERR_REXC_BUFFER_NOT_REXC`
instead of copying. Both wait for Expo; Rexc will not add its own JavaScript mechanism.

### Views under `@RexcModule`

An implementing class may declare views as an Expo module does, but a view's props and functions are JavaScript-only.
Design: a view function declared in the module's trait is exposed to Rust with the view's tag as the first argument,
resolved on the main thread; view props stay JavaScript-only. Not started on either platform.

## Apple

### Main-actor calls from Bun and Node

The Node half calls from the JavaScript thread, which is the main thread, so a sync `@MainActor` member runs in place
and an async one starts on the main actor at once (`Task.immediate` on macOS 26 and later). Measured from Bun with the main run loop pumped, an async `@MainActor` member
that does not suspend took 35.4 µs (19.2–103) when Rexc awaited `MainActor.run` from a global-executor task, against
NodeSwift's 13.2 µs; started on the main actor directly it takes 1.96 µs, against NodeSwift's 12.0 µs (docs/STATUS.md). What remains for a member that
suspends: its continuation is a main-queue job, and the host must drain the main queue while JavaScript waits; Bun and
Node do not, so the host pumps it from a timer. Integrating the main queue with the host's event loop would remove
that latency.

### Two Rexc libraries in one process

Two Swift dynamic libraries that each link `RexcCore` statically give the process two copies of RexcCore's
Objective-C classes; the Objective-C runtime warns, and which copy a lookup finds is undefined. Design: ship `RexcCore`
as one dynamic library that every Rexc library links, or rename its Objective-C classes per library with a
compile-time prefix.

### Release builds and `-internalize-at-link`

Swift marks public symbols, including the `@c` vtables, as not dead-strippable. Without `-Xfrontend
-internalize-at-link`, every module's thunks stay in a release binary. The RexcCore podspec and autolinking's
`rexc_module_dependencies` (`hosts/node/apple/rexc_modules.rb`) set it; a manually integrated pod (docs/INTEGRATING.md)
and a SwiftPM target still add it by hand. To do: document it for SwiftPM, or emit the vtables so they need no flag.

### Swift unions in JavaScript, Bun and Node

A `@RexcUnion` with a tag or a case of two or more values has no JavaScript form under Expo (`ERR_REXC_NOT_IN_JAVASCRIPT`),
and the Node half passes no union (`ERR_REXC_NOT_ON_NODE`). To do: Android's JavaScript shape (a tag as its name, one
value as itself, a record case as an object) in both, and union types in `rexc-node-types`.

## Bun and Node

### Closures and buffers on the Node half

The Swift Node half has no form for closures or `RexcBuffer`s: such a member still exists, so the add-on builds, but
calling it throws `ERR_REXC_NOT_ON_NODE` (`rexc-apple/Sources/RexcMacrosCore/RexcNodeMacros.swift`).
