# Rexc

Rexc is a module system for Expo apps, built on a fork of Expo Modules 2.0. A native module is declared once, in Rust,
as a `#[rexc::module]` trait, and Kotlin and Swift implement it. From the declaration:

- the macro expands Rust's typed caller API and its mock in place;
- `rexc-codegen` writes, into the crate's committed `generated/` folder, a Kotlin and a Swift **Spec** (an Expo module
  with the bodies left out), the types, the TypeScript types, and the list of modules to register;
- the Kotlin and Swift classes implement their Spec, and each compiler holds them to it: a missing member, or one of
  the wrong type, does not compile.

The one instance of each module is called from TypeScript on Hermes, through Expo, exactly as an Expo module; from
TypeScript on Bun or Node, through a generated Node-API half (Apple only); from TypeScript on web, through generated
`<Module>.gen.web.ts` and a linked wasm module (`rexc rust build --platform web`, then `rexcWebReady` once at startup);
and from Rust, with no JavaScript engine in the process. [REXC.md](REXC.md) is the specification: the declaration language, what is generated, the generator, its
diagnostics and the runtime contract.

The first consumer is VRCode, a spatial terminal app.

## Example

A crate's Rexc modules are `src/rexc.rs`. Declare and re-export the module in `src/lib.rs`.

```rust
// src/lib.rs
mod rexc;
pub use rexc::*;
```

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

`rexc-codegen generate` writes `CounterSpec.kt`, `CounterSpec.swift` and `Tick` for each platform. The implementations
are plain overrides and conformances:

```kotlin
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

```swift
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

One Rust call site compiles for both platforms, with nothing generated for Rust:

```rust
fn run() -> rexc::Result<()> {
    let counter = Counter::try_get()?;          // rexc::Bound<Counter>
    let sum = counter.add(1, 2)?;               // rexc::Result<i32>
    let _subscription = counter.on_ticked(|tick: rexc::Result<Tick>| {
        if let Ok(tick) = tick {
            println!("{} {}", tick.count, tick.label);
        }
    })?;
    counter.increment(sum as i64)?;
    let call: rexc::AsyncCall<i64> = counter.settle(10); // already started; dropping it cancels
    let settled = rexc::block_on(call)?;
    assert_eq!(settled, 3);
    Ok(())
}
```

From TypeScript the module is an ordinary Expo module object, typed by the generated `Counter.ts`:

```ts
// Hermes, through Expo
import { requireNativeModule } from "expo";
import { Counter, type CounterModule } from "./generated/typescript/Counter.gen";
const counter = requireNativeModule<CounterModule>(Counter.name);

counter.addListener("ticked", (tick) => console.log(tick.count));
await counter.settle(10);
```

`crates/rexc-counter` is the smallest real instance: `Adder::try_get()?.add(1, 2)`, against a Swift `Adder` and a Kotlin
`AdderModule` that implement the Spec generated from one declaration.

## Layout

