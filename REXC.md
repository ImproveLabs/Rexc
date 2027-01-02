# Rexc design spec: modules declared in Rust

**Status: stages S0 to S6 have landed, and so have objects implemented in Rust (section 16); S7 and objects
implemented by the platforms (S8, section 5.9) are not started (section 13).** This document is the contract for a module's shape: the declaration language, what is
generated from it and the checks. [DESIGN.md](DESIGN.md) describes the runtime beneath it and points here for the
rest.

## 1. Summary

A crate's Rexc modules can live in any feature-named `.rs` file reachable from the crate root (by convention often
`src/rexc.rs`, or pinned to a single filename via optional `[package.metadata.rexc] module-file` /
`[workspace.metadata.rexc] module-file`). Platform modules are traits; Rust implementations are `impl` blocks (section 16).

```rust
// src/lib.rs
mod rexc;
pub use rexc::*;
```

```rust
// src/rexc.rs
#[rexc::module(kotlin = "dev.example.counter.CounterModule", swift = "Counter")]
pub trait Counter {
    /// Adds two numbers.
    fn add(&self, a: i32, b: i32) -> i32;
}
```

From it Rexc produces everything else:

```text
                         Rust declaration (source of truth)
                  #[rexc::module] traits, #[derive(rexc::Record)] types
                                      |
          +---------------------------+----------------------------+
          |                           |                            |
   expanded by rustc           rexc-codegen (reads Rust only, no Kotlin or Swift compile)
          |                           |                            |
   Rust caller API,            generated/android/kotlin       generated/ios/swift    generated/typescript
   mocks, codecs               CounterSpec.kt, types          CounterSpec.swift      Counter.gen.ts
   (nothing checked in)        (abstract Expo module)         (protocol)             (types)
                                      |                            |
                               class CounterModule            final class Counter
                                 : CounterSpec()                : CounterSpec
                               (hand-written bodies)          (hand-written bodies)
```

- **Rust** needs no generation step. `#[rexc::module]` expands into the typed caller API and its mock, and
  `#[derive(rexc::Record)]` and its siblings into the codecs. Editing a declaration and running `cargo test` is the
  whole loop.
- **Kotlin and Swift** get a **Spec**: a generated abstract class (Kotlin) or protocol (Swift) with one member per
  declared member, in the form of an Expo Modules 2.0 module with the bodies left out. The hand-written class
  implements the Spec and nothing else: no `@Rexc`, no annotation to forget, no signature to keep in step. A member
  that is missing or has the wrong type does not compile.
- **TypeScript** gets generated types for the same module.
- **JavaScript and Rust still call one instance.** The runtime of DESIGN.md stays: one instance per process, Expo's
  binding for Hermes, the generated Node half for Bun and Node, and Rust calling with no JavaScript engine in the
  process.

## 2. Goals and non-goals

Goals:

1. **One source of truth.** A module's members, events and types are written once. Kotlin, Swift, TypeScript and the
   Rust caller API cannot disagree, because three of them are generated from the fourth.
2. **Nothing to forget.** The Spec carries every binding detail. An implementation is plain `override`s (Kotlin) or
   protocol conformance (Swift). The compiler of each language enforces completeness.
3. **Generation without a platform toolchain.** `rexc-codegen` reads Rust source and writes text. It does not compile
   Kotlin, run Gradle, build Swift or scan Swift sources. It runs in well under a second per crate.
4. **Errors at the declaration.** Every shape Rexc can't express is a compile error that points at the Rust line, with
   a code and a fix. No runtime failure, and no explanatory comment in generated code, stands in for an error.
5. **Expo stays Expo.** A Spec is an Expo module. Anything an Expo module class may contain (JavaScript-only `@JS`
   members, views, lifecycle hooks) is still allowed in the implementing class, and an app's other Expo modules are
   untouched.
6. **The same call cost.** A call through a Spec costs what a call to a class-first `@Rexc` member costs today
   (docs/STATUS.md): the Spec changes where the binding is described, not the path a call takes.

Non-goals:

- Replacing Expo's JSI binding for Kotlin and Swift. Only Rust implementations use Rexc's fixed bridge.
- Requiring Rust implementations of platform modules. Traits keep their Kotlin and Swift bodies.
- Hiding platform differences. A member may exist on one platform only, and says so (section 5.2).
- Compatibility with class-first modules. Rexc is alpha: each stage replaces the old shape outright, existing modules
  are converted in one pass, and nothing is built or kept working for their sake (section 13).

## 3. Where the design comes from

| From | What Rexc takes | What Rexc does differently |
| --- | --- | --- |
| Nitro Modules | The Spec: a generated abstract class or protocol that the implementation extends, which carries the binding so the implementation cannot get it wrong. One committed `generated/` folder. The declaration names the implementing class. Every Swift requirement `throws`, so an implementation chooses whether it can fail. | The source is Rust, not TypeScript. Rust is also a caller, with no JavaScript runtime. Modules are singletons created before any runtime exists, and events are first-class. JavaScript goes through Expo's binding, not a new JSI layer. |
| Expo Modules 2.0 | The form of the Spec and of the implementation: an annotated `Module` class, `@Event` properties, `suspend` and `async` for asynchronous members, `@Record`, `@Union` and `Enumerable` types, `SharedRef<T>`, coded errors, Expo's binary format, Expo's registration. | The annotated class is generated, not written. Members are callable from any thread and from Rust. |
| Rexc before this spec (class-first) | The runtime: one instance for three callers, one codec, `rexc::Result` and `rexc::AsyncCall`, `rexc::Bound`, drift checks at bind, mocks, `RexcBuffer`, `SharedRef` ownership rules, per-activity state, the Node half. Types declared in Rust already generate Kotlin and Swift. | The direction of generation is reversed for members and events, and both platforms are generated from one declaration instead of being compared after the fact. |

## 4. One module, end to end

### 4.1 The declaration (hand-written Rust)

Use the same `src/lib.rs` declarations and re-export as in section 1.

```rust
// src/rexc.rs
/// One change of the count.
#[derive(Debug, Clone, PartialEq, rexc::Record)]
pub struct Tick {
    pub count: i64,
    pub label: String,
}

/// A counter the platform keeps.
#[rexc::module(kotlin = "dev.example.counter.CounterModule", swift = "Counter")]
pub trait Counter {
    /// Adds two numbers.
    fn add(&self, a: i32, b: i32) -> i32;

    /// Adds `step` to the count, reports it through `ticked`, and returns the new count.
    fn increment(&self, step: i64) -> i64;

    /// The count once `delay_ms` milliseconds have passed.
    async fn settle(&self, delay_ms: i64) -> i64;

    /// Sent after every increment.
    #[rexc(event)]
    fn ticked(tick: Tick);
}
```

### 4.2 Calling it (hand-written Rust, unchanged from class-first)

```rust
fn run() -> rexc::Result<()> {
    let counter = Counter::try_get()?;                       // rexc::Bound<Counter>
    let sum = counter.add(1, 2)?;                            // rexc::Result<i32>
    let _subscription = counter.on_ticked(|tick: rexc::Result<Tick>| {
        if let Ok(tick) = tick {
            println!("{} {}", tick.count, tick.label);
        }
    })?;
    counter.increment(sum as i64)?;
    let settled = rexc::block_on(counter.settle(10))?;        // rexc::AsyncCall<i64>, already started
    assert_eq!(settled, 3);
    Ok(())
}
```

### 4.3 The Kotlin Spec (generated) and its implementation (hand-written)

```kotlin
// generated/android/kotlin/dev/example/counter/CounterSpec.kt
// Generated by Rexc from counter::Counter (src/rexc.rs). Do not edit.
package dev.example.counter

/** A counter the platform keeps. */
@RexcSpec(name = "Counter")
abstract class CounterSpec : Module() {
  /** Adds two numbers. */
  @Rexc abstract fun add(a: Int, b: Int): Int

  /** Adds [step] to the count, reports it through [onTicked], and returns the new count. */
  @Rexc abstract fun increment(step: Long): Long

  /** The count once [delayMs] milliseconds have passed. */
  @Rexc abstract suspend fun settle(delayMs: Long): Long

  /** Sent after every increment. */
  @Event val onTicked = event<Tick>()
}
```

```kotlin
// hand-written
@RexcModule
class CounterModule : CounterSpec() {
  private val count = AtomicLong()

  override fun add(a: Int, b: Int): Int = a + b

  override fun increment(step: Long): Long =
    count.addAndGet(step).also { onTicked.emit(Tick(it, "increment")) }

  override suspend fun settle(delayMs: Long): Long {
    delay(delayMs)
    return count.get()
  }
}
```

The generated annotations also pin each member's fingerprint and transport (section 10.2); the examples leave that
out. `Tick` is generated too (`Types.kt`, an `@Record` data class), as it is today.

### 4.4 The Swift Spec (generated) and its implementation (hand-written)

```swift
// generated/ios/swift/CounterSpec.swift
// Generated by Rexc from counter::Counter (src/rexc.rs). Do not edit.

/// A counter the platform keeps.
@RexcSpec(name: "Counter", implementation: Counter.self, events: ["ticked"])
nonisolated public protocol CounterSpec: RexcModuleSpec {
  /// Adds two numbers.
  func add(a: Int32, b: Int32) throws -> Int32

  /// Adds `step` to the count, reports it through `ticked`, and returns the new count.
  func increment(step: Int) throws -> Int

  /// The count once `delayMs` milliseconds have passed.
  func settle(delayMs: Int) async throws -> Int

  /// Sent after every increment. Call it to emit; Rexc implements it.
  func ticked(_ tick: Tick)
}
```

```swift
// hand-written
@RexcModule
public final class Counter: CounterSpec {
  private let count = Mutex(0)

  public func add(a: Int32, b: Int32) -> Int32 { a &+ b }

  public func increment(step: Int) -> Int {
    let value = count.withLock { $0 += step; return $0 }
    ticked(Tick(count: value, label: "increment"))
    return value
  }

  public func settle(delayMs: Int) async throws -> Int {
    try await Task.sleep(for: .milliseconds(delayMs))
    return count.withLock { $0 }
  }
}
```

### 4.5 TypeScript (generated)

```ts
// generated/typescript/Counter.gen.ts
// Generated by Rexc from counter::Counter (src/rexc.rs). Do not edit.
import type { Tick } from "./types.gen";

/** The events of `Counter`, by name, for `addListener`. */
export type CounterEvents = {
  ticked: (event: Tick) => void;
};

/** A counter the platform keeps. */
export type CounterModule = {
  /** Adds two numbers. */
  add(a: number, b: number): number;
  increment(step: number): number;
  settle(delayMs: number): Promise<number>;
  /** Listens to one of `CounterEvents`, until `remove()`. */
  addListener<E extends keyof CounterEvents>(event: E, listener: CounterEvents[E]): { remove(): void };
};

/** JavaScript's name for `Counter`: `requireNativeModule<CounterModule>(Counter.name)`. */
export const Counter = { name: "Counter" } as const;

// generated/typescript/types.gen.ts
/** One change of the count. */
export type Tick = {
  count: number;
  label: string;
};
```

## 5. The declaration language

A declaration is ordinary Rust that `rustc` parses and Rexc's macros consume. Rule of thumb: **what you declare is
what you call.** A member's declared parameters are exactly the parameters of the generated method and of the mock;
only the result changes, from `T` to `rexc::Result<T>` (or `rexc::AsyncCall<T>` for an `async fn`).

### 5.1 Modules

```rust
#[rexc::module(
    name = "Counter",                                  // JavaScript and registry name; default: the trait's name
    kotlin = "dev.example.counter.CounterModule",      // the implementing class; its package is the Spec's package
    swift = "Counter",                                 // the implementing class
    rs,                                                // optional: JavaScript never sees this module
)]
pub trait Counter { /* members */ }
```

- A platform with no implementing class named is a platform the module does not exist on. There the generated API is
  the module's mock (section 11), so code that calls it compiles and is tested on every host, as today.
- The Spec is named `<Trait>Spec` on both platforms. The implementing class may have any name; Rexc learns it from the
  attribute and generates the module's registration from it (section 6.6), so there is no list to maintain by hand.
- `rs` on the module leaves it out of JavaScript's registry and of the TypeScript output; `js` omits Rust's caller
  API for the module. On a member or an event, `#[rexc(rs)]` or `#[rexc(js)]` scopes that one member. On Android, until
  S4's TypeScript output, an `rs` module itself is still installed in each React host and listed in the plugin's
  report, with no member or event JavaScript can reach.
- The trait may not be generic, have supertraits, associated types or default method bodies.

### 5.2 Members

| Declared | Meaning | Kotlin Spec | Swift Spec |
| --- | --- | --- | --- |
| `fn name(&self, …) -> T;` | synchronous member | `abstract fun name(…): T` | `func name(…) throws -> T` |
| `async fn name(&self, …) -> T;` | asynchronous member; Rust gets `rexc::AsyncCall<T>`, dropping it cancels | `abstract suspend fun name(…): T` | `func name(…) async throws -> T` |
| `#[rexc(get)] fn name(&self) -> T;` | read-only property | `abstract val name: T` | `var name: T { get }` |
| `#[rexc(get, set)] fn name(&self) -> T;` | settable property; Rust also gets `set_name(value)` | `abstract var name: T` | `var name: T { get set }` |
| `#[rexc(event)] fn name(payload: T);` | event (section 5.3) | `val onName = event<T>()` | `func name(_ payload: T)` |
| `#[rexc(installed)] fn name(c: rexc::Closure<…>, …);` | installed closures (section 5.5); Rust gets `install_name(c, …)` | `val name`, `val nameOrNull`, `@RS fun installName(…)` | `var name { get throws }`, `var nameOrNull`, `func installName(…)` |

Member attributes, all optional:

| Attribute | Effect |
| --- | --- |
| `#[rexc(rs)]` | Rust calls it; JavaScript's registry and TypeScript leave it out. Required when a type in the signature has no JavaScript form (section 5.4); Rexc says so at the declaration. |
| `#[rexc(js)]` | JavaScript calls or hears it; Rust's generated API omits it. |
| `#[rexc(android)]`, `#[rexc(apple)]` | The member exists on that platform only. It is absent from the other Spec, and calling it in a build for the other platform is a compile error (as `rexc::on_android!` members are today). Under mocks it is always present. |
| `#[rexc(main_actor)]` | Apple: the Swift requirement is `@MainActor`. Rust gets the forms DESIGN.md describes (`name()` queued on the main queue, `name_now()` in place for a synchronous member). Android ignores it and documents that: members run on the calling thread. |
| `#[rexc(name = "…")]` | The member's name in Kotlin, Swift and JavaScript, where the default would be a keyword or a reserved name. |

- **Names.** Rust's `snake_case` becomes `camelCase` in Kotlin, Swift and JavaScript, for members, parameters and
  record fields. Swift uses each parameter's name as its argument label.
- **Documentation.** `///` comments on the trait, members, parameters' types and events become KDoc, Swift doc
  comments and TSDoc, with references to parameters rewritten for each language.
- **Throwing.** Every member may fail: Rust always receives a `rexc::Result`. Every Swift requirement is therefore
  `throws` (an implementation that cannot fail simply omits it), and a Kotlin implementation throws as usual.
  Section 5.8 covers declared errors.
- **Arity.** A member takes at most 8 parameters and a closure at most 8 arguments. This is Expo's limit for anything
  JavaScript calls (`Trampoline.MAX_ARGUMENTS`), kept for every member so a module has one rule. Past it, declare a
  record. Exceeding it is a compile error at the declaration.

### 5.3 Events

```rust
/// Sent when the clipboard changes.
#[rexc(event, observed)]
fn changed(item: ClipItem);

#[rexc(event)]
fn cleared();
```

- An event has no receiver and zero or one payload parameter. Its name is used as is in Rust (`on_changed`, the
  `<Module>Events` trait, `emit_changed` on mocks), JavaScript (`"changed"`) and Swift (`changed(_:)`); Kotlin's
  property is `onChanged`.
- **The Spec owns the event.** The implementation only emits: `onChanged.emit(item)` in Kotlin, `changed(item)` in
  Swift. There is no event object to declare, so none to forget.
- `observed` adds the two listener hooks to the Spec, as members the implementation may override:
  `onChangedObserved()` and `onChangedUnobserved()` (Kotlin, `protected open`, empty by default) and
  `changedObserved()` and `changedUnobserved()` (Swift, with empty default implementations). They follow the one
  listener count shared by Rust and every JavaScript runtime (DESIGN.md, "One listener count per event").
- Delivery is unchanged: one emit reaches every Rust and JavaScript listener once, Rust's handlers run on the
  emitting thread, and a payload that fails to decode reaches Rust as an `Err`.

### 5.4 Types

Every type that crosses implements `rexc::Wire`, either built in or by a derive. A declaration may use:

