# Rexc leak audit

Written on 2026-12-22. Base: `aa8edaf7` (Rexc 0.20.1); the fixes are in Rexc 0.21.0. Line numbers are of `8dba2e40`, the
audit's last commit.

**How to read "test".** *Before* is a run of the new test on the old code (`wt0`), or, where the old code lacks the hook
the test needs, a run on the new code with only that fix undone (marked *undone*). *After* is a run on the fix.

Shortened paths: `cpp` = `packages/dev/improve/rexc/android/api/cpp/rexc`, `kt` =
`packages/dev/improve/rexc/android/api/kotlin/dev/improve/rexc`, `swift` = `rexc-apple/Sources/RexcCore`, `jsi` =
`rexc-apple/Sources/rexc-jsi`, `rs` = `crates/rexc/src`, `web` = `hosts/node/src/web`.

## 0. For landing

**Does `e33f52ac` hold?** Yes, for every closure call that is made. It left one error path, row 1.

**What changed that must be released together**
- Android: Kotlin, C++ and the codemods changed, and `rexc_api` has a new last entry, `result_release`. The library and
  the crates must be released together.
- Apple: the vtable ABI is 3 instead of 2, so `rexc-apple` and the crates must be released together too.
- npm package: `hosts/node/src/web` and the generated web code changed. Web code has to be generated again.

**For the release notes:** On web, JavaScript can no longer call an `AsyncClosure` that Rust has dropped (a call already
running still settles its promise), unless Rust called `detach()`, as on Android and Apple. The web sync `Closure`
already did this, with two differences that are fixed too: a detached one is freed when JavaScript releases its id, and
an error it returns is now thrown. `install_<name>` isn't available on web, so `detach()` itself is what is tested.

**Suites run on the Mac mini, on a clean clone of these commits:** Android (rexc-test 61, compiler-plugin 86, api 213,
test-app 364), all six Rust workspace runs, `rexc --features js --lib`, the Hermes bridge harness, the Node and Bun
harness, web round trip and codec, `hosts/node` for Bun (76) and Node (32), `swift test` (18 + 14) and every test of
`rexc-apple-fixture`. All pass. After them came only an edit to `LeakTest.kt`,
with which the Android suites were run again, and `docs/STATUS.md`. The Android codemod test
passes in a real clone with the submodules' history, and `expected.patch` came out unchanged.
Run just before the rebase, on the same code apart from formatting: `check-expo` (passes), `web-build`, `web-codegen`,
`web-static` and `web-browser` (headless Camoufox, on this Mac): all pass.

**Not run, or not passing**
- Android emulator, Quest and iOS simulator, as agreed. So nothing here was seen on ART or in a real Expo app.
- `check-mac-app`, the last step of `check-swift5`, and `check-rust-modules` fail, on the old code as well (section 6).
- Rows 11 and 19 have no test, row 23 was not run on the old code, and row 15's Node half has no test of its own.

## 1. Leaks found and fixed, by how much VRCode would lose