| Path | What |
| --- | --- |
| `repos/` | Expo's upstream repositories as Git submodules, unedited: [expo-modules-macros](https://github.com/expo/expo-modules-macros) (macros and the `scan-exports` scanner) and [expo-modules-v2-android](https://github.com/expo/expo-modules-v2-android). |
| `repos.gen/` | Not committed: each of `repos/` with Rexc's codemods applied, which the builds use. `vp install` writes it ([UPSTREAM.md](UPSTREAM.md)). |
| `packages/` | The Flatcap workspace (Bun, Vite+): `dev/improve/rexc/configs/patching` holds the codemods and `vpx _patch-repos`. |
| `packages/dev/improve/rexc/android/` | Rexc on Android, built with Expo's [expo-modules-v2-android](https://github.com/expo/expo-modules-v2-android) (K2 compiler plugin, runtime, Gradle plugin) from `repos.gen/`: Rexc's Kotlin (`dev.improve.rexc`), `api/cpp/rexc/` (`librexc-core`, the C ABI Rust calls), and the test projects. |
| `settings.gradle.kts` | Rexc's Gradle build: `repos.gen/expo-modules-v2-android` as the root project, and Rexc's projects. Run `./gradlew` here. |
| `rexc-apple/` | Rexc for Swift: the `@RexcSpec`, `@RexcModule`, `@RexcRecord` and `@RexcUnion` macros (the generated Swift uses them), the `RexcCore` runtime, the `RexcNodeAPI` Node half, examples and check scripts. The Bun and Node host uses the Rust crate’s `generated/rexc.json`. |
| `crates/rexc` | The Rust runtime: one crate, an Apple backend and an Android (JNI) backend chosen by the target. |
| `crates/rexc-decl`, `crates/rexc-macros` | The declaration reader (parser, model, checks, canonical text) and the macros built on it: `#[rexc::module]` and the type derives. |
| `crates/rexc-android-mocks`, `crates/rexc-apple-mocks`, `crates/rexc-shared-types` | Sample declarations with their committed `generated/` folders; Rexc's own Kotlin and Swift test modules implement them. |
| `crates/rexc-codegen` | The generator: reads a crate's declarations and writes or checks its `generated/` folder (`generate`, `check`, `explain`). Library and CLI. |
| `crates/rexc-buffer` | Zero-copy shared buffers: layouts declared in Rust, generated Kotlin and Swift views. |
| `crates/rexc-counter` | One declaration, one call site, both platforms. |
| `crates/rexc-apple-fixture`, `crates/rexc-android-testkit` | The Rust end-to-end tests for each platform. |
| `hosts/node/` | `@improvelabs/rexc` contains the CLI, native autolinking, type generators and the Bun and Node host. |

## Development

```sh
git clone --recurse-submodules https://github.com/ImproveLabs/Rex.git && cd Rex
vp install     # the workspace, then `vpx _patch-repos`, which writes repos.gen/
vp check
./gradlew :rexc-test:test :compiler-plugin:test :api:test :test-app:test -PskipHermesEnvBuild   # Android, desktop JVM
(cd rexc-apple && swift build && swift test)
```

## Requirements

| | |
| --- | --- |
| Apple | iOS 18, macOS 15. Swift 6.4, swift-syntax 604. Rexc builds in Swift 6 language mode; a module target may use Swift 5 or 6 mode. |
| Android | minSdk 24 (the `expo-modules-v2-react` AAR). Kotlin 2.3.21, NDK 28.2.13676358 in an Expo 59 app, JDK 17, AGP 9.2.1. |
| Expo | Expo SDK 59: expo-modules-core 59.0.3, expo-modules-macros 0.49.0, expo-modules-v2-android v0.3.2 (Kolibri 0.3.2), React Native 0.89.0. |
| Rust | Stable. Tested targets: `aarch64-apple-darwin`, `aarch64-apple-ios-sim`, `aarch64-linux-android`. |
| Bun / Node | Bun 1.4.5 or later, Node 26 or later (macOS only). |

Rexc's Android fork is published on Maven Central under the group `dev.improve.rexc` with Expo's artifact ids and the
version `0.3.2-rexc.3` (see [UPSTREAM.md](UPSTREAM.md)).

## Documentation

- [REXC.md](REXC.md): the specification. The other documents point at it rather than repeat it.
- [docs/WRITING-A-MODULE.md](docs/WRITING-A-MODULE.md): a tutorial, from a declaration to calls from Rust and Bun.
- [Releasing](docs/RELEASING.md): publish `@improvelabs/rexc` to npm from the `production` branch.
- [Autolinking and the Rexc CLI](docs/AUTOLINKING.md) covers npm integration and module creation.
- [Manual integration](docs/INTEGRATING.md) covers building Rexc from a checkout.
- [DESIGN.md](DESIGN.md): the runtime, and every place Rexc departs from Expo and why.
- [UPSTREAM.md](UPSTREAM.md): the pinned Expo versions, Rexc's changes inside Expo's trees, and how to merge upstream.
- [docs/STATUS.md](docs/STATUS.md): what is verified, and how.
- [PLAN.md](PLAN.md): future work.
- [hosts/node/README.md](hosts/node/README.md): the Bun and Node host.

## License

MIT, Copyright (c) 2026 Improve Labs. Expo's code in `repos/` (and so `repos.gen/`) is MIT-licensed by Expo
and keeps its LICENSE files; see [NOTICE](NOTICE).