| Rust (declared) | Kotlin | Swift | TypeScript |
| --- | --- | --- | --- |
| `bool` | `Boolean` | `Bool` | `boolean` |
| `i32` | `Int` | `Int32` | `number` |
| `i64` | `Long` | `Int` | `number` (exact to 2^53) |
| `u8`, `u16` | `Int`, range-checked | `UInt8`, `UInt16` | `number` |
| `i8`, `i16` | error on a module with a Kotlin implementation (`REXC0204`): use `i32` | `Int8`, `Int16` | `number` |
| `u32` | `Long`, range-checked | `UInt32` | `number` |
| `u64` | error on a module with a Kotlin implementation (`REXC0204`): use `i64` | `UInt64` | `bigint` |
| `f32`, `f64` | `Float`, `Double` | `Float`, `Double` | `number` |
| `&str` in, `String` out | `String` | `String` | `string` |
| `&[u8]` in, `Vec<u8>` out | `ByteArray` | `Data` | `Uint8Array` |
| `&[i32]`, `&[i64]`, `&[f32]`, `&[f64]`, `&[bool]` | `IntArray`, `LongArray`, `FloatArray`, `DoubleArray`, `BooleanArray` | `[Int32]`, `[Int]`, `[Float]`, `[Double]`, `[Bool]` | `number[]`, `boolean[]` |
| `&[T]` in, `Vec<T>` out | `List<T>` | `[T]` | `T[]` |
| `Option<T>` | `T?` | `T?` | `T \| null` |
| `HashMap<String, T>` | `Map<String, T>` | `[String: T]` | `Record<string, T>` |
| `rexc::Url`, `rexc::Date` | error on a module with a Kotlin implementation (`REXC0205`) | `URL`, `Date` | `string`, `Date` |
| `#[derive(rexc::Record)] struct` (`&T` in, `T` out) | `@Record data class` | `@RexcRecord struct` | object type |
| `#[derive(rexc::Enum)] enum` (unit variants) | `enum class : Enumerable` | `RexcEnum` | string-literal union |
| `#[derive(rexc::Union)] enum` (`&T` in, `T` out) | `@Union` or `@RexcUnion sealed interface` | `@RexcUnion enum` | tagged union |
| `rexc::ActivityId` | `ActivityId` | `ActivityId` | `number` |
| `rexc::RexcBuffer` | `RexcBuffer` | `RexcBuffer` | opaque / `ArrayBuffer` (DESIGN.md) |
| `rexc::SharedRef` (section 5.6) | `SharedRef<T>` | `SharedRef<T>` | Expo shared object |
| `&rexc::Closure<(A, …), R>`, `&rexc::AsyncClosure<(A, …), R>` (section 5.5) | a generated `fun interface` | a closure type | function |
| Rust object (`T`, `&T` or `Arc<T>` at allowed positions) | — | — | interface extending `Disposable` |
| `Box<dyn Listener>` or `Arc<dyn Listener>` in a Rust export parameter | — | — | function for one method, interface otherwise |

- **Records, enums and unions** are declared where the Rust code that uses them lives, with a derive, anywhere in the
  crate. The derive writes the codec in place; the generator writes the Kotlin, Swift and TypeScript. The rules of
  today's Rust-declared types carry over: a union variant with two or more fields crosses as a record named after
  the variant; an enum crosses by its camel-cased variant name; a `u8` or `u16` field is a Kotlin `Int` and a `u32`
  a `Long`, with the range in the KDoc and enforced by Rust's codec.
- **One flat namespace per crate.** Kotlin, Swift and TypeScript have no Rust module paths, so two declared types
  with one name in a crate are an error naming both (`REXC0301`).
- **Types another crate owns.** A declaration may use a type from a dependency that is itself a Rexc crate. The
  owning crate generates the type's Kotlin and Swift once. Types in different crates may share a name when their
  output namespaces are distinct. Rexc checks the actual Kotlin packages and the known Swift namespaces: a shared
  output directory or subdirectories within one `Sources/<target>` directory. A collision names both declarations
  and the destination (`REXC0301`). Union cases with fields are nested in their union and do not occupy a top-level
  name. A direct Rust `use` can identify which dependency owns a reference when several declare that name. Each
  crate's generated TypeScript and manifest use a single spelling for each type they carry.
- **JavaScript's rules are checked, not commented on.** A union JavaScript cannot tell the cases of apart (a case
  whose single value is optional, two cases JavaScript can't distinguish, a case holding another union) is generated
  as `@RexcUnion`. Every member and event whose signature reaches such a union must be `#[rexc(rs)]`;
  otherwise the declaration is an error (`REXC0210`) that names the union, the case and the two fixes: mark the member
  `rs`, or change the cases. - **Aliases and generics.** A signature names its types directly: a type alias, a generic parameter or a type from a
  crate that is not a Rexc crate is an error at the declaration (`REXC0202`).

#### JSON types

A type that leaves Rust as JSON, over a socket or in a file, has the shape its serde attributes give it, which is not
that of a value that crosses in a call. `#[derive(rexc::Json)]` has the generator write that shape for TypeScript, from the
source and with nothing compiled:

```rust
#[derive(Serialize, Deserialize, rexc::Json)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub window_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<Color>,
    #[serde(with = "hex")]
    #[rexc(json = "String")]
    pub digest: [u8; 32],
}

#[derive(rexc::Json)]
#[rexc(json = "String")] // what its hand-written `Serialize` writes
pub struct Color(u32);
```

