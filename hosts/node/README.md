# @improvelabs/rexc

Declare modules in Rust and implement the generated Specs in Kotlin and Swift. The package includes
the `rexc` CLI, Rust crates, Android Gradle plugins and runtime, Apple pods, and the Bun and Node host.
See [Autolinking](https://github.com/ImproveLabs/Rexc/blob/trunk/docs/AUTOLINKING.md) for app setup.

```sh
rexc new my-module
cd my-module
bun install
rexc generate
rexc check
```

## Bun and Node host

Rexc for Bun and Node: loads a Swift `@RexcModule` library through the Node-API half that `@RexcSpec` generates, and
calls its declared members from JavaScript. macOS only. Requires Bun 1.4.5 or later, or Node 26 or later.

```ts
import { loadRexcLibrary } from "@improvelabs/rexc";

const library = loadRexcLibrary("./libClipboardModules.dylib"); // reads rexc.json beside it
const clipboard = library.module<ClipboardModule>("Clipboard");
clipboard.addListener("changed", (change) => console.log(change.text));
await clipboard.pick(100, { signal: AbortSignal.timeout(50) });
```

## Rust modules on Bun and Node

Modules implemented in Rust (`#[rexc::module]` on an `impl`) run in Bun and Node through the same descriptors Hermes uses:
`rexc rust build --platform node` links every module crate into a Node add-on (`.rexc/node/rexc_node.node`), and
`loadRexcRustLibrary` installs its modules in `globalThis.expo.modules`, where the generated `<Module>.gen.ts` finds them.
Swift and Kotlin modules that Rust calls are mocks there (`ERR_REXC_NOT_MOCKED`). Tested on macOS with Bun 1.4.5 and Node 26.

```ts
import { loadRexcRustLibrary } from "@improvelabs/rexc";

const library = loadRexcRustLibrary(".rexc/node/rexc_node.node");
const { RustCounter } = await import("./generated/typescript/RustCounter.gen.ts");
RustCounter.nextValue(4, 3); // 7
library.onListenerError((error) => console.error(error)); // otherwise a listener's exception is uncaught
```

See REXC.md, section 16, "Bun and Node".

## How it works

A Swift target that defines the `REXC_NODE` compilation condition, depends on `RexcNodeAPI` and imports it in its
module files gets a Node half from `@RexcSpec` (see [docs/WRITING-A-MODULE.md](../../docs/WRITING-A-MODULE.md),
section 14):

- one Node-API function per `@Rexc` member, converting each argument by the parameter's static Swift type, as Expo's
  `_decorateModule` does over JSI;
- for each `@RexcRecord`, conversions to and from a plain object;
- `napi_register_module_v1` (from `RexcNodeAPI`), which makes the library its own add-on.

This package opens the library with `process.dlopen`, checks each module’s vtable fingerprints against the manifest (the drift
check names the member that changed), and gives each module object Expo's listener surface: `addListener` (returning
a subscription with `remove()`), `removeListener`, `removeAllListeners`, `listenerCount` and `emit`. A `@Rexc` member
with one of those names fails the load with `ERR_REXC_RESERVED_NAME`.

The Node-API headers are vendored from Node 26.15.0 as the `RexcCNodeAPI` target, so a package graph that also
contains node-swift's `CNodeAPI` resolves.

### From npm with Swift Package Manager

The package's `apple/` directory is a Swift package with the `RexcCore` and `RexcNodeAPI` products. It has no macro
sources: the macros are the prebuilt plugin `apple/bin/RexcMacros`, which the build loads.

```swift
// Package.swift
dependencies: [.package(path: "node_modules/@improvelabs/rexc/apple")],
targets: [
  .target(
    name: "ClipboardModules",
    dependencies: [
      .product(name: "RexcCore", package: "apple"),
      .product(name: "RexcNodeAPI", package: "apple"),
    ],
    swiftSettings: [.define("REXC_NODE")]
  ),
],
```

```sh
swift build -Xswiftc -load-plugin-executable -Xswiftc node_modules/@improvelabs/rexc/apple/bin/RexcMacros#RexcMacros
```

## API

| | |
| --- | --- |
| `loadRexcLibrary(path, { manifest?, classes? })` | Opens a library and returns `{ path, modules, module<T>(name) }`. `manifest` is a path, a file URL or the parsed object; the default is `rexc.json` beside the library, copied from the Rust crate’s `generated/rexc.json`. Generated loaders pass the checked module contracts through `classes`. Loading the same file again returns the same object; libraries are never unloaded. |
| `requireRexcModule<T>(name)` | A module of any library loaded so far, as Expo's `requireNativeModule`. |
| `hostStats()` | Pending calls, live subscriptions and event-loop references, summed over all loaded libraries. |
| `packageRoot(import.meta.url)` | The nearest directory with a `package.json`, for generated loaders. |

Load errors carry a `code`: `ERR_REXC_LIBRARY_NOT_FOUND`, `ERR_REXC_NO_NODE_HALF` (the library was not built with
`RexcNodeAPI`), `ERR_REXC_NO_MANIFEST`, `ERR_REXC_NO_MODULE`, `ERR_REXC_DRIFT`, `ERR_REXC_RESERVED_NAME`.

## How values cross

As in Expo Modules 2.0:

| Swift | JavaScript gets | JavaScript may pass |
|---|---|---|
| `Bool` | boolean | boolean |
| `Int8`…`Int32`, `UInt8`…`UInt32` | number | an integer number in range (`ERR_INTEGER_OUT_OF_RANGE`) |
| `Int`, `UInt` | number; throws beyond 2^53, as Expo does | an integer number or a bigint |
| `Int64`, `UInt64` | bigint | an integer number or a bigint |
| `Float`, `Double` | number | number |
| `String` | string | string |
| `Data` | `Uint8Array` (a copy) | `Uint8Array` |
| `URL` | string (absolute) | string |
| `Date` | `Date` (milliseconds, rounded) | a `Date`, a number of milliseconds, or a string `Date.parse` reads |
| `T?` | `null` for nil | `null` or `undefined`; trailing optional arguments may be left out |
| `[T]` | Array | an Array, or one value (Expo's "arrayized" value) |
| `Set<T>` | `Set` | a `Set`, an Array or one value |
| `[String: V]` | plain object | object (own enumerable string keys) |
| `@RexcRecord` | plain object, every field | object; a missing optional field is nil, a missing required one is `ERR_MISSING_FIELD` |
| `RexcEnum` | its raw value | its raw value, checked against the cases |

Members that take or return closures, `RexcBuffer`s, `SharedRef`s or `@RexcUnion`s are not supported on this path
yet; calling one throws `ERR_REXC_NOT_ON_NODE`.

### Errors

- **Sync members.** A throw becomes `Calling the 'f' function has failed\n→ Caused by: <message>`, with Expo's `code`
  (an `Exception`'s or a `CodedError`'s, otherwise `ERR_UNKNOWN`).
- **Getters.** The message starts `Getting the 'p' property has failed` instead.
- **Async members.** The promise rejects with the plain message and the code.
- **Argument errors.** TypeErrors or RangeErrors that name the place, for example
  `rexc-node: argument 'value' of nested key 'k' element 0 must be one of […]`. An async member rejects with them; it
  never throws synchronously.

### Cancellation

An async member takes an optional trailing `{ signal }` after its declared parameters. Aborting rejects the promise at
once with `signal.reason`, cancels the Swift task and releases the call. If the signal is already aborted, the call
never starts.

### Threads and the event loop

- Completions and events arrive on any Swift thread. They reach the JavaScript thread through one thread-safe
  function per environment, which drains a mailbox in batches.
- Only pending calls and live subscriptions keep the event loop alive; with neither, the process can exit.
- At exit, the environment's cleanup hook closes the mailbox, unsubscribes and cancels tasks.
- An event subscription's Swift context is a numeric id, never a pointer, so a delivery that races an unsubscription
  does nothing.

### `@MainActor` members

JavaScript calls from the main thread. A sync `@MainActor @Rexc` member runs in place. An async one starts on the main
actor at once (`Task.immediate` on macOS 26 and later), so a body that does not suspend completes without a hop. A
body that suspends resumes through the main queue, which plain `bun` and `node` do not drain: the host must run the
main run loop or pump the main queue (`bench/pump.ts` does it through `bun:ffi`).

## Typed loaders

`rexc-node-types generated/rexc.json --out <file.ts> --library <path> [--relative package|module|import] [--runtime <specifier>]`
writes:

- the record interfaces (as returned, and `…Input` as passed);
- the enum unions;
- an events map;
- one `XModule extends RexcModule<Events>` interface per module;
- a module accessor (`loadX()`) with the class and vtable fingerprints embedded;
- direct named exports of the module's functions, initialized when the generated file evaluates.

Use `import defer * as clipboard from "./clipboard.gen.ts"` to defer initialization until a call
such as `clipboard.pick(100)` in a runtime or bundler that supports deferred imports. Where deferred imports aren't
available, `--no-named-exports` (`namedExports: false` from `@improvelabs/rexc/typegen`) leaves the named exports out,
so importing the file opens nothing and the library opens on the first `loadX()` call. Use `loadX()`
for properties, listeners, methods shared by multiple modules, and names reserved by the loader or
JavaScript (including `then`).

`--relative package` (the default) resolves the library path from the package root, `--relative module` from the
generated file. With `--relative import`, `--library` is a module specifier: the loader imports its default export (a
path or a file URL) and opens that, so a bundler that emits the library as an asset and resolves the import to the
asset's location decides where the file goes. Declare the specifier's type for TypeScript (for example
`declare module "*.node" { const file: string; export default file; }`).

## Building and testing

```sh
bun install
bun scripts/fixtures.ts                 # builds the test libraries and copies their manifests into __tests__/fixtures/
(cd __tests__/web-fixture && bun install && bun ../../bin/rexc.ts rust build --platform web)
bun test                                # Bun host cases, web typechecks, wasm round-trips and headless Camoufox
bun run test                            # narrower subset plus Node's test runner
bun bench/_rexc-bench.ts --build --runs 3 # the Node half against a NodeSwift add-on with the same Swift bodies
```

After regenerating `crates/rexc-web-fixture`, run `bun scripts/web-stubs.ts` to refresh its NodeNext copies.

The test cases (`__tests__/cases.ts`) cover every scalar width and buffer type, an error from each kind of member,
100k mixed calls with no RSS growth, concurrent async calls, cancellation before, during and after completion, events
from another thread, a listener removed during delivery, hooks that follow the listener count, two libraries in one
process, a stale manifest, main-actor members, and event-loop liveness and a clean exit in subprocesses.

Benchmark results are in `bench/results/`; [docs/STATUS.md](../../docs/STATUS.md) summarizes them. Run 1 also
measured two rejected designs (a generic host over Rexc's C table, in Swift and in Rust); they are kept only as
evidence.

## Publishing

Run `bun run build` in `hosts/node`, then `npm pack ./dist` to inspect a local build. Local builds include
only the native artifacts present in the checkout.

Releases to npm are automated from the `production` branch; see [Releasing](../../docs/RELEASING.md).

## License

MIT. See [LICENSE](LICENSE).
