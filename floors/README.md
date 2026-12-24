# Floors

The fastest each operation Rexc exposes can be on each platform, whatever Rexc does: for every operation several
mechanisms are measured and the cheapest kept. These are the targets Rexc is held to.

**Reference GitHub Actions run:** [`50523311751`](https://github.com/ImproveLabs/Rexc/actions/runs/50523311751)
(commit `d3459289` on `trunk`, 2026-12-19, 11/11 jobs green, 3 independent trials per timed suite, 1,358 CI cases /
1,541 total Case IDs in [case-ids.txt](case-ids.txt)).

- `apple/`: Rust ↔ Swift via [Divan](https://github.com/nvzqz/divan) 0.1.21 (`floors/` + `rexc-today/`) plus a
  `libmalloc` `malloc_logger` audit capturing both Rust and Swift heap allocations per op. Rexc's own Apple benches
  (`rexc-today/`) run in the same CI job, so Apple ratios compare like with like.
- `rust-callgrind/`: Linux Rust deterministic CPU instruction counts (`Ir`, 0% jitter) via `iai-callgrind` 0.16.2 under
  Valgrind Callgrind.
- `android/`: HotSpot JVM via JMH 1.37 (`jmh/`, `-bm avgt -tu ns -prof gc` for exact B/op), Android ART via
  `androidx.benchmark` 1.4.1 (`benchmark/`, running on a Linux x86_64 KVM emulator in CI and on a physical Meta Quest 3
  locally), plus the Gradle-free `app_process` harness (`kotlin/`, `run-device.sh`) emitting the same Case IDs.
- `js/`: Node-API, `bun:ffi`, `node:ffi`, V8 Fast API, and Wasm on Bun 1.4.5, Node 26.13.1, and headless Playwright
  browsers (Chromium, Firefox, WebKit) via `mitata` 1.0.34, plus desktop Hermes JSI (`hermes/`) with uniform warmup,
  trimmed statistics, and `Instrumentation::getHeapInfo()` bytes/op.

## Runners and benchmark libraries

| Platform column | Runner (Actions / local) | Benchmark library | Deterministic metric |
| --- | --- | --- | --- |
| `apple` | `macos-26` — macOS 26.7.3 arm64, Apple M1 (Virtual, 3 vCPU), rustc 1.100.1, Swift 6.3.3 | Divan 0.1.21 | `libmalloc` `malloc_logger` allocs/op & B/op (Rust + Swift) |
| `rust-callgrind` | `ubuntu-24.04` — Linux x64, AMD EPYC 9V74 (4 vCPU), rustc 1.100.1, Valgrind 3.22.0 | `iai-callgrind` 0.16.2 | Exact CPU instructions (`Ir`) |
| `hotspot` | `ubuntu-24.04` — Linux x64, Intel Xeon Platinum 8573C (4 vCPU), OpenJDK 17.0.21.1 | JMH 1.37 (3 forks) | `-prof gc` (`gc.alloc.rate.norm` B/op) |
| `art-emulator` | `ubuntu-24.04` KVM — **x86_64 ART emulator (API 34, 2 vCPU, NOT Quest arm64)**, 3 parallel VMs | `androidx.benchmark` 1.4.1 | `allocationCount` (exact ART heap allocs/op) |
| `quest` (local) | **Local physical Meta Quest 3** — arm64 ART (API 34, 1.65–1.92 GHz, JIT warm) | `androidx.benchmark` 1.4.1 or `app_process` | `allocationCount` (`androidx.benchmark`) |
| `bun` / `wasm-bun` | `ubuntu-24.04` — Linux x64, AMD EPYC 7763 (4 vCPU), Bun 1.4.5 | `mitata` 1.0.34 | `bun:jsc` heap B/op |
| `node` / `wasm-node` | `ubuntu-24.04` — Linux x64, AMD EPYC 7763 (4 vCPU), Node v26.13.1 | `mitata` 1.0.34 | `node:v8` heap B/op |
| `hermes` | `macos-26` — macOS 26.7.3 arm64, Apple M1 (Virtual, 3 vCPU), Hermes 260318099.0.9 | C++ JSI runner (uniform stats) | Hermes `Instrumentation` heap B/op |
| `wasm-chromium` | `ubuntu-24.04` — Linux x64, AMD EPYC 9V74 (4 vCPU), Playwright Chromium 161 (headless, COI) | `mitata` 1.0.34 (in-page) | — |
| `wasm-firefox` | `ubuntu-24.04` — Linux x64, AMD EPYC 9V74 (4 vCPU), Playwright Firefox 162 (headless, COI) | `mitata` 1.0.34 (in-page) | — |
| `wasm-webkit` | `macos-26` — macOS 26.7.3 arm64, Apple M1 (Virtual, 3 vCPU), Playwright WebKit 27.2 (headless, COI) | `mitata` 1.0.34 (in-page) | — |

Notes on runners:
- **Why `macos-26` instead of `macos-15` for Apple:** `Floors.swift` benchmarks `Task.immediate` (the inline async
  floor), which requires macOS 26.0+. `macos-26` also runs desktop Hermes (via official Maven Central
  `hermesvm.framework`) and native Apple WebKit (Playwright's Linux WPE WebKit throttles headless Worker IPC to 60 Hz).
- **ART emulator vs. Quest 3:** GitHub Actions runs **x86_64 ART** on Linux KVM (`art-emulator`), not the Quest 3's
  arm64 SoC. The physical Quest 3 numbers stay in their own column below and are rerun locally.

## Floors against Rexc

Medians across 3 independent Actions trials (with min across trials in parentheses where useful), in **ns/op** unless
marked. Ratio = Rexc ÷ floor (median). Apple `Rexc today` numbers are from the same Actions run (`rexc-today/`);
Quest and JS `Rexc today` numbers are from prior local sessions (`docs/STATUS.md` and
`crates/rexc-js-tests/performance.py`).

| Operation | Platform | Runner | Floor (mechanism, Actions med / min) | Local Quest 3 (arm64 ART) | Rexc today | Ratio |
| --- | --- | --- | --- | --- | --- | --- |
| Rust → platform sync call | Apple | `macos-26` arm64 | **0.92** / 0.67 (`direct-bl-blackbox`, 0 allocs) | — | 1.37 (0 allocs) | 1.5× |
| | ART (x86_64 emu) / HotSpot | `ubuntu-24.04` KVM / x64 | **31.2** / 30.0 (`static-varargs`; attach 38.5) / **67.3** (`static-a`, 0 B) | **77** (`CallStaticIntMethodA` + attach) | 186.6 (Quest, older R8) | 2.4× (Quest) |
| Property get | Apple | `macos-26` arm64 | **1.01** / 0.74 (`let`; `@exclusivity(unchecked)` 1.51; `var` 5.52) | — | 1.41 (0 allocs) | 1.4× |
| Kotlin → Rust call | ART (x86_64 emu) / HotSpot | `ubuntu-24.04` KVM / x64 | **2.23** / 2.19 (`@CriticalNative`; `external` 6.82) / **10.9** (`external`) | **2.5** (`@CriticalNative`; `external` 32) | not measured | — |
| JavaScript → native sync call | Bun | `ubuntu-24.04` x64 | **2.50** / 2.49 (`bun:ffi`; Node-API 51.9) | — | 123 (local Mac) | ≈49× (2.4× vs N-API) |
| | Node | `ubuntu-24.04` x64 | **5.01** / 4.92 (V8 Fast API; Node-API 43.5; `node:ffi` 39.6) | — | 112 (local Mac) | ≈22× (2.6× vs N-API) |
| | Hermes | `macos-26` arm64 | **27.2** noop / **59.4** add (`HostFunction`, 0 B) | — | 56.3 (local Mac) | ≈1–2× |
| String echo, 16 B ASCII | Apple | `macos-26` arm64 | **86.8** / 68.5 (`decoding-with-utf8`, 2 allocs) | — | 232 (5 allocs) | 2.7× |
| String echo, 16 non-ASCII chars | Apple | `macos-26` arm64 | **158** / 88.7 (public, 2 allocs; in-SPI 38.4 + borrow 1.5) | — | 1,251 (12 allocs) | 7.9× |
| String echo, 1 KiB ASCII | Apple | `macos-26` arm64 | **243** / 158 (`decoding-with-utf8`, 2 allocs) | — | 1,403 (6 allocs) | 5.8× |
| String echo, 1 KiB non-ASCII | Apple | `macos-26` arm64 | **1,243** / 1,075 (public, 2 allocs; in-SPI 107 + borrow 1.7) | — | 21,250 (16 allocs) | 17× (≈200× vs SPI) |
| String `r→k` + `k→r`, 16 B ASCII (`greet`) | ART (x86_64 emu) / HotSpot | `ubuntu-24.04` KVM / x64 | **83.6 + 18.0 ≈ 102** (1 alloc) / **137 + 65 ≈ 203** (56 B) | **≈290** (`NewStringUTF` + `GetStringUTFRegion`) | 1,560 (Quest) | ≈5× (Quest) |
| String echo, 16 B ASCII | Bun / Node / Hermes | `ubuntu-24.04` / `macos-26` | **57.9** (`bun:ffi`; N-API 91.3) / **38.2** (V8 view; N-API 56.5) / **96.3** (32 B) | — | 209 / 255 / 179 (local) | ≈3.6× / 6.7× / 1.9× |
| String echo, 1 KiB ASCII | Bun / Node / Hermes | `ubuntu-24.04` / `macos-26` | **150** (`bun:ffi`; N-API 188) / **96.5** (V8 view; N-API 108) / **145** (1,040 B) | — | 423 / 466 / 1,390 (2k, local) | ≈2.8× / 4.8× / ≈5× |
| Bytes echo, 1 KiB | Apple | `macos-26` arm64 | **284** / 201 (`data-copy-vec`, 3 allocs) | — | 570 (7 allocs) | 2.0× |
| Record round trip (string, list, bool, double?) | Apple | `macos-26` arm64 | **317** / 226 (`repr(C)` views, 5 allocs; flat buffer 346) | — | 512 (10 allocs) | 1.6× |
| Scalar record | Apple | `macos-26` arm64 | **0.91** / 0.67 (HFA registers, 0 allocs; pointer 2.69) | — | buffer ABI, not measured | — |
| | ART (x86_64 emu) / HotSpot, R→K | `ubuntu-24.04` KVM / x64 | **56.3** flattened (127 as object, 1 alloc) / **99.4** (229 as object, 40 B) | **149** flattened (383 & 40 B as data class) | not measured | — |
| 100 scalar records | Apple | `macos-26` arm64 | **127** / 79.7 (`in-place-vec`, 1 alloc; Swift Array memcpy 242, 2 allocs) | — | 3,633 (22 allocs) | 29× |
| Record to JavaScript | Bun / Node / Hermes | `ubuntu-24.04` / `macos-26` | **159** (scratch) / **220** (scratch, 98 B) / **317** (cached factory, 240 B) | — | 636 / 1,640 / 817 (local) | ≈4.0× / 7.5× / 2.6× |
| Swift → Rust closure `(Int) -> Int` | Apple | `macos-26` arm64 | **1.27** / 1.01 (C fn pointer + ctx, 0 allocs; Swift wrapper 5.29) | — | 13.6 (local Mac) | ≈11× |
| Kotlin → Rust closure `(Int) -> Int` | ART (x86_64 emu) / HotSpot | `ubuntu-24.04` KVM / x64 | **2.52** static / **5.57** `fun interface` (`@CriticalNative`) / **10.5** | **2.5** (`fun interface` → `@CriticalNative`) | not measured on Quest | — |
| Kotlin → Rust record closure | ART (x86_64 emu) / HotSpot | `ubuntu-24.04` KVM / x64 | **11.5** / 11.3 (`@CriticalNative`, 10 prims, 0 allocs) / **16.1** | **17.0** (`@CriticalNative`, 10 prims) | 497 (Quest, `KeyEvent`) | 29× (Quest) |
| Event to one Rust subscriber, small record | Apple | `macos-26` arm64 | **1.35** / 1.12 (`plain-property`; atomic ptr **1.48**, 0 allocs) | — | 386 (4 allocs) | 260× |
| | ART (x86_64 emu) / HotSpot | `ubuntu-24.04` KVM / x64 | **2.52** / 2.19 (`@CriticalNative`, 0 allocs) / **11.2** | **3.1** (`@CriticalNative`) | not measured | — |
| 100k events from another thread | Bun / Node / Hermes | `ubuntu-24.04` / `macos-26` | **1.25 ms** / **1.53 ms** (`uv_async` batch) / **3.19 ms** (batched loop) | — | 60.4 / 139 ms (local) | ≈48× / 91× |
| Async call that completes without suspending | Apple | `macos-26` arm64 | **592** / 537 (`Task.immediate`, 4 allocs; inline await 62.1, 0 allocs) | — | 7,395 / 3,645 (8 allocs) | 12.5× |
| | ART (x86_64 emu) / HotSpot | `ubuntu-24.04` KVM / x64 | **37.0** callback / **127** stdlib (4 allocs) / **96.2** stdlib (72 B) | **219** (stdlib `startCoroutine`; Unconfined 1,122) | not measured | — |
| Async call that suspends | Apple | `macos-26` arm64 | **2.17 µs** / 1.62 µs (spin, 5 allocs) / **12.0 µs** / 3.33 µs (ulock/park) | — | not measured | — |
| | ART (x86_64 emu) / HotSpot | `ubuntu-24.04` KVM / x64 | **8.06 µs** / 0.86 µs (spin) / **34.4 µs** (futex) / **3.86 µs** / 27.5 µs | **885 ns** (spin) / **≈15 µs** (futex) | not measured | — |
| Async, one at a time | Bun / Node / Hermes | `ubuntu-24.04` / `macos-26` | **1.84 µs** (`uv_async`) / **2.31 µs** (TSFN) / **1.92 µs** (batched queue) | — | 15.2 / 20.5 µs (local) | ≈8.3× / 8.9× |
| Async, 256 in flight | Bun / Node / Hermes | `ubuntu-24.04` / `macos-26` | **296** (`uv_async`) / **448** (`uv_async`) / **1,762** (batched queue) | — | 1.68 / 2.90 µs (local) | ≈5.7× / 6.5× |
| Background thread → main thread | Apple | `macos-26` arm64 | **9.92 µs** / 3.92 µs (`dispatch_sync_f`, 0 allocs; Swift sync 10.7 µs) | — | 16.8 µs / 6.23 µs (9 allocs) | 1.7× |
| Already on the main thread | Apple | `macos-26` arm64 | **1.27** / 1.00 (`pthread_main_np` + call, 0 allocs) | — | not measured | — |
| Platform object clone + drop | Apple | `macos-26` arm64 | **4.93** / 4.34 (`swift_retain`/`release`, 0 allocs; `objc_retain` 5.14) | — | 34.2 (0 allocs) | 6.9× |
| Rust holds a Kotlin object | ART (x86_64 emu) / HotSpot | `ubuntu-24.04` KVM / x64 | **79.3** global (14.4 µs 4t) / **22.6** local; HotSpot **97.5** (1.23 µs 4t) / **27.6** | **157** global (2.3 µs 4t); **91** local | not measured | — |
| Buffer field, Rust | Apple / ART (emu) / HotSpot | `macos-26` / `ubuntu-24.04` | **2.39** / **0.17** / **0.38** (volatile ptr, 0 allocs) | **0.6** (volatile ptr) | 0.52 (Apple) / 1.06 (Quest) | ≈1–2× |
| Buffer field, platform | Apple / ART (emu) / HotSpot | `macos-26` / `ubuntu-24.04` | **1.12** / **10.4** (`ByteBuffer`; pinned `int[]` **2.48**) / **1.55** (`Unsafe` 1.14) | **17.9** (`ByteBuffer`; **2.5** pinned `int[]`) | 0.92 (Apple) / 22.0 (Quest) | ≈1.2× |
| Buffer hand-over K→R / R→K (1 KiB) | ART (x86_64 emu) / HotSpot | `ubuntu-24.04` KVM / x64 | **1.80** / **59.2** (0 allocs) / **10.6** / **74.2** (0 B) | **2.5** / **72** | 703 / 215 (Quest) | 280× / 3× (Quest) |
| 1 MB shared block | Apple | `macos-26` arm64 | **229** / 182 (`malloc`, 1 alloc) | — | 83 (reused block, local) | <1× |
| Error result | Apple | `macos-26` arm64 | **2.47** (error code, 0 allocs) / **40.7** / 7.39 (typed `throws`, 0 allocs) | — | 821 (+665 over Ok 156, +3 allocs) | 20× (332× vs code) |
| Service call, module lookup | Apple / Rust | `macos-26` arm64 | **2.33** / 1.92 (`OnceLock<&dyn>`, 0 allocs; atomic ptr 2.47) | — | not measured | — |
| Library load to first call | Bun / Node | `ubuntu-24.04` x64 | **0.15 ms** / **0.11 ms** (`process.dlopen` tiny `.node`) | — | 6.11 / 2.40 ms (local) | ≈41× / 22× |

### Wasm floors across 5 hosts (Actions run `50523311751`, medians across 3 trials)

All 5 hosts support native WebAssembly JS String Builtins (`builtins=native`) and cross-origin isolation (`COI=true`,
`SharedArrayBuffer` + `Atomics.waitAsync` enabled).

| Operation | `wasm-bun` (`ubuntu-24.04`) | `wasm-node` (`ubuntu-24.04`) | `wasm-chromium` (`ubuntu-24.04`) | `wasm-firefox` (`ubuntu-24.04`) | `wasm-webkit` (`macos-26`) |
| --- | ---: | ---: | ---: | ---: | ---: |
| `call.sync-add` (ns/op) | 3.1 | 2.9 | 2.5 | 4.0 | 2.5 |
| `string.echo-ascii-16` (ns/op) | 68.8 (`buffer-latin1`) | 92.3 (`buffer-latin1`) | 261 (`TextEncoder`/`Decoder`) | 420 (`TextEncoder`/`Decoder`) | 425 (`TextEncoder`/`Decoder`) |
| `string.echo-ascii-1k` (ns/op) | 213 (`buffer-latin1`) | 153 (`buffer-latin1`) | 1,196 (`TextEncoder`/`Decoder`) | 1,401 (`TextEncoder`/`Decoder`) | 606 (`TextEncoder`/`Decoder`) |
| `bytes.out-1k` in-place (ns/op) | 256 | 247 | 250 | 215 | 24.4 |
| `record.scalar-10-out` (ns/op) | 9.0 | 11.1 | 7.3 | 4.9 | 9.8 |
| `record.rec4-out` (ns/op) | 296 | 250 | 175 | 440 | 317 |
| `closure.native-to-js` (ns/op) | 7.3 | 6.8 | 5.7 | 7.0 | 4.3 |
| `object.rust-method` handle (ns/op) | 7.4 | 3.3 | 3.7 | 4.9 | 4.9 |
| `load.instantiate` tiny (ns/op) | 35.2 µs | 24.1 µs | 13.7 µs | 53.6 µs | 5.65 µs |
| `async.ready` (ns/op) | 33.6 | 33.5 | 22.0 | 13.0 | 20.8 |
| `async.one-at-a-time` (ns/op) | 25.0 µs (SAB) | 20.1 µs (SAB) | 17.4 µs (SAB) | 18.9 µs (SAB) | 105 µs (`postMessage`) |
| `async.in-flight-256` (ns/op) | 1.76 µs | 2.10 µs | 4.55 µs | 12.1 µs | 5.09 µs |
| `event.events-100k` batch-1024 (ms/100k) | 1.2 ms | 0.7 ms | 5.9 ms | 1.1 ms | 1.4 ms |

### Rust deterministic instruction counts (`iai-callgrind`, `ubuntu-24.04` x64, 0% jitter)

| Case ID | Instructions (`Ir`) |
| --- | ---: |
| `service.lookup@rust-callgrind/direct-noinline-ref` | 12 |
| `call.sync-add@rust-callgrind/rust-noinline` | 15 |
| `call.sync-add@rust-callgrind/fn-ptr-indirect` | 18 |
| `error.rust-result@rust-callgrind/ok-code` / `err-code` | 22 / 22 |
| `service.lookup@rust-callgrind/oncelock-dyn` | 23 |
| `load.module-lookup@rust-callgrind/atomic-ptr-acquire` / `relaxed` | 23 / 23 |
| `error.rust-result@rust-callgrind/err-string` | 74 |
| `buffer.field-rust@rust-callgrind/volatile` | 207 |
| `record.scalar@rust-callgrind/flat-encode-decode` | 217 |
| `record.round-trip@rust-callgrind/flat-encode-decode` | 1,025 |
| `record.list-100@rust-callgrind/flat-encode-decode` | 8,165 |
| `string.utf8-to-utf16@rust-callgrind/nonascii-1k` / `ascii-1k` | 13,591 / 16,281 |

Not yet measured in CI: Rexc on web/wasm, Rexc on Android/JS in the same CI job, physical Quest 3 (stays local),
Hermes on a mobile device, and a physical iOS device.

## Stability across trials

Spread per group = median across cases in that area of `(max_trial_median − min_trial_median) / median_of_trial_medians`
from run `50523311751`:

| Suite (trials) | Runner | Median spread range across areas | Notes |
| --- | --- | --- | --- |
| `rust-callgrind` (1) | `ubuntu-24.04` | **0.0%** (all 7 areas) | Deterministic Valgrind Callgrind instruction counts |
| `hotspot` (3 forks) | `ubuntu-24.04` | **0.3% – 3.6%** (event 0.3%, call 0.7%, async 3.6%) | Tightest timed suite; `-prof gc` B/op is exact |
| `node` (3) | `ubuntu-24.04` | **0.6% – 5.5%** (call 0.6%, string 3.1%, async 3.4%, bytes 5.5%) | Very tight; V8 heap B/op recorded |
| `bun` (3) | `ubuntu-24.04` | **1.2% – 10.5%** (call 1.2%, event 1.6%, async 7.1%, load 10.5%) | Tight; JSC heap B/op recorded |
| `wasm-chromium` (3) | `ubuntu-24.04` | **0.0% – 9.5%** (record 0.0%, call 0.3%, async 8.1%, event 9.5%) | 5 µs COI timer step |
| `wasm-firefox` (3) | `ubuntu-24.04` | **0.0% – 6.1%** (load 46.9% outlier) | 40 µs COI timer step |
| `wasm-bun` / `wasm-node` (3) | `ubuntu-24.04` | **1.3% – 13.5%** / **0.4% – 9.1%** (node event 58.2%) | Sub-ms batch event jitter |
| `hermes` (3) | `macos-26` | **5.7% – 19.8%** (event 5.7%, string 6.0%, async 19.8%) | Virtualized 3-vCPU M1 VM; exact heap B/op |
| `wasm-webkit` (3) | `macos-26` | **0.0% – 33.5%** (load 74.5% outlier) | 20 µs timer step on 3-vCPU M1 VM |
| `art-emulator` (3 VMs) | `ubuntu-24.04` KVM | **19.1% – 29.2%** (async 19.1%, object 20.4%, call 24.1%, event 29.2%) | 3 independent KVM VMs (`lockedClocks=false`); `allocationCount` is exact |
| `apple` (3) | `macos-26` | **9.9% – 27.5%** (record 66.9%, async 79.3% on cross-thread parks) | Virtualized 3-vCPU M1 VM; `libmalloc` allocs/op are exact |

## What the floors say

- **At the floor already:** Apple sync calls (1.37 vs 0.92 ns, 0 allocs) and properties (1.41 vs 1.01 ns, 0 allocs),
  Rust and Swift buffer field access, and shared memory blocks.
- **Allocation gaps exposed by deterministic counters:** On Apple, `rexc-today` does 5 allocs on a 16 B ASCII string
  echo (floor: 2), 16 allocs on a 1 KiB non-ASCII string echo (floor: 2), 22 allocs on `list-100` (floor: 1–2), 4
  allocs on scalar event emission (floor: 0), 8 allocs on inline async (floor: 4 for `Task.immediate`, 0 inline), and
  5 allocs on thrown errors (floor: 0).
- **The largest latency gaps** come from a few mechanisms: Node-API where `bun:ffi` or V8 Fast API exist; encoded
  buffers where a C struct, pointer + length, or flattened arguments would do (events, lists of records, scalar
  records, record closures, errors); UTF-16 string conversion and re-validation; tasks and parks where an async member
  completes inline; and plain JNI natives where `@CriticalNative` applies.

## Rerun

### Local suites

```sh
# Apple (Divan + libmalloc audit + rexc-today)
node floors/apple/run.mjs --trials=3 --rexc-today --out-dir=results/local

# Rust deterministic instruction counts (Linux with Valgrind installed)
node floors/rust-callgrind/run.mjs --out-dir=results/local

# HotSpot JVM (JMH + -prof gc, 3 forks)
node floors/android/jmh/run.mjs --forks=3 --out-dir=results/local

# Android ART emulator (androidx.benchmark via Gradle, requires running emulator)
node floors/android/benchmark/run.mjs --platform=art-emulator --trials=1 --out-dir=results/local

# JavaScript hosts, Wasm, Browsers (Playwright + mitata) and desktop Hermes
cd floors/js
./build.sh
bun install --frozen-lockfile
npx playwright install chromium firefox webkit
node run.mjs --suite=bun,node,wasm-bun,wasm-node,browsers --trials=3 --out-dir=results/local
./hermes/build.sh && node run.mjs --suite=hermes --trials=3 --out-dir=results/local
```

### Physical Quest 3 (local only)

Option A — **`androidx.benchmark` via Gradle** (same library & Case IDs as Actions, with `allocationCount`):

```sh
ANDROID_SERIAL=<quest-serial> node floors/android/benchmark/run.mjs --platform=quest --trials=3 --out-dir=results/quest
```

Option B — **Gradle-free `app_process` harness** (faster iteration on device, emits the same `@quest` Case IDs):

```sh
floors/android/build.sh
ANDROID_SERIAL=<quest-serial> floors/android/run-device.sh > floors/android/results/quest3.tsv
python3 floors/android/merge.py
```

### GitHub Actions workflow

Workflow sources live in `packages/dev/improve/rexc/configs/github/workflows/floors.wac.ts` (with one module per job:
`floors-apple-job.ts`, `floors-rust-callgrind-job.ts`, `floors-hotspot-job.ts`, `floors-art-emulator-job.ts`,
`floors-js-job.ts`, `floors-browsers-job.ts`, `floors-summary-job.ts`). Regenerate `.github/workflows/floors.yml` with:

```sh
bun --bun wac-fest generate --warn-only
```

Triggers: `workflow_dispatch` (with optional `trials` input), and nightly `schedule` (`0 7 * * *`).
Pushes to `trunk` never run it, because they never run a heavy build.