The idea is specta's and ts-rs's (a derive, serde's attributes, a type named in place of another) with typeshare's way
of getting there (the source is parsed, not compiled). The derive expands to nothing.

- **Serde's own reading.** The generator gets the attributes from `serde_derive_internals`, the parser of serde's
  derives, so a name, a tag or a default means what it means to serde: `rename`, `rename_all`, `rename_all_fields`,
  `default`, `skip`, `skip_serializing_if`, `flatten`, `transparent`, `from`, `try_from`, `into`, and all four
  representations of an enum. A case of an `untagged` enum has the keys that only other cases have as `key?: never`, so
  that code can read them to tell the cases apart.
- **Every type it names** derives `rexc::Json` too, in the crate or in one it depends on by path, or is one that Rexc
  knows: numbers, `bool`, text, paths, IP addresses, `Option`, `Result`, `Box`, `Rc`, `Arc`, `Cow`, lists, sets, maps, tuples, arrays and
  `serde_json`'s `Value` and `Map`. `type` aliases without parameters are followed. Types may have type parameters.
- **`#[rexc(json = "Type")]`**, on a field, a variant or a whole type, names the Rust type whose JSON it has. It is
  needed where code decides (`with`, `serialize_with`, `deserialize_with`, a hand-written `Serialize`) and for types of
  other crates (`uuid::Uuid`). `#[rexc(json)]` on a type whose serde traits are written by hand says that they do what
  its fields and `#[serde(...)]` attributes say.
- **Names.** A type has its name in Rust, or the one in `#[serde(rename = "Name")]` on it, so that two types named `View`
  can go in one file. (On a struct with a `tag`, serde writes that name into the JSON, and the type keeps Rust's.) The
  generator follows a path as Rust does: through modules, `use` items (with `as`, and re-exports) and crates.
- **Nothing is guessed.** What the source does not tell is an error at the declaration (`REXC0221`), and so is a `cfg`
  on a field or an attribute that would change the JSON (`REXC0105`). A type with `rexc::Json` written by a macro is not seen, like
  every declaration (section 7).
- A type can derive `rexc::Record`, `rexc::Enum` or `rexc::Union` as well: `types.gen.ts` has the value that crosses in
  calls, and `json.gen.ts` the JSON.

#### Commands

An app whose TypeScript runs apart from its Rust, such as a page in a desktop window or one on the other side of a socket,
sends messages. `#[rexc::commands]` on an impl (the `commands` feature of `rexc`) makes its functions the messages, with JSON
arguments and results:

```rust
struct Files { window: Window }

#[rexc::commands]
impl Files {
    /// The names in a folder.
    async fn names(&self, folder: String) -> Result<Vec<String>, String> { ... }
}
```

The generator writes `commands.gen.ts`, from the source like every file: an interface `Files`, and `createFiles(call)`, which
makes one of a function that carries a command's name and arguments. The macro writes the other end,
`Files::call(&self, command, arguments)`, and the names as `Files::COMMANDS`. What is between them is the app's: it hands
`call` the two parts of a message, and sends the answer back. In Tauri that is one command that spawns the call, and
`createFiles((command, args) => invoke("files", { command, args }))`.

- **The receiver is the context.** A command takes `&self`, and the app makes one for each message or keeps one, so what a
  command needs from Rust (the window that calls) never shows in TypeScript.
- **Types are JSON types**, as above: arguments have the type that Rust accepts (`RexcInputs`) and results the one that it
  writes. A function that returns nothing gives `Promise<void>`. An argument that is an `Option` may be left out of a message.
- **A `Result` rejects.** Its error, as JSON, is what the promise is rejected with. A command that does not exist and an
  argument that serde refuses reject with a sentence that names them.
- Names are in camel case, or what `#[rexc(name = "...")]` says. Every function of the impl is a command: others go in
  another impl. Parameters are owned, and there are no type parameters (`REXC0222`).

The shape of it is TauRPC's (an impl, a proxy with its types), without its two ties: nothing is compiled to write the client,
and nothing in it is Tauri's. For Kotlin and Swift, or a JavaScript engine in the same process, use a module (5.1).

#### Constants

A public Rust constant can also be read from generated source. List the languages that need the value.

```rust
/// The longest name, in characters.
#[rexc::constant(typescript, kotlin, swift)]
pub const NAME_LENGTH: u32 = 48;
```

Rexc writes `constants.gen.ts`, or a `<Crate>Constants` object in Kotlin and enum in Swift. Values can
be numbers, booleans, strings, arrays, slices, named Rexc record literals and cases of a `rexc::Enum`
(`Slot::Focus`), which read as the generated enum's case in Kotlin and Swift and its string in TypeScript. The generator evaluates
literals, crate constant references, arithmetic, shifts, parentheses, unary minus and numeric casts.
It reports unsupported expressions, invalid arithmetic, and values the destination cannot represent
exactly. Constants are checked for output drift independently of module fingerprints.

TypeScript exports `usize`, `isize`, `u64` and `i64` as numbers. Values outside
`±Number.MAX_SAFE_INTEGER` produce an error naming the constant. Wider 128-bit Rust integers can
still generate `bigint` literals. Tuples become readonly TypeScript tuples, including inside arrays
and slices. `Option<T>` becomes `T | null`, with `Some(value)` exporting the value and `None` exporting
`null`.

```rust
#[rexc::constant(typescript, name = "PACK_MANIFEST")]
pub const MANIFEST: &[(&str, usize)] = &[("core", 2), ("extras", 1)];
```

The generated file contains `export const PACK_MANIFEST = [["core", 2], ["extras", 1]] as const;`.
Use `name = "…"` to choose a TypeScript export name. If two constants export the same name, Rexc
reports both Rust paths. The rename applies to TypeScript, and Rust code still uses `MANIFEST`.

#### Buffer layouts

A layout of `rexc_buffer::layout!` marked `#[rexc_buffer(kotlin)]`, `#[rexc_buffer(swift)]` or
`#[rexc_buffer(kotlin, swift)]` has its views generated too, in `<Crate>Layouts.kt` and `<Crate>Layouts.swift`, with those
of the layouts it nests. A nested layout of another crate is generated there: mark it in that crate. A crate needs only
`rexc-buffer` for this, not `rexc`.

### 5.5 Closures

```rust
fn on_key(&self, handler: &rexc::Closure<(KeyEvent,), bool>);
async fn transform(&self, text: &str, with: &rexc::AsyncClosure<(String,), String>) -> String;
```

- Semantics are today's: the closure runs inline on the thread that calls it, re-entrancy is allowed, dropping the
  Rust `Closure` revokes it (`ERR_REXC_CLOSURE_DROPPED`), `detach()` hands it over for good, and mocks hold it with
  `hold()`.
- **One generated type per signature.** For every distinct closure signature in a crate, the Kotlin Spec declares a
  `fun interface` named from its Kotlin signature, shared when several members use it. The name starts with
  `RexcCallback` or `RexcAsyncCallback` and includes readable input and result types and a signature fingerprint. The
  Spec's member takes that interface. The implementation is called with a real functional interface, never Kotlin's
  `FunctionN`: primitives arrive unboxed in slots and records through the thread's buffer, with nothing allocated per
  call. This makes the allocation-free path, which today exists only for hand-written primitive `fun interface`s, the
  path of every closure, and folds in PLAN.md's "Record closure arguments". Kotlin callers still pass a lambda, and
  JavaScript a function. Until S7, Android takes the slot path only for signatures of `Int`, `Long`, `Float`,
  `Double` and `Boolean` (results also `Unit`); any other generated interface wraps the lambda its method's types
  describe, which boxes as today's lambda parameters do.
- An argument of a `Closure` may borrow: `&[u8]` and `&str` cross as `Vec<u8>` and `String` do, and the Rust function
  (`Closure::borrowing`) reads them for the length of the call. The macro writes them `rexc::Borrowed<[u8]>` and
  `rexc::Borrowed<str>` in the closure's Rust type, which has no lifetime to give a reference. An `AsyncClosure`'s
  arguments are owned.
- Swift needs no generated type: a closure parameter is a Swift closure type, `@escaping @Sendable` unless scoped
  (below), returning through `throws`.
- **Scoped closures** (stage S7): `&rexc::ScopedClosure<(A, …), R>` declares that the platform calls the closure only
  until the member returns. Kotlin's interface is then valid for that call only (a later call throws
  `ERR_REXC_CLOSURE_DROPPED`), Swift's parameter is non-escaping, and Rexc keeps no global reference and no revocation
  record. This is the cheapest form, for callbacks made every frame.
- Not expressible, each an error at the declaration: an optional closure, a closure inside a record, list or union,
  a returned closure, and a `SharedRef` in an async closure.
- Pass data and its callback as separate parameters, for example
  `fn start(&self, config: &Config, end: &rexc::Closure<(), ()>);`. Put fields such as `port` in `Config`.
  The member's closure parameter establishes where Rexc lends or transfers the callback. Record codecs describe
  reusable values that can also be returned, copied or nested, so they cannot express that handoff.
- **Installed closures (`#[rexc(installed)]`).** A module whose Kotlin or Swift implementation holds long-lived
  callbacks that Rust installs declares them on the trait:

  ```rust
  #[rexc(installed)]
  fn profiles(create: rexc::Closure<(ProfileOptions,), bool>, release: rexc::Closure<(i64,), ()>);
  ```

  - The member has no receiver, no return type, is synchronous, and takes 1 to 8 owned `rexc::Closure` or
    `rexc::AsyncClosure` parameters (`REXC0118`). It is implicitly Rust-only (`rs`) and never appears in JavaScript
    or TypeScript.
  - **The Spec owns the storage** (as it owns events in section 5.3). The implementing class writes no field and no
    `bind*` override. For a single closure, the property holds the generated `RexcCallback_…` / Swift closure type
    directly. For two or more closures, the Spec generates a holder (`class <Module><Name>` in Kotlin,
    `public struct <Module><Name>: Sendable` in Swift) with one field per closure.
  - Reading the property before Rust installs it throws `ERR_REXC_NOT_INSTALLED` naming the module and member
    (`RexcNotInstalledException` in Kotlin, `RexcNotInstalledError` in Swift). `<name>OrNull` returns `null` / `nil`
    until installed.
  - Rust installs (or reinstalls) with one call: `module.install_profiles(create, release)?`. It takes each closure
    by value and detaches them on `Ok(())`, replacing manual `detach()` calls; on `Err`, nothing is detached.
    Reinstalling replaces the stored closures (dropped immediately on Apple; reclaimed on GC on Android).
  - Under mocks, `<Module>Mock` has `fn install_<name>(&self, c: &rexc::Closure<…>, …) -> rexc::Result<()>`; the mock
    holds closures with `hold()`, and `install_<name>` detaches them on `Ok(())`.
  - **Backends.** Supported on Android (JVM and ART) and Apple (Swift 5 and Swift 6). The Node host omits installed
    closures from JavaScript (they are Rust-only) while verifying their vtable fingerprints from `rexc.json`. Web
    does not support `#[rexc(installed)]`: `install_<name>` returns `ERR_REXC_UNSUPPORTED_PLATFORM`, and web Specs
    and bindings omit them.

### 5.6 Buffers and platform objects

- `rexc::RexcBuffer` crosses by reference as it does today. Layouts are already declared in Rust (`rexc-buffer`), with
  generated Kotlin and Swift views; they move into `generated/` with the rest (section 7). An Android-facing
  signature uses `&rexc::RexcBuffer` for a parameter or `rexc::RexcBuffer` for a result. The JNI parameter lends a
  live object and the result hands over one owning reference. A nullable variant would need to define absence
  for both JNI slots and asynchronous completion. Reserve an empty buffer for absence (`REXC0209`), offer a
  separate member without the parameter, or put a presence flag in the returned buffer if an empty payload matters.
- `rexc::SharedRef` is the one type for a platform object. Rexc still knows nothing about what the object is, so the
  declaration names the class each platform sees:

  ```rust
  fn attach(&self, #[rexc(kotlin = "android.view.Surface", swift = "CAMetalLayer")] target: Option<&rexc::SharedRef>);
  ```

  The Spec's parameter is `SharedRef<Surface>?` in Kotlin and `SharedRef<CAMetalLayer>?` in Swift. The attribute on a
  parameter names the class of every `SharedRef` in its type, a closure's arguments and result included
  (`#[rexc(kotlin = "dev.example.Token")] use: &rexc::Closure<(rexc::SharedRef,), String>` is a
  `(SharedRef<Token>) -> String`); on the member it names the result's. A `SharedRef` the declaration names no class
  for is `SharedRef<Any>` in Kotlin and `SharedRef<AnyObject>` in Swift. The positions a
  `SharedRef` may take and the lent-and-given ownership rule are DESIGN.md's, checked at the declaration
  (`REXC0220`) instead of by each platform's compiler.

### 5.7 Per-activity state

A member that concerns one Android activity takes a `rexc::ActivityId`. The implementation keeps its state with
`perActivity`, and Rust follows the lifecycle with `rexc::on_activity`, both unchanged. `rexc::ActivityId` exists in the
Swift Spec too (as the same number), so one declaration serves both platforms; Apple implementations ignore it or
use it as a scene key.

### 5.8 Errors

Declare the codes and any data an error carries on a Rust enum.

```rust
#[derive(rexc::ErrorCodes)]
pub enum OpenError {
    /// The file {path} does not exist.
    #[rexc(code = "ERR_NOT_FOUND")]
    NotFound { path: String },
    #[rexc(code = "ERR_FAILED")]
    Failed { message: String },
    #[rexc(code = "ERR_DENIED")]
    Denied,
}
```

Each code is distinct. Fields follow the same conversion rules as record fields. A `message: String`
field supplies the message. Otherwise Rexc uses the variant's documentation, replacing each `{field}`
with that field's displayed value. Rexc checks field names at compile time. Use `{{` and `}}` for literal
braces in a named-field variant's message template. A variant without documentation uses its code.
An explicit `#[rexc(message = "…")]` takes precedence over documentation.

- A Rust export returns `Result<T, OpenError>`. JavaScript gets an `Error` with `code`, `message`, and
  the variant's fields in lower camel case. The generated TypeScript error union narrows on `code`.
- On a member implemented in Kotlin or Swift, `#[rexc(throws(OpenError))]` generates Kotlin exception
  classes with `val` properties and a Swift error enum with associated values. Rust still receives
  `rexc::Result<T>`. `OpenError::of(&error)` recovers a variant when the code matches and its fields
  decode. Implementations may also throw other errors, which still reach Rust.

### 5.9 Objects (stage S8)

Modules are singletons. Some APIs are instances: a decoder, a session, a connection. Today such a module keeps a
table of handles by hand. An object is declared like a module:

```rust
#[rexc::object(kotlin = "dev.example.media.DecoderObject", swift = "Decoder")]
pub trait Decoder {
    fn push(&self, bytes: &[u8]) -> i64;
    #[rexc(event)]
    fn frame(frame: Frame);
}

#[rexc::module(kotlin = "dev.example.media.MediaModule", swift = "Media")]
pub trait Media {
    fn open(&self, config: &DecoderConfig) -> Decoder;   // a member may return an object
}
```

- The Spec is an abstract class extending Expo's shared object (Kotlin) or a protocol (Swift). Only a member of a
  module or of another object can create one; there is no constructor from Rust or JavaScript in this design.
- Rust's `Decoder` is an owning handle: `Clone` shares it, and dropping the last one releases Rexc's reference and
  calls the implementation's `close()` hook once. JavaScript holds it as an Expo shared object with the same members.
- Objects cross wherever a `SharedRef` may. An object is the typed form; `SharedRef` stays for objects whose class
  the platform already defines.

### 5.10 What is deliberately absent

- **Default bodies and Rust-side logic in the trait.** The trait describes the platform's implementation. Shared
  logic is ordinary Rust code that calls it.
- **Overloads, generics, variadics.** One name, one signature.
- **Views.** A view's props and functions stay JavaScript-only in the implementing class (PLAN.md, "Views under
  `@RexcModule`").
- **Conditional declarations.** Rexc reports `REXC0105` if `#[cfg]` or `#[cfg_attr]` can change a Rexc declaration,
  its attributes, fields, or cases. This includes a Rexc derive or module attribute inside `#[cfg_attr]`. The
  generator ignores a type behind a `cfg` gate unless a declared member or event reaches it. This also excludes
  an otherwise-unused type that contains it. The generator does not select Cargo features. Use `#[rexc(android)]` and `#[rexc(apple)]` to target individual members.

## 6. What Rexc generates

### 6.1 Rust: expanded in place, nothing checked in

`#[rexc::module]` replaces the trait with what `rexc-codegen` wrote into a generated file before S1:

- a struct with the trait's name, with `get()`, `try_get()`, and on Android `bind(&host)`, `bind_as(&host, name)`
  and `raw()`;
- one method per member with the declared parameters, returning `rexc::Result<T>` or `rexc::AsyncCall<T>`; a getter
  per property and `set_<name>` where declared;
- `on_<event>(handler)`, the `<Module>Events` trait and `subscribe_all` when the module has events;
- `<Module>Mock`, `<Module>::mock(fake)` and `emit_<event>` (section 11).

`#[derive(rexc::Record)]`, `rexc::Enum`, `rexc::Union` and `rexc::ErrorCodes` implement `rexc::Wire`, `rexc::Encode` and
`rexc::Decode` for the type. The codec file a build script wrote before S1 (`types_rexc.rs`) no longer exists, nor does a
generated bindings file, nor the build script that kept them fresh.

The expansion needs no knowledge of the rest of the crate. A member's transport is decided by the syntax of its
types (section 10.2), its fingerprint by constants and functions of `rexc::Wire` (section 10.3), and its codec by trait
dispatch, which monomorphizes to what the generated file calls directly today.

### 6.2 The `generated/` folder

Everything Rexc writes for other languages lives in one folder per crate, committed to the repository:

```text
<crate>/
  Cargo.toml
  src/rexc.rs                    the crate's modules
  src/…                         the rest of the crate
  generated/
    rexc.json                    the module manifest (section 6.7)
    android/kotlin/<package path>/   <Module>Spec.kt, Types.kt, Callbacks.kt, <Crate>Modules.kt, buffer views (named by `kotlin-file`)
    ios/swift/                       <Module>Spec.swift, <Crate>Types.swift, <Crate>Modules.swift, buffer views (named by `swift-file`)
    typescript/                 <Module>.gen.ts, <Module>.gen.web.ts, types.gen.ts (named by `typescript-file`)
    web/                        <Module>Spec.ts (the web platform half)
```

- Every file starts with `Generated by Rexc from <crate>::<path> (<file>). Do not edit.` and is byte-for-byte
  reproducible: output depends only on the declarations and the Rexc version, never on the host, the clock or
  directory order.
- The defaults follow the layout of Nitro Modules (nitrogen's `nitrogen/generated/<platform>/<language>/`): Kotlin goes
  in `generated/android/kotlin/<package path>/`, Swift in `generated/ios/swift/`, with plain file names (`CounterSpec.kt`,
  `Types.kt`, `<Crate>Types.swift`). Nitro generates no TypeScript, so TypeScript (`generated/typescript/`), `web/` and
  `rexc.json` keep their places unless `manifest-dir` / `manifest-file` move the manifest. Rexc does not generate `.gitattributes` files.
- Where a build system needs the files elsewhere (a Gradle source set, a SwiftPM target's directory), each language's
  output directory can be set in `[package.metadata.rexc]` of the crate's `Cargo.toml`: `kotlin-dir`, `swift-dir` and
  `typescript-dir`, relative to the crate. When a configured native output path has no `generated` component, Rexc
  writes into its `generated/` subdirectory, as long as the file template (below) is the default. Cleanup removes only
  stale files whose generated header names the current crate, and it also removes what an earlier layout wrote
  (`generated/kotlin`, `generated/swift`). A Swift Spec names its implementing class, so it compiles only in the target
  that has the class: modules implemented in different SwiftPM targets are declared in different crates, one
  `swift-dir` each. Crates can share a directory when their generated filenames are distinct. A collision names both
  crates and the destination (`REXC0404`). A Gradle project adds `generated/android/kotlin` (or its `kotlin-dir`) to its
  source directories. A declarations-only crate can set `swift-dir` to generate Swift types without declaring a Swift
  module.
- `kotlin-file` and `swift-file` name the Kotlin and Swift files, exactly as `typescript-file` names the TypeScript
  ones: a template with one `{name}` that ends in `.kt` or `.swift`, `{name}.kt` and `{name}.swift` by default, naming
  a file and not a path. `{name}` is the file's base name: `CounterSpec`, `Types`, `Callbacks`, `<Crate>Modules`,
  `<Crate>Types`, an error type, a buffer views file. Class and type names inside the files do not change. When the
  template is not the default, the files are marked by their names and Rexc writes straight into the configured
  directory, for Kotlin `<kotlin-dir>/<package path>/-CounterSpec.kt`, beside hand-written code (a `kotlin-dir` or
  `swift-dir` with no `generated` component no longer gets a `generated/` subdirectory then). Such a directory is not
  Rexc's: cleanup deletes only files that match the template and whose header names the current crate, and looks only
  in the directories Rexc writes to (no recursion into the rest of the source tree); Rexc writes no `.gitattributes`
  into it, and refuses (`REXC0404`) to overwrite a file of the name it did not generate. A workspace whose convention
  marks generated files by a prefix, such as Flatcap's `-`, sets in `[workspace.metadata.rexc]`:

  ```toml
  [workspace.metadata.rexc]
  typescript-dir = "."
  typescript-file = "-{name}.ts"
  kotlin-dir = "../android/src/main/kotlin"   # the hand-written Kotlin source root
  kotlin-file = "-{name}.kt"
  swift-dir = "../ios"                        # the hand-written Swift source root
  swift-file = "-{name}.swift"
  manifest-dir = "."
  manifest-file = "-rexc.json"
  ```

  and gets `-CounterSpec.kt` and `-CounterSpec.swift` beside the hand-written Kotlin and Swift, and `-rexc.json` beside `Cargo.toml` (with no `generated/` folder when nothing else lands there).

  The buffer-view generator (`rexc_buffer::codegen`) places `RexcBufferViews.kt` and `RexcBufferViews.swift` the same way
  (`kotlin_path`, `swift_path`) and takes the same templates.
- `typescript-file` names the TypeScript files: a template with one `{name}` that ends in `.ts`, `{name}.gen.ts` by
  default. `{name}` is a module's or object's name, `types` or `constants`; a web file puts `.web` before the final
  `.ts`, the platform extension Metro resolves, and imports between the files follow the template. A workspace whose
  convention marks generated files by a prefix, such as Flatcap's `-`, sets `typescript-dir = "."` and
  `typescript-file = "-{name}.ts"` to write `-Counter.ts`, `-Counter.web.ts` and `-types.ts` beside the crate's
  `Cargo.toml`. Cleanup searches a configured TypeScript directory only at its top level, so `.` does not reach into
  the crate's other folders.
- `manifest-dir` and `manifest-file` place and name the manifest (`generated/` and `rexc.json` by default). `manifest-file` is a `.json` file name (`-rexc.json` writes `-rexc.json`, not a `{name}` template); when `manifest-dir` is set outside `<crate>/generated/`, Rexc refuses (`REXC0404`) to overwrite an existing file it did not generate, searches that directory only at its top level for cleanup, and creates no `generated/` folder if no other generated file lands inside `<crate>/generated/`.
- `[workspace.metadata.rexc]` in the workspace's `Cargo.toml` sets `kotlin-dir`, `kotlin-file`, `swift-dir`, `swift-file`,
  `typescript-dir`, `typescript-file`, `manifest-dir` and `manifest-file` for every crate of the workspace, each directory still relative to each crate; a crate's own
  `[package.metadata.rexc]` overrides them.
- A crate writes every record, enum and union it declares, whether or not its own members use it, for Kotlin when it has a
  Kotlin module or names its `kotlin-package`, and for Swift when it has a Swift module. It can't see which crates use
  its types, and those only import them: a type is written once, by the crate that declares it. Left out is what the
  language can't represent (`u64` in Kotlin, `rexc::ActivityId` in Swift, a Rust object in either) and what holds
  such a type, a dependency's included. A crate with only a Kotlin module writes for Swift the types its members on
  Apple reach, and the other way round. A crate without modules exports all its types to the configured
  `kotlin-package` and `swift-dir`.
- A Spec goes in its implementing class's package. A type, and a closure's `fun interface`, goes in the package of
  the Kotlin modules whose members reach it (through records and unions too); one that modules of several packages
  reach goes in the package `kotlin-package` names in `[package.metadata.rexc]` (an error naming it and the packages
  when that key is unset). A Spec imports
  only what it uses from other packages. Swift has one module per target, so its `<Crate>Types.swift` is not split; the crate is in the name because Xcode refuses two sources with one file name in a target.
- Generated files are committed so that a checkout builds with no Rust toolchain on the Kotlin or Swift side, and so
  that a change to a declaration shows its effect on every language in review.

### 6.3 The Kotlin Spec

- An abstract class extending Expo's `Module`, annotated `@RexcSpec`. It is an Expo Modules 2.0 module in every
  respect except that its members are abstract: the same annotations (`@Rexc`, `@Event`, `@RS`, `@JS`), the same
  types, the same lifecycle. An Expo developer reads it as an Expo module.
- **The binding comes from the Spec.** Rexc's compiler plugin builds the member table Rust binds against, and Expo's
  JavaScript binding, from the Spec's declarations, not from the implementing class. Kotlin does not copy annotations
  onto overrides, so the plugin resolves each override to the Spec member it implements. The implementing class
  therefore carries one annotation, `@RexcModule`, and its overrides none.
- The implementing class may add what an Expo module may contain: `@JS` members (JavaScript-only, as in Expo), views,
  constants, `perActivity` state, private helpers. It may not add a `@Rexc` member: Rust-callable members come only
  from a declaration (`REXC_MEMBER_OUTSIDE_SPEC`).
- Events are properties of the Spec with their initializer (`event()`), bound by the plugin as it binds an event of a
  module class today.
- Closure parameters use the generated functional interfaces of section 5.5 (`Callbacks.kt`).
- KDoc is generated from the Rust documentation.

### 6.4 The Swift Spec

- A protocol refining `RexcModuleSpec`, annotated with the `@RexcSpec` macro, with one requirement per member, every
  one `throws`, and one per event. The macro implements each event's requirement (the emit function) and the default,
  empty listener hooks in an extension, so the implementing class writes neither.
- **The binding comes from the Spec.** A Swift macro sees only the declaration it is attached to. Attached to the
  generated protocol, `@RexcSpec` sees every requirement, and from them generates what `@RexcModule` generates from a
  class today: the Rust half (the vtable and one C thunk per member, calling the requirement through the instance),
  the Node half under `REXC_NODE`, and Expo's JavaScript half, by running Expo's own macro implementation over the
  requirements as it runs today over a class.
- The implementing class conforms to the Spec and carries `@RexcModule`, which registers the class, exports its
  vtable symbol and expands any extra `@JS` members through Expo's macro as before. The Spec makes the class
  `Sendable`; a `Module` subclass is accepted (`public class X: Module, XSpec`). A class with no Spec, and a
  hand-written `@Rexc` member or `@Event` property, are errors that say to declare the member in Rust.
- Requirements isolated with `#[rexc(main_actor)]` are `@MainActor` in the protocol, with the behaviour of
  DESIGN.md's "Apple: main-actor members".

### 6.5 TypeScript

- One file per module, `<Module>.gen.ts` (the trait's name; `typescript-file` in section 6.2 renames every file),
  with the module's type `<Module>Module`, its event map `<Module>Events` and the constant `<Module>`, which holds
  JavaScript's registry name, so
  `requireNativeModule<CounterModule>(Counter.name)` needs no string typed by hand. `addListener` is in the module's
  type when it has events. A member marked `#[rexc(android)]` or `#[rexc(apple)]` is optional (`slam?(…)`), as the
  other platform's module lacks it, and its TSDoc says so. TSDoc is generated from the Rust documentation.
- `types.gen.ts` has every record, enum and union of the crate, and every one of another crate that the crate's
  members or types reach: TypeScript's types are structural, so the copy is the same type as the owning crate's, and
  no file imports across crates. A record is an object type of its camel-cased fields; an enum the union of its
  camel-cased case names; a union the union of its cases as JavaScript passes them (a case with no value is its
  camel-cased name, a case of one value is that value, a case of several an object of them). Dictionaries inside a
  union case use a TypeScript index signature, which allows a value to refer back to the union.
- `json.gen.ts` has the JSON of every type with `rexc::Json` (section 5.4), and of those of other crates that they
  name. `Window` is what Rust writes, or what it accepts for a type that only derives `Deserialize`. Where a type
  accepts something else than it writes (a `default` may be left out, an `Option` may be `null`), `RexcInputs.Window` is
  what it accepts; a type that is not in `RexcInputs` accepts what it writes. Every number is a `number`, as `JSON.parse` gives it:
  integers past 2^53 lose precision there. A float that is not finite is written as `null` by `serde_json`, which the
  type does not say. `alias` is not shown.
- `rs` modules, members and events are left out, and so is a union JavaScript cannot tell the cases of apart
  (section 5.4) and every type that reaches one: only Rust passes them. `i64` is `number` (Expo passes a `Long` as a
  double; values past 2^53 lose precision, which the TSDoc of such a member or field says); `u64` is `bigint`.
  `Option<T>` is `T | null`. `rexc::RexcBuffer` and `rexc::SharedRef` are `object` (an opaque handle, an `ArrayBuffer`
  on Apple, an Expo shared object). A closure is a function type, returning a `Promise` when it is async.
- The Bun and Node host’s `rexc-node-types` reads `generated/rexc.json` and writes Node-API types and lazy loaders.
  Its types reflect the Node host’s conversions, including the accepted inputs for records and the options after
  async parameters.

**Web runtime.** `<Module>.gen.web.ts` implements the same `<Module>Module` type for wasm. Generated
methods call the linked module through `rexcWebBind` or `rexcWebBindAsync`, which look a member up once.
The `@improvelabs/rexc/web` entry supplies `rexcWebReady`, the generated codec, and `rexcWebInvoke`. Build with
`rexc rust build --platform web` (wasm-bindgen 0.2.130, one link crate per app). Await `rexcWebReady` once at
startup. Calls before initialization finishes throw `ERR_REXC_WEB_NOT_READY`.

**Metro and Expo.** Metro resolves `.gen.web.ts` through the `.web.ts` platform extension. Copy the contents
of `.rexc/web/` to the app's `public/` directory. Rexc dynamically imports the glue and fetches the wasm.
`await rexcWebReady({ glueUrl: "/rexc_link.js" })` loads `/rexc_link_bg.wasm` by default. Pass `wasmUrl` to
override that URL.

**Cloudflare Workers and other bundlers.** Import the glue as a namespace. When the bundler provides
a precompiled `WebAssembly.Module`, Rexc passes it straight to wasm-bindgen without fetching or compiling bytes.

```ts
import { rexcWebReady } from "@improvelabs/rexc/web";
import * as glue from "./.rexc/web/rexc_link.js";
import wasm from "./.rexc/web/rexc_link_bg.wasm";

await rexcWebReady({ glue, wasm });
```

In runtimes that allow compilation, `wasm` can also be a `Response`, a byte buffer or view, a `Request`,
or a URL (string or `URL` object). TypeScript rejects mixing `glue` and `wasm` with `glueUrl` or `wasmUrl`.
At runtime, incomplete or mixed pairs reject with a `TypeError` carrying `ERR_REXC_WEB_OPTIONS`.

Both forms accept an optional `platform` map keyed by module name and then JavaScript member name.
`web/<Module>Spec.ts` is the TypeScript platform Spec for a module declared with `web = "MyPlatform"`.
Rust in wasm reaches it through `RexcWebHost.rexc_web_platform_invoke`.
Members with Kotlin or Swift halves but no `web=` throw `ERR_REXC_UNSUPPORTED_PLATFORM` on web; `rexc check` warns for
those modules. Wasm is single-threaded. Blocking platform calls and modules that assume native threads are unsupported on web.

For pure-Rust modules (`#[rexc::module] impl`), generated TypeScript passes JavaScript values to
`rexcWebBind` or `rexcWebBindAsync`. Wasm dispatches through each module’s `REXC_WEB` table.
The link crate registers these tables with `rexc::web::register_buffer` beside `rexc::js::register`.

**What web supports today.** Scalars, strings, bytes, dates, optionals, lists, string maps, records, `rexc::Enum`
strings, unions, synchronous and asynchronous Rust exports, platform `async` members (via `rexc_web_invoke_async` and
`wasm_bindgen_futures::spawn_local`), module events (`addListener` plus `rexc::web::emit` from Rust), closures passed as
numeric handles (`rexcWebRetainClosure` / `rexc_web_retain_closure`), and `RexcBuffer` as a copy-in/copy-out `Uint8Array`
(no shared memory).

**Also supported on web.** `#[rexc::object]` (`<Object>.gen.web.ts` with numeric handles and `Symbol.dispose` /
`dispose()` via `rexcWebDisposeObject`), `#[rexc::constant(typescript)]` in `constants.gen.ts` (no wasm round-trip),
`#[rexc::listener]` parameters of Rust module and object methods (`Box<dyn Listener>` / `Arc<dyn Listener>`, see
section 16), and `SharedRef` and `ActivityId` members of platform modules (a JavaScript object passed through
unchanged, and a number).

**Deliberately unsupported on web (and why).**

| Kind | Reason |
| --- | --- |
| `rexc::AsyncClosure` parameters | No async JavaScript closure table on web yet. |
| `mainActor` / blocking native calls | Browser wasm is single-threaded; UI threading does not match Apple/Android actors. |
| `#[rexc(installed)]` closures | Rust-only native Spec storage (`ERR_REXC_UNSUPPORTED_PLATFORM` on web); web Specs omit them. |

Constants that exist only on Kotlin or Swift remain unavailable on web unless duplicated in the `web=` TypeScript Spec.

**Host JVM tests (`librexc-core`).** The `@improvelabs/rexc` npm package mirrors Expo's Android tree under
`android/cpp/`. Its top-level `CMakeLists.txt` is the React Native bridge (`find_package(ReactAndroid …)`), so an app
that only runs Kotlin JVM unit tests on a Mac or Linux host cannot configure that file without React Native's prefab. For
that case Rexc ships `android/cpp/host/CMakeLists.txt`, which builds `librexc-core` from Rexc's `rexc/*.cpp` sources and a
standalone kolibri tree (the same whole-archive link as `:api` on desktop).

Unpack kolibri's published `cpp` classifier zip, drop kolibri's `env.cpp`, and overlay Rexc's
`android/cpp/kolibri-patches/` (see `UPSTREAM.md`), the way `:api:unpackKolibriCpp` does. Then configure and build:

```sh
cmake -S node_modules/@improvelabs/rexc/android/cpp/host -B build/rexc-host -G Ninja \
  -DCMAKE_BUILD_TYPE=Release \
  -DREXC_CPP_DIR=node_modules/@improvelabs/rexc/android/cpp \
  -DKOLIBRI_DIR=build/kolibri-cpp \
  -DJAVA_HOME="$(/usr/libexec/java_home)"
cmake --build build/rexc-host --target rexc-core
```

`REXC_CPP_DIR` and `JAVA_HOME` are optional when they match the defaults above. Alternatively, point CMake at
`android/cpp` with `-DREXC_HOST_CORE_ONLY=ON` and the same `KOLIBRI_DIR` (and optional `REXC_CPP_DIR`). Copy
`librexc-core.dylib` or `librexc-core.so` beside the test JVM's library path before `RexcHost.start`.

### 6.6 Registration

The declaration names each implementing class, so the generator writes the module list:

- `<Crate>` is the crate's name in PascalCase (`rexc_counter` writes `RexcCounterModules`). Modules are listed in
  declaration order (files in module-tree order, items in source order), `rs` modules included: Rust calls them.
- Kotlin: `<Crate>Modules.kt`, an object whose `modules: List<Class<out Module>>` lists the implementing classes for
  `RexcAndroidContext.start(application, modules)`. One file is written in each package that holds a Spec of the
  crate, listing that package's modules, because a Gradle project may compile one package's folder and not another's;
  an app that implements a crate's modules in several packages passes each list. Each entry is
  `implementing<CounterSpec>(CounterModule::class.java)`, so a class that is named in a declaration and does not
  exist, or does not extend its Spec, fails to compile there.
- Swift: `<Crate>Modules.swift`, an enum whose `vtables()` returns each module's vtable through the function
  `@RexcModule` exports it with (`_rexcVTable_<Class>()`, the C symbol `rexc_apple_<Class>_vtable`). Rust reaches a
  vtable by its C symbol at link time, as it does today; the app calls `vtables()` once when it starts Rexc so that a
  link with dead stripping keeps every module, and a class named in a declaration that does not exist fails to
  compile there. Swift has one module per target, so there is one file per crate.
- Every process that calls Rexc starts its own host with the same list (docs/WRITING-A-MODULE.md, "Starting Rexc in a
  process without React or an Activity"). Because the list is generated, a second process cannot be missing a module
  the first has.

### 6.7 The manifest

`generated/rexc.json` is the generator's model, written for tools: each module with its name, platforms and
implementing classes; each member, property and event with its canonical text and fingerprint (section 10.3); each
type with its layout. The Rust declarations are the input to Spec generation. The Bun and Node host reads the
manifest to find the library’s modules and verify their vtables. Its type generator reads the same file.

Its form, in full (keys in alphabetical order, so the header is the `generated` key on the second line; `rexc.json`
cannot carry a comment):

```text
{ "generated": "Generated by Rexc from <crate> (src). Do not edit.", "package": "<crate>",
  "modules": [ { "name", "javascriptName", "kotlin": "<class>" | null, "swift": "<class>" | null,
                 "platforms": ["android", "apple"], "rs", "source": "src/rexc.rs",
                 "members": [ { "name", "javascriptName", "kind": "function" | "property" | "event" | "installed",
                                "async", "platforms", "rs", "text", "fingerprint",
                                "setter": { "text", "fingerprint" } (a settable property),
                                "parameters": [ { "name", "swiftType" } ] (Apple),
                                "swiftReturnType": "<Swift type>" (Apple) } ] } ],
  "types": [ { "name", "kind": "record" | "enum" | "union", "layout": "<canonical text>",
               "fields": [ { "name", "swiftType" } ] (records),
               "values": ["<raw string>", ...] (enums) } ] }
```

Everything is listed, `rs` included (a member of a `rs` module is `rs`); a member's `platforms`
are its module's, less the other platform's for `#[rexc(android)]` or `#[rexc(apple)]`. `text` and `fingerprint` are
exactly what the Specs pin. Apple member parameters and record fields use the generated Swift names and type
spellings. A member with no result uses `Void`; an event’s parameter list describes its payload. The module and type
lists include all declarations from the crate. The type list also includes any dependency types reached by its own
types or members.

The Node host loads JavaScript-visible Apple modules and checks their registry names and the kinds and fingerprints
of all Apple vtable entries, including Rust-only members and setters. Each fingerprint covers the canonical types,
including the layouts of named types. Generated loaders can embed these checks and load the library without reading
the manifest again.

## 7. The generator

`rexc-codegen` is a library and a command line tool.

```text
rexc-codegen generate [--manifest-path <Cargo.toml>]... [--package <name>] [--declared-only]   write generated/
rexc-codegen check    [--manifest-path <Cargo.toml>]... [--package <name>] [--declared-only]   write nothing; fail if generated/ is stale
rexc-codegen explain  REXC0210                                                                print an error's full description
```

- **Several crates in one run.** The crates of a run are read and rendered in parallel, each crate once, and written in
  the order given (SYN.md); every crate that fails is reported, and `cargo metadata` runs once per workspace rather than
  once per crate. With `--declared-only` a crate
  with no library, or with nothing declared in it, is passed over quietly and gets no `generated/` folder:
  `rexc generate --all` uses it for the crates it finds in the app's Cargo workspace (docs/AUTOLINKING.md).

- **Finding declarations.** The generator asks `cargo metadata` for the package's library target (or its program, in a package without one) and walks its
  module tree from the root file, following Rust's path rules for inline modules, module files and `#[path]`. It skips `#[cfg(test)]` modules and collects every
  `#[rexc::module]` trait and impl, every `#[rexc::object]` impl and `#[rexc::listener]`, every type with a Rexc derive
  (`ErrorCodes` and `Json` included), every constant, service, provider and start hook, and every buffer layout. It reads
  source text with `syn`; it does not compile the crate, so it works on a crate that does not build yet. Flatcap's
  packages, the modules of one generated crate, are read as a crate each, with their `package.json` for a manifest
  (docs/AUTOLINKING.md, "Flatcap packages").
- **One reader.** The macros and the generator parse a declaration with the same crate (`rexc-decl`: the parser, the
  model, the checks and the canonical text). A declaration cannot mean one thing to `rustc` and another to the
  generator.
- **Types from other crates** are resolved through the crate's path dependencies that are Rexc crates, by reading
  their declarations the same way. A Rexc crate is one that depends on `rexc` (a normal dependency): the macros are its
  declarations, so a crate without it declares nothing and its sources are never read, as Nitrogen reads only `.nitro.ts`
  files. Each referenced type must have a Rexc declaration in its crate or an eligible path dependency. The check follows
  member parameters and results, closure signatures, and every record field and union payload, including nested
  collections. A path dependency with no library, or a proc-macro crate, holds none and is skipped.
- **Declarations must be written out.** A declaration produced by another macro is invisible to the generator. The
  macros detect this case when they can and report `REXC0106`: a proc macro's output carries its call's span, so a
  declaration whose name or `trait`/`struct`/`enum` keyword does not read as itself in the source came from one. A
  `macro_rules!` template is text in a file and passes, and so does a span with no source text (an IDE's expansion).
- **Where it runs.** By hand (`rexc generate`, `rexc-codegen generate`) and in CI (`rexc check`, `rexc-codegen check`);
  no Gradle, SwiftPM or Xcode build step runs it. Neither needs either platform's toolchain. Budget: 100 ms for a crate of 20 modules on a laptop, so it can run on every build.
- **Staleness is one command.** `check` compares every file byte for byte and lists the files that differ and the
  declarations that changed them (`REXC0402`): the modules, members and types named on a line that differs.
- **`--package`** picks a member of the workspace `--manifest-path` names; without it, the manifest is the crate's.
- **`[package.metadata.rexc]`** holds `kotlin-package`, `kotlin-dir`, `kotlin-file`, `swift-dir`, `swift-file`,
  `typescript-dir`, `typescript-file`, `manifest-dir` and `manifest-file`, each a string; **`[workspace.metadata.rexc]`** holds the same but
  `kotlin-package`, as defaults. Another key, a value that is not a string, a `typescript-file`, `kotlin-file` or
  `swift-file` that is not a `{name}` template ending in `.ts`, `.kt` or `.swift` (and naming a file, not a path), or a `manifest-file` that is not a `.json` file name (and naming a file, not a path or template)
  is an error (`REXC0403`).

## 8. Diagnostics

Errors are reported where the declaration is written. A procedural macro cannot set rustc's error code on stable Rust,
so the macros put the code first in the message and the help after it; rexc-codegen prints the same error in rustc's
form:

```text
error: [REXC0203] `Counter::greet`: a parameter takes `String` borrowed
       = help: write `&str`
  --> src/counter.rs:3:20
   |
 3 |     fn greet(&self, name: String);
   |                           ^^^^^^
```

```text
error[REXC0203]: `Counter::greet`: a parameter takes `String` borrowed
  --> src/counter.rs:3:20
   = help: write `&str`
```

- Every error names what it is about first, as written in Rust: `` `Module` ``, `` `Module::member` ``,
  `` `Type` ``, `` `Type.field` `` or `` `Type::Case` ``, and for the crate's own problems the crate or its manifest.
  Every error but a syntax error (`REXC0100`) ends with a help line that says what to write instead.
- Checks that need one declaration only run in the macro, so `cargo check` and the editor show them as typed.
  Checks that need the whole crate (duplicate type names, an unknown type, a union's JavaScript rules across files)
  run in the generator, which prints the same form with the same codes.
- Every code has a description (`rexc-codegen explain`). Codes are stable: `REXC01xx` declaration structure, `REXC02xx`
  types, `REXC03xx` names, `REXC04xx` generated-output and configuration problems.

| Code | Raised by | Meaning |
| --- | --- | --- |
| `REXC0100` | macro, generator | the source does not parse |
| `REXC0101` | macro | a module trait is generic, has a supertrait, or declares something other than methods |
| `REXC0102` | macro | a member's shape: `&self`, no body, no generics, not `unsafe`, `const` or variadic |
| `REXC0103` | macro | an attribute Rexc does not know, or one in the wrong place |
| `REXC0104` | macro | an event's shape: no receiver, at most one payload, no result, not a property or `async` |
| `REXC0105` | macro, generator | a conditional declaration or attribute, including a cfg-gated type reached by a member |
| `REXC0106` | macro | a declaration another macro produced, which the generator cannot see |
| `REXC0107` | macro | more parameters than a platform call takes, for a member or a closure |
| `REXC0108` | macro | a property's shape: synchronous, with a value and no arguments beyond the receiver. Rust object getters return the value directly |
| `REXC0109` | macro | a declared type's shape: a record is a struct with named fields, an enum's variants are units |
| `REXC0110` | macro, generator | a Rust-implemented module or object needs an inherent impl of a concrete named type |
| `REXC0111` | macro, generator | a Rust export must be safe and use named parameters and concrete types. Object methods and synchronous listener methods take immutable `&self` |
| `REXC0112` | macro, generator | a constant export must be public, unconditional and list one or more of TypeScript, Kotlin and Swift, with an optional valid TypeScript name |
| `REXC0113` | macro | a `#[rexc::module]` trait or impl is outside the configured `module-file` (only enforced when `[package.metadata.rexc] module-file` or `[workspace.metadata.rexc] module-file` is set) |
| `REXC0115` | macro, generator | a `#[rexc::service]` trait's shape: public, not generic, `Send + Sync`, only `&self` methods that a `dyn` can call (section 17) |
| `REXC0116` | macro, generator | a `#[rexc::provide]` impl's shape: a plain, non-generic impl of a service trait for a named type |
| `REXC0117` | macro, generator | a `#[rexc::start]` function's shape: public, no parameters, no result, not generic, `async`, `unsafe` or `extern` |
| `REXC0118` | macro | a `#[rexc(installed)]` member's shape: no receiver, no result, synchronous, 1 to 8 owned `rexc::Closure` or `rexc::AsyncClosure` parameters, not `js` |
| `REXC0119` | generator | a `rexc_buffer::layout!` with a generated view is unconditional and nests only layouts whose crate generates their view |
| `REXC0201` | macro | a type with no Kotlin, Swift or JavaScript form |
| `REXC0202` | macro, generator | an unknown type: a path Rexc does not know, or a name no Rexc crate declares |
| `REXC0203` | macro | borrowing: a parameter is borrowed (`&str`, `&[T]`, `&T`), anything else owned |
| `REXC0204` | macro | `i8`, `i16` or `u64` on a module with a Kotlin implementation |
| `REXC0205` | macro | `rexc::Url` or `rexc::Date` on a module with a Kotlin implementation |
| `REXC0206` | macro, generator | a closure outside a borrowed member parameter. Keep accompanying data in a record and pass the closure separately |
| `REXC0207` | macro | a map whose keys are not strings |
| `REXC0209` | macro, generator | a nullable buffer on Android. Take `&rexc::RexcBuffer` or return `rexc::RexcBuffer`, with an explicit convention for absence |
| `REXC0210` | generator | a member JavaScript calls reaches a union JavaScript cannot tell the cases of apart |
| `REXC0211` | macro, generator | a fallible Rust export must declare `Result<T, E>` with a named error that implements `rexc::ErrorCodes` |
| `REXC0212` | macro, generator | a union tag must be declared once, as a non-empty string |
| `REXC0213` | generator | a tagged case must have named fields or one record payload, with no field named after the tag |
| `REXC0214` | macro, generator | a declared error uses unit or named-field variants with distinct non-empty codes and valid message templates, and each fallible Rust export must name a declared error enum |
| `REXC0215` | generator | a union reaches JavaScript through both a Rust implementation and a Kotlin or Swift implementation |
| `REXC0216` | generator | an unsupported constant expression, type or reference |
| `REXC0217` | generator | constant arithmetic is invalid or overflows its Rust type |
| `REXC0218` | generator | a constant cannot be exported exactly to a requested language |
| `REXC0219` | generator | a Rust object has unsupported ownership or placement, or a listener appears outside a direct parameter |
| `REXC0220` | macro | a `rexc::SharedRef` inside another type, or in an async closure |
| `REXC0221` | generator | the source of a type with `rexc::Json` does not tell its JSON: a function or a hand-written impl decides it, or a type is unknown |
| `REXC0222` | macro | the functions of an impl with `#[rexc::commands]` take `&self` and then owned values that JSON can carry, and have no type parameters. One with `#[rexc::test_export]` has no `self`, and may borrow with `&`. |
| `REXC0301` | generator | a shared output name, or a type reference with more than one candidate crate |
| `REXC0302` | macro | two members that would share a generated name |
| `REXC0303` | macro, generator | a reserved name or a hard keyword of an implementing language |
| `REXC0401` | generator | a type or closure Kotlin modules of several packages use, with `kotlin-package` unset |
| `REXC0402` | generator (`check`) | `generated/` differs from what the declarations produce |
| `REXC0403` | generator | the package cannot be read: `cargo metadata` fails, no library, an unknown setting |
| `REXC0404` | generator | generated files share a destination (two crates, or a file Rexc did not write in a directory of hand-written files) or exported constants share a name |
- The platform compilers keep the errors that are theirs: a missing or mistyped override is Kotlin's or Swift's own
  error, pointing at the implementing class.
- Run-time codes keep their `ERR_REXC_*` names (DESIGN.md). The ones a declaration can now rule out at compile time
  are removed, among them `ERR_REXC_NO_MEMBER` for a forgotten annotation and the closure-arity failure.

Names are checked at the declaration too: the reserved names of the generated API (`get`, `try_get`, `bind`,
`bind_as`, `raw`, `mock`, `subscribe_all`, `signatures`), two members that would share a generated name (`REXC0302`),
an event and a member with one JavaScript name, and the hard keywords of each language the module is implemented in (`REXC0303`), for which the fix is `#[rexc(name = "…")]`.
Modifier and contextual keywords (`open`, `data`, `value`, `override`, `final`, `get`, `set`, …) are legal names. The
event-emitter names a module object has on Bun and Node are checked only when the library loads
(`ERR_REXC_RESERVED_NAME`).
Generated record and union fields use backticks where Kotlin or Swift needs them. A keyword in another language
does not affect those declarations.

## 9. Implementations

What an implementing class may and may not do:

- It holds platform state and calls platform APIs. It may hold `perActivity` state, start threads, keep closures.
- Its members may be called from any thread, by Rust or JavaScript, as `@Rexc` members are today.
- It is created once per process by Rexc, before any JavaScript runtime, and lives for the process (Android: until
  the host closes).
- It does not declare what Rust can call. To add, remove or change a member, edit the Rust declaration and
  regenerate; the compiler then points at every implementation that has to follow.
- A member that exists on one platform only is declared so in Rust. An implementation never grows a Rust-callable
  member the other platform's callers cannot see.

## 10. Runtime contract

### 10.1 Unchanged

The instance model, the three callers, Expo's binary format as the one codec, hosts and host discovery, `rexc::Result`
and `rexc::AsyncCall` and cancellation, `rexc::Bound`, closures' inline execution and re-entrancy, the shared listener
count, `RexcBuffer`, `SharedRef` ownership, per-activity state, the append-only `rexc_api` table, the `JNIEnv` rule and
the Node half's role are as DESIGN.md states them.

### 10.2 Transport is decided by the declaration

Today Android's compiler plugin decides which values ride JNI slots and which the binary buffer, and Apple's macro
picks the `direct`, `buffer` or `async` ABI, each from the platform's types. With no platform compile before
generation, the rule belongs to the declaration, and it is a function of the declared types alone:

| Declared type | Android | Apple |
| --- | --- | --- |
| `bool`, integers and floats that are not optional | a JNI slot | a C value when every parameter and the result are scalars (`direct`), else the buffer |
| bytes, optional or not, primitive slices as parameters, `rexc::RexcBuffer`, `rexc::SharedRef` as a member's parameter or result | its own JNI slot | the buffer (bytes, or a pointer as an `i64`) |
| a closure | an object slot | a context pointer and a function pointer |
| a `String` result | a JNI string | the buffer |
| everything else (string parameters, `rexc::ActivityId`, optional scalars and primitive slices, records, enums, unions, lists, maps) | the thread's binary buffer | the buffer |
| `async fn` | Expo's suspend trampoline | the `async` ABI |

The macro applies the rule to the syntax of each parameter, the generator applies it to the model and **pins the
result in the Spec** (an annotation argument on each member). Android's plugin still derives the shape from the
Kotlin types for the trampoline it generates, and fails the build if it disagrees with the pinned shape
(`REXC_SPEC_TRANSPORT`): that can only mean a Spec edited by hand or a bug in Rexc, never a user error.

### 10.3 Fingerprints and drift

- Each member has a **canonical text**: DESIGN.md's grammar (`i32`, `string`, `bytes`, `T?`, `[T]`, `{string:T}`,
  `Name{field:T,…}`, `Name{raw|raw}`, `Name(Member:T|Tag:tag)`, `fn(A,B)->R`, `ref`, `async (A)->R`), with record
  layouts inlined and a back-reference where a type contains itself. Its **fingerprint** is the 64-bit FNV-1a of
  that text.
- There is one fingerprint per member for both platforms, computed from the declaration. It replaces Android's
  fingerprint over Kotlin-named text and Apple's whole-module signature string.
- The generator pins each fingerprint in the Spec. The platform compiles it into the member table (Android) or the
  vtable (Apple). Rust computes the same fingerprint for the declaration it was compiled from, once, when the module
  binds, through `rexc::Wire`, and compares.
- **What drift now means.** Kotlin and Swift cannot drift from their Spec, because the compiler holds them to it.
  The Spec cannot drift from the declaration in a checked build (`rexc-codegen check`). What remains is a Rust library
  and a platform binary built from different revisions of the declaration, and that fails at bind with
  `ERR_REXC_DRIFT`, naming the member and printing both canonical texts.
- Because one declaration feeds both platforms, the step that compared an Apple manifest with an Android one, and
  every "declared differently on the two platforms" error, is gone.

### 10.4 Dispatch

A call takes the path it takes today. On Android, Rust binds a member by name and shape and calls the trampoline
Expo's plugin generated; the trampoline now targets the implementing class's override of the Spec member (or the
Spec member itself, if the Spec gives it a body), a direct call as today's. On Apple, Rust calls the thunk in the vtable, which calls the protocol requirement on the registered
instance. Neither adds a hop, an allocation or a lookup per call; section 13 makes parity with today's numbers an
exit criterion.

## 11. Testing

Mocks are today's, now expanded from the declaration:

- `<Module>Mock` has one method per declared member, with the declared parameters, returning `rexc::Result<T>`.
  `Counter::mock(fake)` installs it under the process-wide guard; `emit_<event>` sends an event to Rust listeners;
  `rexc::mock::activity` reports activities; `hold()` keeps a closure.
- A module is its mock on every platform it has no implementation for, and on any platform with the `mock` feature.
  Since the caller API no longer comes from a manifest, a mock build needs nothing generated at all: no Gradle, no
  Swift, no `generated/`.
- Each platform's Spec makes an implementation testable in its own language as well: a Kotlin or Swift unit test
  constructs the implementing class and calls its overrides directly.
- Rexc's conformance suite (the type matrix of rexc-android-testkit and rexc-apple-fixture) is rewritten once against
  one declaration, and asserts for every type and position that the macro, the generator, Kotlin and Swift agree on
  transport, canonical text and bytes.

### Tests in TypeScript

The Rust of a test can be called from TypeScript, so that a new or changed case compiles nothing. `rexc generate --tests`
(`rexc check --tests` compares, and `rexc-codegen` has both too) reads what `generate` passes over: what is under `#[cfg(test)]`, or a `cfg(all(...))` with `test` in it,
in a crate's library, its programs and its integration tests. Each file there with `#[rexc::commands]` gets a client of its own
beside it, named by `typescript-file`: `tests/keeper_probe.rs` gives `tests/keeper-probe-commands.gen.ts`, and
`tests/keeper-probe-json.gen.ts` for its types.

```rust
#[cfg(test)]
mod probe {
    use super::*; // private items included

    #[derive(Default)]
    struct KeeperProbe { keeper: RefCell<Keeper> } // what one test keeps between its calls

    #[rexc::commands(test)]
    impl KeeperProbe {
        fn focus(&self, window: Window) -> Option<Window> { self.keeper.borrow_mut().focus(window) }
    }
}
```

`test` serves the commands of the type's default value to the test, and `test = KeeperProbe::new(3)` those of another one (the
`testing` feature of `rexc`, in `[dev-dependencies]`). The value may be any expression, so a type without fields is `test = KeeperProbe`.
An app's own commands can be served in the same way, and the tests then have a client of their own for them.

A function that JSON can carry the parameters and the answer of needs no such module. It is opened where it is, private or not:

```rust
#[cfg_attr(test, rexc::test_export)]
fn strokes(text: &str) -> Option<Vec<Key>> { ... }
```

The exported functions of a module are one client, named after the module: `createTyping(call)` in
`typing-commands.gen.ts` beside `typing.rs`. Parameters may borrow (`&str`, `&[T]`, `&T`, and `Option`s of them), but not
as `&mut`. Both marks also write an ignored `#[test]` that serves the module or the value, whose path is `servesTyping` or
`servesKeeperProbe`. The test starts the test program with `--ignored --exact` and that path, and with a connected socket as the descriptor that
`REXC_TEST_FD` names. What a device or another language starts gets `REXC_TEST_SOCKET` instead, the name of a socket to connect to. Rust first writes
`{"ready": true}`. Then a line `{"command", "arguments"}` gets a line `{"answer"}` or `{"error"}`, in order.

`openRust` of `@improvelabs/rexc/test` does that for any test runner. Each call of it starts a process of its own, so no
test sees another one's state, and a panic rejects with what it printed:

```ts
import { openRust } from "@improvelabs/rexc/test";
import { createTyping, servesTyping } from "../src/typing-commands.gen";

test("a letter without a key", async () => {
  await using typing = await openRust(createTyping, { program, serves: servesTyping });
  expect(await typing.strokes("é")).toBeNull();
});
```

`program` is what `cargo test --no-run --message-format=json` names. Building it, and knowing when it is out of date, is
the project's. `cwd` and `env` are the folder it starts in and its variables.

The end of the scope closes the connection and waits up to ten seconds for the program to end by itself, so what the test holds in Rust is dropped. If the
program then fails, as with a panic in a `Drop`, so does the test.

**As a fixture.** Each client also has a descriptor of its name, `KeeperProbe` or `Typing`, with `crate`, `serves` and `create`. `lazyRust(Typing, open)` is a
client that calls `open` at its first call, so a test runner's fixture can have one for each test, and those that call nothing start nothing:

```ts
const test = base.extend<{ typing: ClientOf<typeof Typing> }>({
  typing: async ({}, use) => {
    await using typing = lazyRust(Typing, (create) => openRust(create, { program, serves: Typing.serves }));
    await use(typing);
  },
});

test("a letter without a key", async ({ typing }) => {
  expect(await typing.strokes("é")).toBeNull();
});
```

- **Around the calls.** `rexc::testing::serve_with(|command, arguments| rexc::block_on(probe.call(command, arguments)))` is what the
  mark's `#[test]` does. Write it, in a function of the same module with `#[rexc::test_entry]`, where a guard has to live as long as the test, or a
  loop runs work of its own between the calls. `#[rexc::commands(test_entry = serve)]` tells the client the function's name. Such a function can
  also play another program that a test starts.
- **Without Rust's harness.** In a crate all of whose tests are in TypeScript, set `harness = false` for the library and give its tests a `main`:

  ```rust
  #[cfg(test)]
  fn main() -> std::process::ExitCode { rexc::testing::main() }
  ```

  It takes the harness's options, so nothing else changes. What serves a test then runs on the main thread, and a panic of any other thread fails the
  test, unless it called `rexc::testing::expect_panics()`. **Rust leaves out every ordinary `#[test]` of such a crate, without a word.**
- **A `main` of your own.** A test with `harness = false` can also call `serve_with` in its `main`. `args: []` then takes the place of what
  `openRust` gives Rust's test harness.
- **On an Android device**, `android: { serial }` runs the program for `aarch64-linux-android` in the shell, where `program` is its
  path, such as `/data/local/tmp/tests`. Putting it there is the project's. It connects through `adb reverse`, ends when the
  test does, and is killed after ten minutes. The shell has no app's permissions and no Kotlin.
- **As WebAssembly**, `page: true` runs it in a process of Node. Build it with `cargo test --no-run --lib --target
  wasm32-unknown-unknown`, and give `wasm-bindgen --target experimental-nodejs-module` the result. `program` is the module that it writes.
  The test harness doesn't run there: `rexc::testing` exports what answers the same lines. `async` commands may wait for
  what the page's event loop does. `serve_with` has no such form.

- **The module is read where it is**, so its commands take and answer the crate's own types with `rexc::Json`, and those of the
  crates that it or its tests depend on.
- **An app gets nothing of it.** `generate` writes the same files whether a crate has tests or not, and neither command removes or
  replaces a file of the other. What serves the calls is under `cfg(test)`, which only test programs have.
- Two files of tests may each have a type of one name: a client has only the types that its own commands reach.
- What carries the calls is the test runner's, as for other commands.

#### Swift

A test calls internal Swift the same way, in a macOS process. `@RexcTest` goes on a declaration of a test target that has
`@testable import` of the module under test. An empty extension needs no wrapper: it opens what the module declares.

```swift
import RexcTesting // a product of Rexc's Swift package, for test targets only
@testable import Depot

@RexcTest extension Shelf {}                          // every member that is not private
@RexcTest(only: "hold", "held") extension Lamp {}     // these, when others can't be opened
@RexcTest func half(of value: Double) -> Double { value / 2 }
```

`rexc swift-tests --tests Tests/DepotTests --sources Sources/Depot` reads the sources with swift-syntax and writes, for
`ShelfProbe.swift`, `ShelfProbe.gen.swift` beside it and `shelf-probe-commands.gen.ts` (`--typescript` names another
folder, and `--swift-file "-{name}.swift"` and `--typescript-file "-{name}.ts"` other names).
Both are committed, and `--check` compares them. `swift build --build-tests` builds the program.

```ts
import { openSwift } from "@improvelabs/rexc/test";

test("a shelf that is full", async () => {
  await using probe = await openSwift(createShelfProbe, { bundle, serves: servesShelfProbe });
  await using shelf = await probe.Shelf.create(1);
  expect(await shelf.put({ label: "a", size: "small" })).toBe(1);
  await expect(shelf.put({ label: "b", size: "small" })).rejects.toThrow("Overloaded");
});
```

- **Members** may be static or not, `throws`, `async`, `mutating`, and on any actor. A property is a function (`held()`), and
  `setNote(value)` sets one. An initializer is `create`. Two of one name need `@RexcTest(name: "other")`. A default isn't used: the
  test passes the argument.
- **Values** are numbers, `Bool`, `String`, `URL`, `UUID`, `Data` (base64), Core Graphics' points, sizes and rectangles (arrays, as
  `Codable` writes them), structs, enums with `String` raw values, and optionals, arrays, sets and dictionaries of these. A struct or
  an enum that isn't `Codable` is given its JSON in the generated Swift, if its stored properties aren't private. An answer can
  also be a tuple: an object if its values have names, else an array.
- **A type with open members that aren't static is a handle.** Swift keeps the object, or the struct in place, until the test
  disposes it. A handle can be an argument or an answer, but not inside another value.
- **What Swift throws** is the `cause` of the rejection: the JSON of an `Encodable` error, else its text. An integer that JavaScript
  doesn't hold exactly is refused in both directions.
- **Calls run one after another on the main actor**, which is free while an `async` one waits. As in an XCTest, a function that
  isn't `async` and waits for the main thread waits forever.
- Closures, generics, `inout`, `Date` and structs that write their own JSON are errors at their declaration. A function in
  the test target says what to do with them.
- **An app gets nothing of it**: the marks, the generated Swift and `RexcTesting` are only in the test target.

**An iPhone app's Swift** runs on the Mac too, UIKit included, as a bundle for Mac Catalyst. It is the iOS branch of the code:
`os(iOS)` and `canImport(UIKit)` are true. Only `targetEnvironment(macCatalyst)` differs.

```sh
rexc swift-tests --tests Tests/CounterTests --sources Sources/Counter --catalyst
swift build --build-tests --triple arm64-apple-ios18.0-macabi   # leaves .build/out/Products/Debug-maccatalyst/CounterTests.xctest
```

- `openSwift(createCounterProbe, { bundle, serves: servesCounterProbe, catalyst: true })` starts it. `xctest` is a macOS program and refuses
  such a bundle unless `DYLD_FORCE_PLATFORM` is 6, which `catalyst` sets. Apple doesn't document that variable.
- `UIEdgeInsets` can cross, as top, left, bottom and right.
- A binary framework that SwiftPM copies beside the bundle may have lost its signature, and dyld then says "not valid for use in process":
  `codesign --force --sign - <framework>` after the build.
- There is no app in the process: no scene, no window on a screen, and none of the app's `Info.plist` or entitlements.

**With the app's Rust library:** build the link crate for the same platform, and link it into the test bundle. The modules that it registers
and the closures that it gives Swift are then the real ones.

```sh
cargo rustc -p rexc-app --lib --release --target aarch64-apple-ios-macabi --crate-type staticlib
```

- `rexc_link_start()` starts it, as the app does when it is loaded. Give the test a home folder of its own (`env`: `HOME` and
  `CFFIXED_USER_HOME`) if the start writes files.
- The library needs `rexc_apple_<Class>_vtable` of each Swift module. One whose Swift isn't in the bundle can return a table of zeros: binding
  that module then fails with an error, and the others work.
- `rexc::js::find` (`rexc-jsi/Registry.h`, in `RexcCoreC`) has what is registered for JavaScript.

**On a phone: not built.** This is how `openSwift` would start there, for what Catalyst hasn't got: the app's own process, the camera, ReplayKit, real entitlements. The probes, clients and tests stay as they are, and only the start differs:

```ts
const phone = shareSwift(createCounterProbe, { xctestrun, device, serves: servesCounterProbe });
```

1. **Build** (not in `openSwift`): `xcodebuild build-for-testing` with a unit test target whose `TEST_HOST` is the app. It leaves the
   `.xctestrun` file. The test target has the same probes and `RexcTesting`.
2. **Start**: `openSwift` copies the `.xctestrun`, adds a random token to the target's `EnvironmentVariables`, and runs
   `xcodebuild test-without-building -xctestrun … -destination id=<device> -only-testing:CounterTests/RexcServes_…/testServes`.
3. **Connect**: a Unix socket doesn't reach another device. `RexcTestServer` would listen on a TCP port that the system picks, print it, and
   Node would connect through the tunnel that Xcode's CoreDevice keeps to the phone (`devicectl device info details` has its
   address). The phone listens, because an app that connects to the local network makes iOS ask the person who holds it. The first
   line has to be the token. Then the protocol is the one of the Mac.
4. **Share**: installing and starting takes seconds, so one run serves a file of tests, as `shareKotlin` does. It can't undo what a test left in
   statics: a test that needs a fresh process opens one of its own.
5. **End**: closing the connection ends the test, and with it `xcodebuild`. If `xcodebuild` ends first, all calls reject with what it printed.

To be found out first: whether the tunnel lets a test's port through, and whether listening alone makes iOS ask.

#### Kotlin

`@RexcTest` opens an internal declaration, where it is or in a helper of the test source set. The Gradle plugin
`dev.improve.rexc.testing` (`packages/dev/improve/rexc/android/testing`) does the rest, in projects with `org.jetbrains.kotlin.jvm`,
`com.android.library` or `com.android.application` (made with Android Gradle Plugin 9.2.1, with its own Kotlin or with Kotlin's plugin). The npm
package has it as source, so that it always fits the TypeScript beside it. In `settings.gradle.kts`:

```kotlin
pluginManagement { includeBuild("node_modules/@improvelabs/rexc/android/testing") }
includeBuild("node_modules/@improvelabs/rexc/android/testing") // For the artifacts that the plugin adds.
```


```kotlin
@RexcTest
internal class Till(private val limit: Int) : AutoCloseable {
    fun pay(coins: Int): Int { ... }
    override fun close() { ... }
}
```

```ts
import { openKotlin } from "@improvelabs/rexc/test";
import { createTill, servesTill } from "../src/main/kotlin/example/till-commands.gen";

test("a till counts", async () => {
  await using client = await openKotlin(createTill, { launch: "build/rexc-testing/launch.json", serves: servesTill });
  await using till = await client.Till(10);
  expect(await till.pay(2)).toBe(2);
});
```

| Task | What it does |
| --- | --- |
| `rexcTestingTypes` | Writes the client of each Kotlin file beside it (`rexcTesting { typescriptFile }` names it), to be committed: TypeScript is checked without Gradle. |
| `rexcTestingCheck` | Fails if a client is missing, differs or has no Kotlin any more. Part of `check`. |
| `rexcTestingPrepare` | Compiles the unit tests and writes `launch.json`, which says how to start them. |

- **Marks.** A function or property of a file or an `object`; an `object` with all that it declares; a class, whose objects stay
  in Kotlin while the test holds a handle. A marked class opens its primary constructor and all that it declares and that isn't
  private, or only what in it is marked too. A companion is `TillCompanion`. Private Kotlin can't be opened.
- **Values.** Numbers, `Boolean`, `Char`, `String`, enums, data classes, `List`, `Set`, primitive arrays, `Map` with strings or an enum
  as keys, and nullable ones. A `Long` that JavaScript doesn't hold exactly is refused on both sides. Anything else (a function, a
  sealed or generic class, a platform's class) is an error at the declaration: a helper in the test source set takes plain values
  instead. Arguments with a default have to be given.
- **Handles** can be answers and arguments, also in lists. The end of `await using` forgets the object and calls its `close`. The end of the client
  does so for all that are left, the newest first, unless a call is still unanswered. What a `close` throws rejects it.
- **Errors.** What Kotlin throws rejects its call, with `type`, `message`, `stack`, `cause` and the exception's own `code`, if it has one, in the error's `cause`. An error that no
  thread catches, or a full stack or heap, ends the JVM and rejects with what it printed.
- **Suspend functions** are waited for, one call at a time. A call can't wait for a later one of the same test.
- **An app gets nothing of it.** The annotation isn't in the class file. What serves the calls is generated into the test compilation,
  which Kotlin associates with `main`, so nothing is opened by reflection. The runtime needs only kotlinx.serialization's JSON tree,
  as a dependency of the tests.
- **The generator** reads the source with KSP, run as a program over `main` and `test` together. In the compiler, KSP or a plugin would see
  `main`'s marks only while it compiles `main`, whose output would then have to carry them, and a plugin would also be tied to the
  project's compiler.

`PostedTasks` of the runtime takes the place of a `Handler` that code gets as an argument: `post` keeps a task, and `run` runs those that wait
when the test says so.

A test's process starts as the project's own unit tests do: `launch.json` has the class path, JVM arguments, system properties and
environment of their Gradle task (`test`, `testDebugUnitTest`), and `rexcTesting { jvmArguments }` adds more.

**Android modules.** `rexcTesting { variant }` is `debug` unless it is set. The generator reads the variant's source folders and
generated sources, and those of its unit tests, into which what serves the calls is compiled. The TypeScript is the same for each
variant, except that a file which only some variants have gets its client from those. Without Robolectric, Android's classes do what
`testOptions.unitTests` says: throw, or return defaults with `isReturnDefaultValues`.

`otherVariants = listOf("release")` prepares more of them, such as one that has to leave something out: `rexcTestingPrepareRelease` writes
`rexc-testing/release/launch.json`. Their unit tests must be turned on, which Android's plugin does for `release` only when asked.

**Robolectric.** `@RexcTest(robolectric = true)` on one declaration has its whole file run under the Robolectric that the project has as a
`testImplementation`. It is the mark's and not the project's choice, since only a helper for a view needs it, and the other files
of a module start 15 times faster without it.

- Calls run on the main thread. What they post to it runs before the next call, and while a suspend function is waited for. A delayed
  task runs only in such a wait, during which Robolectric's clock goes on with the real one. A task that throws ends the process.
- `robolectric.properties` in the test resources sets SDK, qualifiers, graphics and the rest, also for one package.
- Robolectric downloads Android's classes when a test first needs them, into `~/.m2` or the unit tests' system property `maven.repo.local`.
  That can take longer than a test may: open a client once in `beforeAll`, with a long timeout.
- One `openKotlin` takes about 1.7 seconds. 0.45 of them are SQLite's native library, which `sqliteMode=LEGACY` in `robolectric.properties`
  leaves out, and the rest is mostly Android's classes. The tests of a file can share that:

```ts
const pictures = shareKotlin(createPictures, { launch, serves: servesPictures });
afterAll(() => pictures.close());

test("a picture is laid out", async () => {
  await using client = await pictures.open(); // 8 ms after the first
});
```

  Each `open` has handles, an application and a main looper of its own, as each test of JUnit has. What Kotlin keeps in an `object` or a
  file stays from the test before, as do threads, so this is never the default. A crash fails its test, and the next `open` starts again.

**A device.** `rexcTesting { deviceTests = true }` opens what `main` and `androidTest` mark to tests that run on an emulator or a phone, with
the same generated client. The project needs `androidx.test:runner` as an `androidTestImplementation`, whose `AndroidJUnitRunner` (or a
subclass) its `testInstrumentationRunner` is.

```kotlin
@RexcTest
internal class ShownBoard : AutoCloseable { // in src/androidTest/kotlin
  private val activity = launch<BoardActivity>()
  fun colors(columns: Int, rows: Int) = activity.board.drawn().colors(columns, rows)
  override fun close() = onMain { activity.finish() }
}
```

```ts
await using client = await openKotlin(createBoardTests, { launch: "build/rexc-testing/device.json", serves: servesBoardTests });
await using shown = await client.ShownBoard();
expect(await shown.colors(2, 1)).toEqual([["#ff0000", "#0000ff"]]);
```

| Step | What it does |
| --- | --- |
| `rexcTestingDevicePrepare` | Builds the APK of the tests, and of the app that they test, and writes `device.json`. |
| `rexc kotlin-install <device.json>`, or `installKotlin({ launch })` | Installs the APKs whose SHA-256 differs from the device's, with all permissions that they ask for. Once, before the tests. |
| `openKotlin`, `shareKotlin` | Refuse an APK that isn't the one built last, and start the tests' process. |

`rexcTestingTypes` and `rexcTestingCheck` cover `androidTest` too.

- **The device** is `serial`, or `ANDROID_SERIAL`. Without one it is an error, also if only one is attached: that could be somebody's phone.
- **A process for each `openKotlin`**, as on a JVM: `am instrument` starts it, and `am force-stop` ends it. An app can have only one, so a second client
  of it is refused until the first is closed, also from another test run. Files, preferences and keys of the app stay from test to test.
  `shareKotlin` keeps the process. It ends the activities of the client before that `launch` started.
- **Calls run on the instrumentation's thread**, as JUnit's tests on a device do, so the main thread is free. `onMain { }` runs a block there, and what it
  throws rejects the call, where `runOnMainSync` would end the process.
- **Waiting is Kotlin's**, not a loop in TypeScript: `waitForFrame()` until a frame is drawn, `waitUntil("two taps") { … }` and `waitFor` for a condition on the main
  thread. An event goes into a `LinkedBlockingQueue`, and a function of the helper takes the next one from it.
- **Pictures** are `view.drawn()` or any `Bitmap`. `colors(columns, rows)` answers the colour in the middle of each cell, and `png()` all of it in base64. What
  the system composes (a `SurfaceView`, a window) needs the helper's own `PixelCopy` or `ImageReader`.
- **`arguments`** of `openKotlin` are what `InstrumentationRegistry.getArguments()` has. A device has no `env`.
- **Activities and an `Application` for the tests** are in `androidTest` and its manifest. An application's tests run in the app's own process, with its
  `Application`, or that of a runner of the project's.
- **The end of the process** rejects its calls with what the device's log says: the exception, the tombstone of native code, an ANR, or why Android ended
  it, and the last lines that the process logged. A device that is gone is named. A main thread that hangs without an ANR is the test runner's timeout.
- **If the test run is killed**, the app ends too: it holds a connection that ends with the run.
- **Not possible:** APKs split by ABI or density, a build type other than `testBuildType`, and tests obfuscated by R8.

The computer connects to an abstract socket of the app through `adb`'s server, and not the app to the computer (`adb reverse`): Android lets `adb` connect to
an app's socket, but gives apps no right to connect to one of `adb`'s, and with TCP the app under test would need the permission `INTERNET`. Other apps
can't use the socket, which accepts only the shell and root. `AndroidJUnitRunner` takes the class that serves from the argument `runnerBuilder`, so nothing has
`@Test`, and `connectedAndroidTest` runs nothing of it.

## 12. Platform differences kept visible

One declaration does not pretend the platforms are the same:

- A member can be `#[rexc(android)]` or `#[rexc(apple)]`, and a module can have one implementation only.
- Activities exist on Android only; `rexc::ActivityId` exists everywhere so code compiles and is tested everywhere.
- `#[rexc(main_actor)]` isolates on Apple only.
- A `SharedRef` names a different class per platform, and its allowed positions differ slightly (DESIGN.md).
- Kotlin holds small unsigned integers in wider signed types with range checks; Swift has them natively.
- The buffer snapshot rule, text transcoding costs and the JavaScript form of buffers differ as DESIGN.md describes.

## 13. Stages

There is no compatibility window. Each stage replaces the class-first mechanism it supersedes and converts Rexc's own
samples and tests in the same change; `trunk` may be broken between stages, and nothing is built to keep an old
module working. S1, S2 and S3 proceed in parallel: the Android and Apple halves are built against Specs written by
hand in the form of Appendix A, and take the generator's output as soon as S0 emits it.

| Stage | What lands | Done when |
| --- | --- | --- |
| S0 Declarations | `rexc-decl`: parser, model, checks, canonical text, fingerprints, transport rule. | Golden tests cover every row of section 5.4 and every error code; the canonical text of Rexc's sample modules equals today's. |
| S1 Rust half | `#[rexc::module]`, the derives, `rexc::Wire`; caller API and mocks expanded in place. | Rexc's sample crates declare their modules in Rust and their mock tests pass with no generated Rust file and no build script. |
| S2 Android | Kotlin Spec, types and callback interfaces from the generator; `@RexcSpec` in the compiler plugin (member table and JavaScript binding from the Spec, pinned shape and fingerprint, events owned by the Spec). | JVM and device suites pass against Spec-first modules; a call costs the same as class-first within measurement noise; generation takes no Kotlin compile. |
| S3 Apple | Swift Spec and types; `@RexcSpec` on the protocol producing the Rust, Node and JavaScript halves. | The Apple fixture and Node host suites pass against Spec-first modules, with the same call costs. |
| S4 Tooling | `generated/` layout and `check`; Gradle and SwiftPM integration; TypeScript output; generated registration; `rexc-codegen explain`. README, the tutorial and DESIGN.md rewritten around declarations. | A new module is written from the tutorial with no hand-kept list, manifest or build script. |
| S5 Sweep | Remove class-first declarations and binding generation from platform sources. The Node host reads the Rust generator’s manifest. | Nothing in Rexc's tree or tests declares a Rust-callable member outside a Rust declaration. |
| S6 Errors | `rexc::ErrorCodes` and `throws`. | Declared codes round-trip on both platforms and in TypeScript. |
| S7 Closures | Scoped closures; unboxed record arguments for every closure. | The per-frame closure benchmarks allocate nothing on Android for record and primitive signatures alike. |
| S8 Objects | `#[rexc::object]`. | An object's lifetime tests pass from Rust and JavaScript on both platforms, including release on drop and on host close. |

**Converting an existing module**: a one-time tool reads the manifest the last class-first build produced and writes
the equivalent `#[rexc::module]` trait and type derives, since that generator already knew every member. The class
then extends its Spec, its members gain `override` and lose their annotations, and its events move to the Spec. The
compiler lists what is left. Modules are converted in one pass, not kept running on the old shape meanwhile. The tool
is not part of Rexc's shipped surface: it was `rex-convert` in `rust/rex-codegen`, and S5 removed it with the manifest
generator, so a module still class-first is converted with `cargo run -p rex-codegen --bin rex-convert` at revision
`f5ac3ccf`, the last that has it.

## 14. Risks and open questions

1. **Swift: the binding from a protocol.** S3 assumes `@RexcSpec`, attached to the generated protocol, can emit the
   three halves in an extension that calls requirements on the instance, and that Expo's macro implementation can be
   run over requirements instead of a class. If Expo's JavaScript half cannot be produced that way, the fallback is
   to generate it as source from the same model in `rexc-codegen`, which keeps the implementing class free of
   annotations at the cost of tracking Expo's expansion by hand. Marking members again in the class is not an
   acceptable fallback.
2. **Kotlin: events owned by the Spec.** Expo's plugin binds an `event()` initializer inside a module class. If it
   cannot be made to bind one inside the abstract Spec, the Spec declares `abstract val onName: Event<T>` and the
   implementation writes one line per event (`override val onName = event<T>()`); a missing line is still a compile
   error. Resolved on Android (S2): the plugin binds the Spec's `event()` initializers, so events stay in the Spec.
3. **Expansion in place.** If some part of the Rust caller API cannot be expanded without knowledge of the whole
   crate, that part is generated into `generated/crates/` and included by the macro. What users write does not change.
4. **Editor cost.** `#[rexc::module]` on a large trait expands to a large API. The expansion must stay cheap enough
   for rust-analyzer; the budget is 5 ms per module, measured in S1.
5. **The 8-parameter limit** is Expo's. Lifting it for `rs` members is possible later and deliberately not
   specified, so that one rule holds for every member.
6. **Spec members JavaScript calls on Android.** Expo's JavaScript binding must be generated from inherited,
   abstract declarations. The plugin reads annotations only on a module class's own members today; S2 changes that in
   the plugin's member collection and in the checkers that reject `@Rexc` outside a module class. Resolved (S2): the
   plugin reads the Spec's members and binds each to the implementing class's override.
7. **Objects and Expo's shared objects.** S8 depends on what Expo Modules 2.0 offers for classes with members on
   each platform; the Rust contract of section 5.9 does not.

## 15. Before and after

| | Rexc before this spec (class-first) | Rexc after this spec | Nitro Modules | Expo Modules 2.0 |
| --- | --- | --- | --- | --- |
| Source of a module's shape | the Kotlin or Swift class | a Rust trait | a TypeScript spec | the Kotlin or Swift class |
| What the implementer writes | an annotated class | overrides of a generated Spec | a class extending a generated Spec | an annotated class |
| Forgetting to export a member | found at bind or at run time | impossible | impossible | not exported |
| Two platforms agreeing | compared after both compile | by construction | by construction | not checked |
| Generating bindings needs | a Kotlin compile and a Swift scan | reading Rust source | reading TypeScript | the platform compiler |
| Generated code | one Rust file per crate, checked in | Kotlin, Swift and TypeScript in `generated/`; no Rust file | C++, Kotlin and Swift in `nitrogen/generated/` | none checked in |
| Callers | JavaScript, Bun and Node, Rust | the same | JavaScript | JavaScript |
| Module instances | one per process, shared by all callers | the same | created by JavaScript | one per runtime |
| Events | first-class, one listener count | first-class, owned by the Spec | callbacks | first-class |
| Errors in a declaration | each platform's compiler, later | at the Rust line, with a code | at the TypeScript spec | the platform compiler |

## 16. Modules implemented in Rust

The same Rust declarations drive the JavaScript bindings and the native descriptors. Android, Apple and desktop Hermes use the shared JSI bridge. Bun and Node use the same table over Node-API (see "Bun and Node" below).

### Declaration

```rust
pub struct Downloads;

#[rexc::module]                       // also: #[rexc::module(name = "Downloads")]
impl Downloads {
    /// Doc comments become TSDoc.
    pub fn available() -> bool { … }
    pub fn rename(from: &str, options: &RenameOptions) -> Result<Renamed, RenameError> { … }
    fn helper() { … }                // not `pub`: not exported
}
```

- On an `impl` block, Rust implements the module. On a `trait`, Kotlin or Swift does, as in section 5.
- Module functions are public associated functions. Object members take `&self`. Both can be synchronous or asynchronous, keep their normal Rust signatures and have camel case names in JavaScript.
- Generics, `impl Trait`, `unsafe` and conditional compilation on an export are errors at the declaration, each with a code and a fix.
- Parameters: `T`, `&T`, `&str`, `&[u8]`, `&[T]`, `Option<…>`. Results: `T`, `()`, `Result<T, E>` with `E: rexc::ErrorCodes`.

### Types in JavaScript

Section 5.4 applies: `i64` is `number`, `u64` is `bigint`, `Option<T>` is `T | null` (a missing or `undefined` field or trailing argument is accepted as `None`), `Vec<u8>` is `Uint8Array`, `HashMap<String, T>` is a plain object. A number that does not fit its Rust integer type (fraction, range, NaN) throws.

Data enums follow serde's internally tagged form (`#[serde(tag = "type", rename_all = "camelCase")]`), with the following TypeScript shape.

```rust
#[derive(rexc::Union)]
pub enum Status { Idle, Running { done: u32, total: u32 }, Failed { reason: String } }
```
```ts
export type Status =
  | { type: "idle" }
  | { type: "running"; done: number; total: number }
  | { type: "failed"; reason: string };
```

- A case with named fields has them beside `type`. A case with one unnamed value that is a record merges that record's fields (serde's rule for such a case). Any other unnamed value is an error that says to name the field.
- A field whose JavaScript name is the tag is an error; the fix is renaming it or `#[rexc(tag = "kind")]` on the enum.
- An unknown `type` throws an error that lists the known ones. Extra fields are ignored.
- `rexc::Enum` (only unit cases) stays a union of string literals.
- A union that reaches JavaScript both through a Rust-implemented module and through a Kotlin or Swift module is an error for now (the two shapes differ). It names both members.

### Errors

A thrown `Error` with `code` and `message`. `E: rexc::ErrorCodes` gives the declared code and its message. A wrong argument gives the argument's name, the expected type and what arrived (`ERR_REXC_ARGUMENT`). With Rust panic unwinding enabled, a panic gives `ERR_REXC_PANIC` and the process lives. Nothing unwinds through C.

### Runtime

In an autolinked app, the generated link crate enables `rexc`'s `js` feature and calls `rexc::js::register` from
`rexc_autolink::start()` (section 17). Without autolinking, enable the feature yourself; on Android, call
`rexc::js::register` after loading `libexpo-modules-v2.so` and before the first module lookup. On Apple, `RexcCore`
compiles `rexc-jsi` and `RexcExpoJSI` statically into the app and installs the bridge when Expo prepares
`expo.modules`: call `rexc::js::register` from the static Rust entry point before React Native starts without loading
a separate dynamic library, and a Rust module cannot share a name with a Swift module. See the
[RustCounter sample](crates/rexc-counter/src/rust_counter.rs) and the
[Hermes harness](crates/rexc-js-tests/README.md).

- One fixed C++ bridge, the same for every module, no generated C++ and no generated JavaScript that converts values.
- Each module has a static C descriptor: size and version first, module name, fingerprint, and per member its name, arity, getter and async flags and an `extern "C"` function pointer.
- Rust reads arguments and builds results through a versioned C table of functions over opaque value handles that live for the call. The table speaks of values (number, boolean, string, bigint, object, property, list, bytes, throw) and not of JSI, so that the Node-API host (`rexc::js::node`) implements the same table. Property names are interned: one lookup per runtime, then an index.
- The derives write the conversions, recursively, behind a cargo feature of `rexc` (`js`), so a crate that has no JavaScript pays nothing.
- A module is registered by its descriptor: `rexc::js::register(&[&Downloads::REXC_JS, …])`, once per process, before the first lookup. JavaScript finds it where it finds every module, `expo.modules.<Name>`. Two modules with one name are an error at registration.
- Everything that belongs to a JavaScript runtime (function objects, interned names) goes with that runtime. Two runtimes at once work.

### TypeScript

The generator writes `generated/typescript/<Module>.gen.ts` with TSDoc, function signatures, declared error codes
and one exported constant for the module. The constant looks up the module at the first use of one of its functions,
so importing the file costs no native call, and a module nobody uses is never made. From then on it holds the app's
functions themselves. If the installed app has a different fingerprint, a missing function throws `ERR_REXC_DRIFT`
with its name and a request to rebuild the app. Functions the app provides keep working. A use before the app has
installed the module throws the same error, and the next use looks again.

### Objects and subscriptions

```rust
#[rexc::listener]
pub trait Progress: Send + Sync {
    fn changed(&self, bytes: u64);
}

#[rexc::module]
impl Downloads {
    pub fn start(url: &str, listener: Box<dyn Progress>) -> Download { … }
    pub async fn size(url: &str) -> Result<u64, DownloadError> { … }
}

#[rexc::object]
impl Download {
    #[rexc(get)]
    pub fn received(&self) -> u64 { … }
    pub fn cancel(&self) { … }
    pub async fn finished(&self) -> Result<u64, DownloadError> { … }
}
```

An object is `Send + Sync + 'static`. A module returns `Download` or `Arc<Download>` and accepts
`&Download` or `Arc<Download>`. Use the Arc form inside options, lists, records and unions.
JavaScript gets an interface extending `Disposable`, with a readonly property for each getter and
no public constructor. The same live Arc maps to one wrapper per runtime. A different object type
gives `ERR_REXC_ARGUMENT` and the expected name. Object and listener signatures contribute to each
using module's fingerprint. Reading a missing member on an older object gives `ERR_REXC_DRIFT`.

Calling `dispose()`, or `[Symbol.dispose]()` when available, immediately releases the wrapper's Arc.
Repeated disposal is harmless. Subsequent methods, property reads and argument conversions fail
with `ERR_REXC_DISPOSED` and the type name. An in-flight method keeps its own reference. GC also
releases the reference and may run Drop on a finalizer thread. Rexc contains panics in Drop when
unwinding is enabled.

On wasm, `#[derive(rexc::Record)]` (also written `#[rexc::record]`), `rexc::Enum` and `rexc::Union`
generate the JavaScript conversions. Rust exports accept ordinary JS objects, camel-case enum strings
and tagged unions. Their async methods run as local futures and return promises. Platform unions
follow the platform TypeScript declaration. A case with no fields is its camel-case name, one
field is the value itself, and multiple fields form an object.

For a manual wasm codec, implement `rexc::web::JsArg` with
`from_js(value: &JsValue) -> rexc::Result<Self>` and `to_js_value(&self) -> JsValue`.
Use `JsValue` from `rexc::web::js_wire`. Return `ERR_REXC_ARGUMENT` for invalid input.
The default `into_js(self)` delegates to `to_js_value`, so borrowed values and nested fields
can be encoded without cloning. A Rexc derive supplies the implementation for its type.
Remove any manual `JsArg` implementation for that type to avoid conflicting implementations.

On web, a Rust module or object method taking `Arc<dyn Listener>` or `Box<dyn Listener>` gets the listener as one
retained JavaScript function that dispatches `[method, args]` to it (a one-method listener is the function itself).
Rust holds its own reference until it drops the listener, and each call reaches JavaScript after the current task, as
a native host delivers it after the Rust call returns; arguments use the export codec of a Rust module's results. A
listener nested in another type (`Option<Box<dyn Listener>>`, a list) still throws `ERR_REXC_UNSUPPORTED_PLATFORM`.

### Delivery, cancellation and reload

- Plain functions run on the JavaScript thread. A future owns its arguments and lends any borrowed
  parameters when polled. Every poll, including the first, runs on Rexc's worker. To use an app
  executor instead, install `rexc::js::set_executor` before the first lookup and schedule the supplied
  task off the JavaScript thread.
- JavaScript receives a promise and can pass `{ signal }` as the last argument. Aborting drops the
  future and rejects with the signal's reason or an error named `AbortError`. An already aborted
  signal skips the call. Settlement removes the abort handler. Argument errors, declared errors and
  panics in futures reject with the same codes as synchronous calls.
- Accept `Box<dyn Progress>` or `Arc<dyn Progress>`. A one-method listener is a JavaScript function.
  For several methods pass an object implementing them. Methods take `&self` and return nothing.
  Calls enqueue Rust values from any thread, even JavaScript's. Each runtime drains its one queue
  in order across listener calls and promise completions, up to the length at the start of that turn.
  Only the JavaScript thread converts the values, invokes callbacks and releases held functions.
  A thrown listener exception goes to the host's uncaught error reporter and delivery continues.
- On reload Rexc closes the queue, cancels tasks, detaches abort handlers and releases held functions
  and object references before the engine goes. Late posts are discarded. No user code runs under
  the queue lock and no producer waits for JavaScript. Rust statics survive. Return a subscription
  object whose Drop unregisters the listener to end observation with the runtime. See the
  [subscription example](docs/WRITING-A-MODULE.md#16-a-rust-module-called-from-javascript).

### Bun and Node

The `node` feature of `rexc` implements the rexc_js.h table over Node-API in Rust (`rexc::js::node`), so the descriptors,
trampolines and conversions Hermes uses run unchanged in Bun 1.4.5+ and Node 26+. `rexc rust build --platform node` writes
a link crate at `.rexc/node/link` that registers every module crate's Rust modules and exports them from
`napi_register_module_v1`, builds it for the build machine and copies it to `.rexc/node/rexc_node.node`
(`--module <package>` builds one module's crate as `.rexc/test-node/<lib>`). When the enclosing Cargo workspace lists
`.rexc/node/link` as a member, it builds there and shares the workspace's lockfile and target directory; otherwise it
is its own workspace. No Swift or Kotlin is built for it: the link crate enables `rexc`'s `mock` feature, so Rust's calls
into platform modules fail with `ERR_REXC_NOT_MOCKED`.

```ts
import { loadRexcRustLibrary } from "@improvelabs/rexc";

loadRexcRustLibrary(".rexc/node/rexc_node.node"); // installs the modules in globalThis.expo.modules
const { RustCounter } = await import("./generated/typescript/RustCounter.gen.ts");
RustCounter.nextValue(4, 3); // 7
```

- `loadRexcRustLibrary` opens the add-on with `process.dlopen` and installs its modules in `globalThis.expo.modules`,
  where every generated `<Module>.gen.ts` looks at its first use, so call the bindings only after it returns.
  `requireRexcModule` finds them too.
- One scope per Node-API environment (the main thread and each worker), torn down by the environment's cleanup hook:
  it cancels futures, releases objects and drops listeners, as a Hermes reload does.
- Completions and listener calls reach the JavaScript thread through one thread-safe function per environment, which
  drains the queue in batches. Pending calls and held listeners keep the event loop alive; with neither, the process
  can exit.
- A listener's exception goes to the reporter set with `onListenerError`, or is uncaught (`napi_fatal_exception`),
  as an exception from an EventEmitter listener is.
- Objects are tagged with a Rexc type tag before they are unwrapped, so another add-on's object is never read as one.
  Where external array buffers are not allowed, returned bytes are copied.
- `crates/rexc-node-tests` builds the Hermes harness's fixture as an add-on and runs its scripts (`test.js`, `drift.js`,
  `gate.js`, `lifetimes.js`) unchanged under both runtimes, with lifecycle cases for exit, liveness, `AbortSignal`,
  uncaught listener errors and worker teardown: `bun crates/rexc-node-tests/test.ts`.

### A page in a web view

The `values` feature of `rexc` implements the same table over plain values (`rexc::js::values`), so a page in an app's
own web view (a WKWebView) calls the app's Rust modules without WebAssembly and without a JavaScript engine in reach of
Rust. The app gives a `Page` the modules the page may call and carries text between the two:

```rust
let page = Page::new(&[&Settings::REXC_JS], || run_on_the_page_s_thread(deliver))?;
let answer = page.answer(&request); // from the web view's prompt() handler, which returns `answer`
if let Some(events) = page.take() {} // in `deliver`: evaluate `receive(events)` in the page
page.close(); // the web view is gone
```

```ts
import { openRexcModules, RexcPage } from "@improvelabs/rexc/values";

const { page, modules } = openRexcModules((request) => prompt(request)!); // objects as in globalThis.expo.modules
const numbered = new RexcPage((request) => prompt(request)!); // or, for generated web bindings: Rust objects as numbers
```

- The host never waits for the page. A call has its answer when it returns; completions and listener calls wait in a
  queue, whose `wake` asks the page's thread to `take` them, at most 1024 at a time.
- A page may call every module of its `Page`, and only those. Let only pages of the app's own bundle reach `answer`.
- Values travel as JSON; `undefined`, NaN, the infinities, -0, bigints, dates, bytes, functions and Rust objects are
  tagged (`crates/rexc/src/js/values/wire.rs` lists the forms). Bytes are copied.
- A generated web binding passes a listener as a number: answer its `rexcWebRetainClosure` and `rexcWebReleaseClosure` with
  `numbered.retainClosure` and `numbered.releaseClosure`. Rust then calls it with `[member, arguments]`.
- Opening the page again (a reload) or `close` cancels its calls, drops its listeners and releases its objects. Numbers
  of objects are never used twice: a stale one fails with `ERR_REXC_DISPOSED`.
- `crates/rexc-values-tests` runs the Hermes harness's scripts on it under Bun, with cases for unknown names, unusual
  values, numbered objects and listeners, and a page that goes away: `bun crates/rexc-values-tests/test.ts`.

## 17. Services and start hooks

A Rexc module crate sometimes needs something from a crate that depends on it, which Cargo forbids. A **service** is a
Rust trait one crate declares and another implements; the generated link crate (docs/AUTOLINKING.md), which sits
above every module crate, installs the implementation before anything runs. A **start hook** is a Rust function the
link crate calls once at start. Both are Rust to Rust: neither has a JavaScript, Kotlin or Swift surface. SERVICES.md
has the design and the reasons.

### Declaring, providing, using

```rust
// scene: declares the service, and calls it
#[rexc::service]
pub trait Greeting: Send + Sync {
    fn greet(&self, name: &str) -> String;
}

pub fn hello(name: &str) -> String {
    rexc::service::<dyn Greeting>().greet(name) // &'static dyn Greeting
}
```

```rust
// frame: depends on scene, and provides its service
#[derive(Default)]
pub struct FrameGreeting;

#[rexc::provide]
impl scene::Greeting for FrameGreeting {
    fn greet(&self, name: &str) -> String { format!("Hello, {name}") }
}
```

- `#[rexc::service]` goes on a trait anywhere in the crate, which must be reachable as `<crate>::<Trait>`: the link crate
  names it from the crate root, so a trait in a submodule is re-exported there. It is public and not generic, has
  `Send + Sync` among its supertraits and only methods, each taking `&self`, not `async`, and without generics or
  `Self` or `impl Trait` in its signature (`REXC0115`). Any Rust type may cross it: there is no codec or fingerprint.
- `#[rexc::provide]` goes on the impl of a service for a named type that implements `Default` (a compile error at the
  impl otherwise). Rexc constructs it once, before anything else runs, and keeps it for the process; `Default` only
  builds the value, since on Apple it runs before `main`: no module calls, other services or I/O. The impl names the
  trait as the crate imports it, `use scene::Greeting;` then `impl Greeting for …`, or by its path `scene::Greeting`;
  a renamed or glob import is not followed. A crate may provide its own service. A provider must be reachable as
  `<crate>::<Type>` too.
- `rexc::service::<dyn T>()` returns the provider, or panics with `ERR_REXC_NO_SERVICE` naming the trait;
  `rexc::try_service::<dyn T>()` returns a `rexc::Result`. In a checked app the call can only fail before
  `rexc_autolink::start()` or `install_services()`, or in a test that installed no fake. A call is an atomic load and a
  virtual call.
- A `try_service` that fails is also reported, once per service, on stderr or the web's console, because a caller that
  writes `.ok()` hides it: when the service must have a provider, or when the process has installed no service at all.
  Nothing is reported with `rexc`'s `mock` feature. Android discards an app's stderr.
- `#[rexc::service(optional)]` may have no provider; call it with `try_service`.
- `#[rexc::service(android)]`, `#[rexc::provide(apple, web)]` and `#[rexc::start(android)]` limit a declaration to the
  platforms listed (`android`, `apple`, `web`, the backends of section 16), as `#[rexc(android)]` does for a member. Rexc
  writes the `cfg`; a hand-written `cfg` or `cfg_attr` on one is `REXC0105`.

### The checks

The generator lists each crate's services, providers and start hooks in `generated/rexc.json` (section 6.7, as
`services`, `providers` and `starts`). When it writes the link crate, `rexc` reads them for every crate the link crate
reaches: its modules and `link.crates`, and every crate in their dependency closure (normal dependencies, an optional
one only when a default feature enables it). The rule: **each service a linked crate declares has exactly one linked
provider on each platform the service covers.** The app's library is checked for Android and Apple, its wasm library
for the web. A crate reached only through `[target.'cfg(…)'.dependencies]` tables is reached under their cfg, joined
along each path: the link crate depends on it under that cfg, its install and start lines carry it, and it is not
checked on a platform none of whose targets satisfies it (`cfg(target_os = "ios")` rules out Android and the web).

| Code | Problem | Help |
| --- | --- | --- |
| `REXC0504` | a service has no provider on a platform | an unlinked workspace crate that provides it, to add to `link.crates`, or `optional` |
| `REXC0505` | two providers of a service on one platform | both types and their files |
| `REXC0506` | a provider names a service no linked crate declares | the crate it expected |

`rexc generate --all`, `rexc autolinking link`, `rexc rust build` and the Gradle and CocoaPods builds stop on these, and
`rexc autolinking verify` reports them, and a committed link crate that differs from the one Rexc would write. A test
library (`--module`) and the Bun and Node add-on link only part of the app and mock the rest, so there they are
warnings, and the call fails with `ERR_REXC_NO_SERVICE` as a mocked module's does with `ERR_REXC_NOT_MOCKED`. A provider
that does not implement its trait is rustc's error in the provider crate.

The owner crate of `link.owner` cannot declare, provide or start anything: the link crate cannot name the crate that
depends on it (`verify` reports it). Move those into a crate the owner depends on.

### Start hooks

```rust
#[rexc::start]
pub fn start() { subscribe_to_activities(); }

#[rexc::start(host)]
pub fn start_with_host() { install_closures(); }
```

- A start hook is a public function with no parameters and no result, not generic, `async`, `unsafe` or `extern`
  (`REXC0117`), reachable as `<crate>::<function>`. A crate may have several.
- `rexc_autolink::start()` runs once per process: it installs every service, registers the JavaScript modules, then
  runs the hooks, each crate's after those of the crates it depends on, otherwise by crate name, and a crate's in
  declaration order. A hook may call any service.
- `rexc_autolink::install_services()` is the first of those steps alone: it installs every service, once, and registers
  and runs nothing else. It is for a Rust program without JavaScript, or a host test, that wants the services but not
  the hooks. `start()` may follow. An installed provider may still need what its crate's start hook sets up.
- `#[rexc::start(host)]` is skipped where the process has no host for platform modules (`rexc::has_host()`): on
  Android, when no `RexcHost` was started before the library loaded (`RexcLink.start` starts it first); with `rexc`'s
  `mock` feature, in the Bun and Node add-on and in tests. On Apple and the web there is always one.
- Hooks run once per process, and a subscription or closure a hook installs belongs to the host that was current then.
  One host per process is the supported shape; a later host is not started again.
- Calling `rexc_autolink::start()` from the app's own code before Rexc does runs the hooks then; Rexc's later call
  returns the first result (docs/AUTOLINKING.md).

### Tests

The link crate is not in a unit test, so nothing is installed. A test installs a fake, as it mocks a module:

```rust
struct FakeGreeting;
impl Greeting for FakeGreeting {
    fn greet(&self, _: &str) -> String { "hi".into() }
}

let _greeting = rexc::mock::service::<dyn Greeting>(FakeGreeting);
assert_eq!(scene::hello("Rexc"), "hi");
```

The fake is used, before any provider, until the returned `rexc::mock::Mocked` guard drops, which puts back what was
there. Guards share module mocks' process-wide lock, so a test may hold both. Fakes exist with `rexc`'s `mock` feature
and wherever a desktop host runs the test (macOS, Linux, Windows); a device build has none and keeps the plain load.

## Appendix A. The Spec's binding contract

The generator, Android's compiler plugin and the Swift macros are built separately and meet at the text of a Spec.
This appendix fixes that text. A change here changes all three together.

### Kotlin

```kotlin
@RexcSpec(name = "Counter")                                   // rs = true for a Rust-only module
abstract class CounterSpec : Module() {
  @Rexc @RexcPin(fingerprint = "51c3a9e07d2f4b16", shape = "(II)I")
  abstract fun add(a: Int, b: Int): Int

  @Rexc @RS @RexcPin(fingerprint = "…", shape = "(b)V")
  abstract fun apply(change: Change)

  @Rexc @RexcPin(fingerprint = "…", shape = "a(J)b")
  abstract suspend fun settle(delayMs: Long): Long

  @Rexc @get:RexcPin(fingerprint = "…", shape = "()J")           // a settable property is `abstract var`, and adds
  abstract val count: Long                                    // @set:RexcPin(fingerprint = "…", shape = "(J)V")

  @Event @RexcPin(fingerprint = "…")
  val onTicked = event<Tick>()

  @Event @RexcPin(fingerprint = "…")
  val onChanged = event<ClipItem>(onStartObserving = ::onChangedObserved, onStopObserving = ::onChangedUnobserved)
  protected open fun onChangedObserved() {}
  protected open fun onChangedUnobserved() {}
}
```

- `@RexcSpec` marks a generated Spec; its `name` is the module's JavaScript and registry name. The implementing class
  is `@RexcModule class X : XSpec()` and takes its name from the Spec.
- `@RexcPin.fingerprint` is the member's fingerprint (section 10.3): the FNV-1a 64 of its canonical text (`(i32,i32)->i32`;
  for an event its payload's text, or `()`; for a property's getter `()->T` and its setter `(T)->()`), as 16 lowercase hexadecimal digits. No Kotlin name and no shape enters
  it. The plugin stamps it into the member table as given; it computes no fingerprint of its own.
- `@RexcPin.shape` is the member's transport: `(` argument codes `)` result code, with an `a` in front for a suspend
  member. Arguments: `Z` Boolean, `I` Int, `J` Long, `F` Float, `D` Double, `b` the thread's buffer, `B` ByteArray or `ByteArray?`,
  `N` `G` `R` `U` `O` Int-, Long-, Float-, Double- and BooleanArray, `X` RexcBuffer, `P` SharedRef, `f` a closure.
  Results: the scalars, `V` Unit, `S` String, `b`, `B`, `X`, `P`; a suspend member's result is `V` or `b`. The plugin
  derives the shape from the Kotlin types, as it does today, and fails the build when the two differ
  (`REXC_SPEC_TRANSPORT`).
- A property is two bound members, a getter `()T` and a setter `(T)V`, each pinned on its own accessor
  (`@get:RexcPin`, `@set:RexcPin`). An event has a fingerprint and no shape.
- `@Rexc`, `@RS`, `@JS` and `@Event` keep their meaning. `@Rexc` and `@RexcPin` appear only in generated Specs: written
  in any other class they are an error (`REXC_MEMBER_OUTSIDE_SPEC`), and so is an `@Event` declared in a `@RexcModule`
  class. A `@RexcModule` class that extends no `@RexcSpec` is an error too (`REXC_MODULE_WITHOUT_SPEC`). The
  implementing class keeps Expo's own surface: `@JS` members, views and shared classes.
- The plugin resolves each override in the implementing class to the Spec member it implements, and generates the
  trampoline, the member table entry and Expo's JavaScript binding for that member. Events are bound in the Spec.
- An event is written `val onX = event<T>()`, with the type argument on the call: Expo's `Event` annotation and its
  event type share a simple name, so the property's type is not spelled out.
- A `SharedRef` always names a class: the declaration's `kotlin = "…"` class, in a member's parameter and in a
  closure's argument or result alike, or `SharedRef<Any>` where the declaration names none. Never a star projection.
- A closure parameter's type is a generated `fun interface` in `Callbacks.kt`, in the Spec's package. Its one
  method is `operator fun invoke`, `suspend` for an async closure, with at most 8 parameters and no type parameters.

### Swift

```swift
@RexcSpec(
  name: "Counter",
  implementation: Counter.self,
  fingerprints: ["add": "51c3a9e07d2f4b16", "apply": "…", "settle": "…", "count": "…", "ticked": "…", "changed": "…"],
  events: ["ticked", "changed"],
  observed: ["changed"],
  rs: ["apply"]
)
nonisolated public protocol CounterSpec: RexcModuleSpec {
  func add(a: Int32, b: Int32) throws -> Int32
  func apply(change: Change) throws
  func settle(delayMs: Int) async throws -> Int
  var count: Int { get }
  func ticked(_ tick: Tick)
  func changed(_ item: ClipItem)
  func changedObserved()
  func changedUnobserved()
}
```

- `implementation` is the implementing class, the declaration's `swift = "…"`, written `<Class>.self` so that a class
  that does not exist fails to compile at the Spec. The generated thunks call that class directly: a C thunk cannot
  be generic, and a call through the protocol's existential costs about ten times a direct one (9.4 ns against
  0.9 ns measured), so the macro has to be told the class.
- One attribute carries every binding detail, as arguments keyed by requirement name. A settable property pins its
  getter under its name and its setter under `set:<name>`. Requirements carry no
  attribute of Rexc's, only `@MainActor` on an isolated member. `rsModule: true` marks a Rust-only module.
- The protocol is `nonisolated`: in a target built with `-default-isolation MainActor` it would otherwise be
  main-actor-isolated, and so would every implementing class and its conformances.
- A member's parameters are labeled with their names; an event takes its payload unlabeled.
- A property is `{ get }` or `{ get set }` and cannot throw: a failing getter is not expressible in Swift, so a
  member that can fail is a function.
- The macro implements every requirement named in `events` (the emit function) and gives the `…Observed` and
  `…Unobserved` requirements of an `observed` event empty default implementations.
- From the requirements the macro generates the Rust half, the Node half under `REXC_NODE`, and Expo's JavaScript
  half without the `rs` members, each member carrying the fingerprint given.
- The implementing class is `@RexcModule public final class X: XSpec`. Closure parameters are Swift closure types.

## Appendix B. Apple's vtable (ABI version 4)

The Swift macros and Rust's Apple backend are built separately and meet at the vtable each implementing class
exports (`rexc_apple_<Class>_vtable`). `RexcCoreC`'s header is authoritative; this is its shape.

```c
typedef struct rexc_member {
  const char *name;         // the requirement's name; "set:<name>" for a setter
  uint64_t fingerprint;     // section 10.3
  const void *entry;        // the thunk; NULL for an event
  uint32_t kind;            // function, getter, setter or event
  uint32_t abi;             // direct, buffer or async, with a flag for a main-actor member
} rexc_member;

typedef struct rexc_vtable {
  uint32_t abi_version;     // 4
  uint32_t count;
  const void *(*instance)(void); // the module's one instance, created on first call
  const rexc_member *members; // in the Spec's requirement order, Rust-only members included, events last
} rexc_vtable;
```

- Rust binds each member by name and compares its fingerprint once, when the module binds. A member that is missing
  or differs fails there (`ERR_REXC_NO_MEMBER`, `ERR_REXC_DRIFT`), naming it.
- Every requirement of a Spec may throw, so the `direct` convention takes a last parameter for the error:
  `R f(const void *instance, A..., rexc_buf *error)`. On failure the thunk writes the error into `*error`, encoded as
  the `buffer` convention encodes one, and returns zero; Rust checks `error.ptr`. Measured, a direct call through a
  Spec costs 1.2 ns against 0.9 ns for a class-first member that could not throw.
- `abi` is `REXC_ABI_DIRECT` (0), `REXC_ABI_BUFFER` (1) or `REXC_ABI_ASYNC` (2), or-ed with `REXC_ABI_MAIN_ACTOR`
  (0x100) for a `@MainActor` member; `kind` is `REXC_MEMBER_FUNCTION` (0), `GETTER` (1), `SETTER` (2) or `EVENT` (3).
- A setter takes the new value as its one argument, in the convention the value's type calls for, as a function would.
- The `buffer` and `async` conventions are DESIGN.md's.