| # | Site | What it owned | What was wrong | Fix and its one release point | Commit | Test: before → after |
|---|---|---|---|---|---|---|
| 0 | `kt/RustFunction.kt` closure calls | the global references of the buffers and platform objects a closure call lends | never deleted: every call kept them (16.9 MB a frame) | the coordinator's `e33f52ac`, released in 0.20.1. **Holds** for every call that is made; row 1 is the error path it left | `e33f52ac` | its own `BufferTest`; `LeakTest` "closures": 0 left |
| 1 | `kt/RustFunction.kt:73` `failBuffered`, called by code the compiler plugin generates | the same handles, when a later argument can't be written | a `fun interface` closure whose argument failed to encode kept what the ones before it lent | every buffered call ends in one of `invokeBuffered`, `invokeBufferedLarge`, `failBuffered` | `834645cc` | `LeakTest` "refused arguments": 50 references after 50 calls → 0 |
| 2 | `rs/android/buffer.rs:145` `Encode for RexcBuffer` | a new global reference per buffer inside a list, a record or a closure's result | Kotlin never adopts one there, so each call kept the buffer | the handle is lent. A buffer a closure returns fails with `ERR_REXC_BUFFER_POSITION`, naming the member | `834645cc` | `LeakTest` "buffer list argument": 100 references after 50 calls → 0; "buffer from a closure": unclear error → named error, 0 left |
| 3 | `cpp/RexcCore.cpp:767` `ResultMemory` | per thread: the global reference of a result over 256 KiB, the bytes of a long `String` or `ByteArray` | kept until the thread's next large result; for good if there is none | `Outcome`'s drop (`rs/android/call.rs:276`) calls `rexc_api.result_release`; at most 64 KiB stays per thread | `18599864` | `LeakTest` "a result over 256 KiB…": value still held → freed |
| 4 | Expo's `Trampoline.overflowResult` (codemod `api-edits.ts`) | per thread: the Kotlin value of the last large result | kept until the next one | reading it clears it; the paths that don't hand it to Rust clear it too | `18599864` | same test |
| 5 | `cpp/RexcCore.cpp:804` `Scratch`, `:1520` `nativeEmit` | the payload being delivered | not a leak but found with one: an emit inside a subscriber resized the memory the outer payload was read from (use after free), and the largest payload stayed per thread | the scratch is taken out while in use, and put back only up to 64 KiB | `18599864` | `LeakTest` "an emit inside a subscriber…": the second subscriber read `0:0` → the right payload |
| 6 | `rs/android/closure.rs:398` `pending()`, `kt/RustFunction.kt:535` `RexcClosureCalls` | an async closure's call: Rust future, Kotlin coroutine and both table entries | a cancel before Rust registered the call was lost | Kotlin cancels again once Rust has the call; `pending()` decides who settles, and every settle reaches Kotlin | `9f0bbb89` | `LeakTest` "cancelled while it starts": 100 futures and 100 entries after 100 calls → 0 |
| 7 | `cpp/RexcCore.cpp:1332` `settleClosureCall` | the same | a result that couldn't be handed over (no direct memory, no local frame) left the caller waiting for good | every failure settles the call with an error | `9f0bbb89` | `LeakTest` "can't be handed over": waited 30 s, nothing → fails with an error |
| 8 | `kt/RexcEvents.kt:34`, `:107` | an event's subscription; the host's observers | a start hook that threw kept the failed subscription; a stop hook that threw kept every event after it | rollback in `subscribe`; `close` detaches all, then rethrows | `9d58011f` | `LeakTest` "start hook throws": still observed → not |
| 9 | `kt/RexcHost.kt:66`, `:93` | the native host's global reference, which roots all modules | a module that threw in its constructor, or a hook that threw in `close`, kept it | `try`/`finally` around both | `9d58011f` | `LeakTest` "a host that fails to start…": 50 references after 50 hosts → 0 |
| 10 | `cpp/RexcCore.cpp:1242` `unsubscribe` | a subscription outliving its host | called Kotlin through a null reference, and its entry stayed | skips Kotlin once the host is closed, always removes the entry | `9d58011f` | same test (it unsubscribes after `close`) |
| 11 | `rs/android/buffer.rs:114` `from_result` | the result's global reference | kept when the buffer API failed to load | deleted on that path | `834645cc` | none: that failure can't be produced in a test |
| 12 | `swift/RexcBuffer.swift`, `RexcClosures.swift:13`, `rs/apple/buffer.rs:126`, `rs/apple/closures.rs` | one reference per buffer or closure in arguments and event payloads | a refused or partly read call kept it; an event with several Rust listeners released it once per listener (use after free) | lent in arguments and payloads, given in results, as `SharedRef` was. `rs/codec.rs:25` `Handles` | `ae9bfd54` | `tests/leaks.rs`: 200 buffers and 200 closures after 200 refused calls, then a crash in the event check → 0 |
| 13 | `swift/RexcRuntime.swift:846` `publishSnapshot` | the listener lists each subscribe replaces | all kept for the life of the process | freed once no emit is copying them (`targets`, `:926`) | `cff85eba` | `EventDispatcherTests` "changing the listeners…": fails *undone* → passes |
| 14 | `rs/apple/closures.rs:519` `Completion` | Swift's side of an async closure call | a future dropped unfinished never answered Swift | dropping it answers `ERR_REXC_CANCELLED` | `c8838ac6` | unit test: 0 answers *undone* → 1 |
| 15 | `jsi/Objects.cpp:40`, `rs/js/node/objects.rs:258` `expect` | the members a generated file names | added again at every evaluation (reload) | each name once | `b6bd0b60`, `16f5d6bf` | `leaks.js`: 200 entries after 100 evaluations → 2. The Node twin has no test of its own |
| 16 | `jsi/Strings.cpp:27` `recycle` | the scratch for string conversion | the largest string ever read stayed (2 MB in the test) | let go above 64 KiB | `b6bd0b60` | `leaks.js`: 2,000,015 bytes → at most 65,536 |
| 17 | `jsi/Queue.cpp:6` `Drain`, `:24` `close` | calls queued for JavaScript, and the host's callback | nothing drained the queue once the host dropped its tasks, so every event stayed; a ticket Rust held kept the host | a dropped drain closes the queue; `close` lets go of the host | `b6bd0b60` | `leaks.js`: 2,000 queued → 0 |
| 18 | `rs/js/task.rs:35` `Reply` | a promise and its call's memory | a task the executor dropped never answered | dropping it rejects the promise | `16f5d6bf` | unit test: 0 answers *undone* → 1 |
| 19 | `rs/js/node/queue.rs:97` | events for a Node environment that is closing | queued with nothing left to drain them | the status `napi_closing` ends the queue | `16f5d6bf` | none: found by reading, no way found to produce the status on demand |
| 20 | `rs/web/call.rs:290` `Registration` | a web closure's entry in JavaScript's table and its Rust function in wasm's | an `AsyncClosure` stayed for the life of the page, and so did the Rust half of a detached closure that JavaScript released | dropping the closure releases both; after `detach()`, releasing the id in JavaScript does | `5fff3281` | `web-roundtrip` "dropping a Rust closure…": 100 entries after 100 closures *undone* → 0 |
| 21 | `web/objects.ts:8`, `rs/web/objects.rs:68` | the Rust object behind a web wrapper | never freed without `dispose()`; a second `dispose()` could free another object | a `FinalizationRegistry` on the handle; a disposed handle is 0 | `69971c2d` | `web-roundtrip` "Rust objects nobody disposes…": 2,001 of 2,000 + 1 alive *undone* → at most 10 |
| 22 | `rs/web/js_wire.rs:240` `FIELD_NAMES` | JavaScript strings for field names | also kept every map and JSON key, without bound | keys are read directly (`item_get`, `:268`) | `bfaf1314` | `web-roundtrip` "keys of dictionaries…": 1,000 more after 1,000 keys *undone* → 0 |
| 23 | `swift/RexcExpo.swift:140` `RexcGivenBuffers` | which ArrayBuffer is which `RexcBuffer` | not a leak: the reverse. A buffer that crossed twice was forgotten when the first ArrayBuffer was collected | counts the ArrayBuffers | `c3c8e822` | `check-expo`, `expo_host.rs`: passes after; not run before |

