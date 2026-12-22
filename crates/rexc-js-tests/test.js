import { RustCounter } from "../rexc-counter/generated/typescript/RustCounter.gen";

(function () {
  function assert(ok, message) { if (!ok) throw new Error(message); }
  function throws(fn, code, ...pieces) {
    try { fn(); } catch (e) {
      assert(e instanceof Error && e.code === code && pieces.every(p => e.message.includes(p)),
        "wrong error " + e.code + " " + e.message);
      return;
    }
    throw Error("missing " + code);
  }
  assert(RustCounter.nextValue === expo.modules.RustCounter.nextValue, "generated fingerprint must match");
  assert(RustCounter.nextValue(1) === 2 && RustCounter.nextValue(4, 3) === 7, "sample");
  throws(() => RustCounter.nextValue(2147483647), "ERR_COUNTER_OVERFLOW", "overflow");
  const m = expo.modules.Check;
  const bench = expo.modules.Bench;
  assert(expo.modules.Manual.add(1, 2) === 3 && bench.add.length === 2, "descriptor");
  assert(/^[a-f0-9]{16}$/.test(m.__rexcFingerprint) && !m.helper, "fingerprint and private helper");
  assert(bench.noop() === undefined && m.select(true, 2, 3) === 2, "unit/boolean");
  const numbers = {
    flag: false, signedByte: -128, short: -32768, integer: -2147483648, long: -(2 ** 63),
    byte: 255, word: 65535, count: 4294967295, big: BigInt("18446744073709551615"),
    single: 1.25, double: -9.125
  };
  const result = m.numbers(numbers);
  for (const key of Object.keys(numbers)) assert(result[key] === numbers[key], "number " + key);
  assert(m.integer(2 ** 53) === 2 ** 53 && m.unsigned(BigInt(0)) === BigInt(0), "64-bit integers");
  for (const bad of [2 ** 63, -(2 ** 64), 1.2, NaN, Infinity, -Infinity, "17", undefined]) {
    throws(() => m.integer(bad), "ERR_REXC_ARGUMENT", "inputValue", "i64");
  }
  for (const bad of [-1, 256, 0.5]) throws(() => m.byte(bad), "ERR_REXC_ARGUMENT", "u8", String(bad));
  for (const bad of [1, BigInt(-1), BigInt("18446744073709551616")]) {
    throws(() => m.unsigned(bad), "ERR_REXC_ARGUMENT", "input", "bigint");
  }
  throws(() => bench.add(false, 1), "ERR_REXC_ARGUMENT", "a", "number", "boolean");
  throws(() => bench.add(1), "ERR_REXC_ARGUMENT", "b", "undefined");
  throws(() => bench.sum([1, "2"]), "ERR_REXC_ARGUMENT", "values", "number", "string");
  assert(bench.sum([]) === 0 && bench.sum([1, 2.5]) === 3.5, "numbers");
  for (const s of ["", "a\0b", "é日💡", "a".repeat(2048), "ab".repeat(512) + "💡",
    // ASCII runs converted a block at a time, broken by every other width at and beside a block's edges.
    ...[15, 16, 17, 31, 32, 33].flatMap(n => ["é", "日", "💡"].map(c => "x".repeat(n) + c + "y".repeat(n) + c + "z"))]) {
    assert(m.text(s) === s, "string");
  }
  const bytes = new Uint8Array([1, 255, 0, 10]);
  const part = m.bytes(bytes.subarray(1, 3));
  assert(part instanceof Uint8Array && part.length === 2 && part[0] === 255 && part[1] === 0, "byte view");
  part[0] = 6;
  assert(bytes[1] === 255 && m.bytes(part)[0] === 6 && m.bytes(new Uint8Array(0)).length === 0, "byte ownership");
  for (const bad of [[], new Uint16Array(2), bytes.buffer]) throws(() => m.bytes(bad), "ERR_REXC_ARGUMENT", "Uint8Array");
  assert(m.count(bytes) === 4 && m.count() === null, "optional byte slice");
  assert(m.progress({done: 2, total: 5}) === 2 && m.progress(undefined) === null, "optional borrow");
  assert(m.remaining({done: 1, total: 5}) === 4 && m.optional("yes") === "yes", "borrow");
  assert(m.optional() === null && m.optional(null) === null && m.optional(undefined) === null, "optional");
  assert(m.url("https://example.com/") === "https://example.com/", "url");
  const date = m.date(new Date(12750));
  assert(date instanceof Date && date.getTime() === 12750, "date");
  const map = m.map(JSON.parse('{"__proto__":[3],"é":[4,5],"none":null}'));
  assert(map["é"][1] === 5 && map.none === null && map.__proto__[0] === 3 &&
    Object.getPrototypeOf(map) === Object.prototype, "map keys");
  assert(JSON.stringify(m.lists([[false], [], [true]])) === "[[false],[],[true]]", "nested slices");
  assert(m.mode("fastForward") === "fastForward" && m.mode("stop") === "stop", "enum");
  throws(() => m.mode("bad"), "ERR_REXC_ARGUMENT", "fastForward", "stop", "bad");
  assert(m.status({type: "idle", extra: 1}).type === "idle", "unit union");
  const running = m.status({type: "running", done: 2, total: 4, extra: 1});
  assert(running.done === 2 && running.total === 4 && !("extra" in running), "flattened union");
  throws(() => m.status({type: "oops"}), "ERR_REXC_ARGUMENT", "idle", "running", "failed", "oops");
  throws(() => m.status({type: "running", done: 1}), "ERR_REXC_ARGUMENT", "total", "undefined");
  throws(() => m.status(null), "ERR_REXC_ARGUMENT", "Status", "null");
  const items = Array.from({length: 100}, (_, i) => ({
    itemName: String(i), enabled: i % 2 === 0, note: undefined,
    detail: {kind: "value", type: "error", state: {type: "failed", errorMessage: "oops"}}
  }));
  const nested = m.nested([[{itemName: "a", detail: {kind: "empty"}}], items]);
  assert(nested[0][0].enabled === null && nested[0][0].detail.kind === "empty", "missing field");
  assert(nested[1].every((item, i) => item.enabled === (i % 2 === 0) && item.itemName === String(i) &&
    item.note === null && item.detail.state.errorMessage === "oops" && item.detail.type === "error"), "nested");
  const sentinel = Error("getter");
  try {
    m.status({get type() { throw sentinel; }});
    throw Error("getter did not throw");
  } catch (e) { assert(e === sentinel, "original exception"); }
  assert(m.status({get type() { return m.status({type: "idle"}).type; }}).type === "idle", "re-entry");
  try {
    m.checked(0);
    throw new Error("expected a missing source");
  } catch (error) {
    assert(error instanceof Error, "declared failure is an Error");
    assert(error.code === "ERR_MISSING", "declared code");
    assert(error.message === "The source café.txt is missing.", "formatted message");
    assert(error.path === "café.txt", "string field");
    assert(error.progress.done === 1, "record field done");
    assert(error.progress.total === 3, "record field total");
  }
  throws(() => m.checked(-1), "ERR_DENIED", "Access denied");
  throws(() => m.crash(), "ERR_REXC_PANIC", "fixture panic");
  assert(m.checked(2) === 3, "runtime survived");
  log("Hermes bridge tests passed");
})();

// The same declaration is compiled into the test library and read by rexc-codegen.
// Only an identical transitive fingerprint selects the original module.
(function () {
  const { Downloads } = require("../rexc-codegen/tests/fixtures/crates/rexc-lifetimes-fixture/generated/typescript/Downloads.gen");
  if (Downloads.start !== expo.modules.Downloads.start) throw Error("object or listener fingerprint drift");
  const download = Downloads.start("test", () => {});
  if (Downloads.group([download]).items[0] !== download || Downloads.active(download).handle !== download)
    throw Error("object lost identity in a derived type");
  download.dispose();
})();
