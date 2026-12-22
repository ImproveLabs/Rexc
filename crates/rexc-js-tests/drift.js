// Re-evaluating the bytecode in the same runtime simulates installing a new JS bundle.
(function () {
  const installed = expo.modules.RustCounter;
  installed.__rexcFingerprint = "old";
  const missing = !installed.nextValue;
  const { RustCounter } = require("../rexc-counter/generated/typescript/RustCounter.gen");
  if (!missing) {
    if (RustCounter.nextValue(8) !== 9) throw Error("old function unavailable");
    if (RustCounter.nextValue === installed.nextValue) throw Error("drift check was skipped");
    delete installed.nextValue;
    return;
  }
  try {
    RustCounter.nextValue(8);
  } catch (e) {
    if (e.code === "ERR_REXC_DRIFT" && e.message.includes("RustCounter.nextValue") &&
        e.message.includes("Rebuild")) {
      log("Missing function reported");
      return;
    }
    throw e;
  }
  throw Error("missing function should throw");
})();

(function () {
  const native = expo.modules.Downloads;
  native.__rexcFingerprint = "older";
  const existing = native.start("test", () => {});
  const prototype = Object.getPrototypeOf(existing);
  if (Object.getOwnPropertyDescriptor(prototype, "cancel").value) delete prototype.cancel;
  const { Downloads } = require("../rexc-codegen/tests/fixtures/crates/rexc-lifetimes-fixture/generated/typescript/Downloads.gen");
  if (Downloads.start === native.start) throw Error("missing object drift check");
  for (const object of [existing, Downloads.start("test", () => {})]) {
    try {
      object.cancel();
      throw Error("missing object member should throw");
    } catch (e) {
      if (e.code !== "ERR_REXC_DRIFT" || !e.message.includes("Download.cancel") ||
          !e.message.includes("Rebuild")) throw e;
    }
    object.dispose();
  }
})();