## 2. Open

| Site | What stays | Why it is open |
|---|---|---|
| Swift task that awaits a Rust future (`rs/apple/async_call.rs`, `swift/RexcRuntime.swift:378`) | cancelling the Swift task doesn't cancel the Rust future, so the call and what it holds stay until that future ends | documented behaviour (DESIGN.md, "Known issues"). Android cancels. Changing it is visible to apps: a decision for the user |
| Same race on both platforms: a wake or cancel while another thread polls (`rs/android/closure.rs:440`, `rs/apple/closures.rs`) | the future and its call | **suspected, fixed anyway** with fences. 1.2 million rounds on the old Android code did not reproduce it |
| An async closure's future that holds its own waker and that nothing wakes | the future | a cycle in the app's own code; Rexc can't see it |
| Closing an Android host with async closure calls pending | the calls, until their futures end | they end by themselves or by a Kotlin cancel; closing doesn't cancel them |
| `swift/RexcExpo.swift:192` `ArrayBuffer.wrap` | one buffer, if `wrap` throws without calling its cleanup | **suspected, not reproduced**: depends on Expo's own source, which was not available (`check-expo` uses a stand-in). Only when the engine refuses to make an ArrayBuffer |
| `io.github.expo…addListener` (upstream Expo code) whose start hook throws | the listener that was added | upstream code, error path only. Nothing sent upstream |

## 3. Bounded on purpose

| Site | What stays | Why it is bounded |
|---|---|---|
| `cpp/RexcCore.cpp` `gClasses` (`:83`), interned method ids | classes the core looks up | once per process |
| `cpp/RexcCore.cpp:1484` `Host` | 8 bytes per closed host | so a late unsubscribe finds a closed host and not freed memory; one per host |
| `rs/android/host.rs:195` `HostCache` | one binding per module and host (`Box::leak`), with its three global references, so also a closed host's Kotlin module objects | per host, not per call; an app makes one host per process, or per reload in development. The generated `get()` returns `&'static`, so freeing it would change public API |
| `cpp/RexcCore.cpp:767` `ResultMemory`, `:804` `Scratch`; `rs/codec.rs:64` | up to 64 KiB of each kind per thread | the cap; freed with the thread |
| `kt/RustFunction.kt:509` `views`, `kt/RexcAsync.kt:44` `contexts`, Expo's `Trampoline` slots (8) | one of each per thread | per thread |
| `kt` `RustFunction.last` | the last thread's view | one |
| Expo's record and shared-class registries, `ModuleRegistry.found`, `reservedIds` | one entry per class or module | per declared type |
| Activities: `PerActivity` state of an activity adopted after it was destroyed | one entry, until the activity is collected | weak references, pruned |
| `swift/RexcRuntime.swift:87` `RexcRegistry`, `RexcNodeDefinition.made`, vtables | one instance per module class | per declared class |
| `rs/js/node/keys.rs:15` `intern`, record factories in `rs/js/node/table.rs` | names and factories from generated code | per declared name or type and scope |
| `rs/web/js_wire.rs:240` `FIELD_NAMES`, `web/host.ts:42` `resolvedIds`, `rs/web/buffer_module.rs:69`, web `HostCache` | declared fields, modules | per declared name or module |
| `rexc-macros` statics, `rexc-codegen` caches | per member; one run of the CLI | |
| `rs/services`, `rexc::mock::service` | a provider for the process; a leaked fake per `mock::service` call | `service()` returns `&'static`; fakes are for tests only |

## 4. Checked and correct

| Area | Acquired | Released |
|---|---|---|
| `cpp/RexcCore.cpp:698` module | three global references | `module` drop, `:710`; also when `bind` fails |
| `cpp/RexcCore.cpp:385` `LocalFrame`, `ClosureArgs`, result local references | local references in long native calls | popped or deleted per call |
| `cpp/RexcCore.cpp:1092`, `:1394`, `RexcBuffers.cpp:199`, `:315` | platform object and buffer references | `SharedRef`, `RexcBuffer` or `Outcome` drop |
| `cpp/RexcCore.cpp:556` `gSubscriptions` | subscriptions | `Subscription` drop (`rs/android/module.rs:134`), and the failure paths of `subscribe` in Rust and C++ |
| `rs/android/closure.rs:221` | the closure's box | `drop_body`, when Rust drops it or Kotlin's lambda is collected after `detach` |
| `rs/android` async members (`Pending`, `PromiseHandle`) | the shared state's two references | one per side, on completion, cancel and failure to start |
| `kt` mark and release around `call`, `start`, `callLarge`, `deliverEvent`, `RexcCalls.resolve`, lambdas | lent handles | released to the mark on return and on throw |
| Android JSI bridge in `repos.gen` | JavaScript values, listeners, pending promises | runtime teardown; weak entries are swept; buffers report their size to both collectors |
| `rs/apple/rexc_buf.rs`, `with_stack_buf`, `RexcWriter` | malloc'd results | `Drop`/`deinit` on every path |
| `rs/apple/async_call.rs:159`, `RexcCompletion`, `RexcTaskHandle` | an async member's call | completion or drop, once |
| `swift/RexcBuffer.swift:87` adopting a closed buffer | the adopted reference | `deinit` runs although `init` throws (row 12's test starts with a closed buffer) |
| `swift/RexcExpo.swift:87` `_rexcConnectExpoEvents` | dispatcher and events hold each other | both belong to the module's one instance |
| Rexc's patch of expo-modules-core | the Rust modules runtime, scheduled tasks | `destroy()`, native state teardown; a task never run is destroyed with its box |
| `rexc-apple` Node half (`RexcNodeAPI`) | per-environment host, promises | environment cleanup hook |
| `jsi/Promises.cpp:46`, `Listeners.cpp:5`, `Scope` close | promises, listeners, wrappers | settle, removal, `close`; the harness checks for zero after 100 reloads |
| `rs/js/node/table.rs:413` `make_bytes`, `addon.rs` | bytes given to JavaScript, the reporter | finalizer or the failure path; replaced reporter released |
| Web generated closure arguments and events | entries of `web/closures.ts:3` | after the call or on unsubscribe |
| `crates/rexc-buffer`, `rs/mock_blocks.rs` | heap blocks | RAII; live blocks are counted |
| Codemod edits, Kotlin and Gradle plugins, `repos.gen` | build-time only, or covered above | |

## 5. General checks left in place

- Android: `LeakTest` counts the JVM's global references, pending async calls and the test kit's Rust allocations.
- Apple: `crates/rexc-apple-fixture/tests/leaks.rs` counts live buffer blocks and closures.
- JSI: `crates/rexc-js-tests/leaks.js`, run by `build.sh`. Web: the table sizes and object count in `web-roundtrip`.
- The Android codemod's test fails when an edited file is missing from `patch.json`. Such an edit was silently skipped.

## 6. Other bugs seen, not leaks, not fixed

- `check-mac-app.mjs` fails on the base commit too: `swift/RexcCodec.swift` calls `dlsym`, which that check forbids.
  `check-swift5.mjs` runs it as its last step, so it ends the same way; its own two steps pass.
- `check-rust-modules.mjs` stops in its setup, on the base commit too: the text it patches in Expo's stand-in `Core.swift`
  is no longer there. So nothing it checks was run.
- `crates/rexc/tests/services.rs` is flaky: `a_service_is_its_installed_provider_once` can see another test's fake.
- Swift 6.4.4 crashes when it compiles a synchronous `@MainActor` member that takes a closure (generated code in
  `RexcSpecMacro.swift`; reading `_rexcCaptured.value.0` instead of destructuring avoids it).
- An event with a `RexcBuffer` payload that JavaScript may hear doesn't compile in the Node half; one with a `SharedRef`
  is left out there.
- Web: a platform member with an `AsyncClosure` parameter doesn't compile; Rust closures get only their first argument;
  `rexcWebCallClosureAsync` isn't exported from `@improvelabs/rexc/web`; `install_<name>` returns
  `ERR_REXC_UNSUPPORTED_PLATFORM`.

## 7. Option for the user

Refuse a closure that returns a `RexcBuffer` when Kotlin code is compiled or generated. Kotlin's compiler plugin already
refuses a `RexcBuffer` inside a member's list or record; only a closure's result reaches the new runtime error.
