package dev.improve.rexc

import dalvik.annotation.optimization.CriticalNative
import dalvik.annotation.optimization.FastNative
import io.github.expo.kolibri.Kolibri
import io.github.expo.kolibri.binary.BinaryBuffer

/**
 * The natives of `librexc-core`: kolibri (the one copy in the process) plus the Rexc C ABI. It links
 * no JSI, Hermes or React Native, so a process that only serves Rust loads nothing else.
 *
 * Loading order matters only for which library kolibri's Kotlin side believes it lives in:
 * [Kolibri.load] keeps the first name it is given. Rexc names `rexc-core` first, so later
 * `ExpoModulesV2.load()` calls (made by Expo's own classes) become no-ops instead of loading the
 * JSI bridge. A process that wants JavaScript loads the bridge explicitly with [loadJavaScriptBridge];
 * the bridge links `librexc-core` for kolibri, so both share one binary buffer per thread.
 */
internal object RexcNatives {
  const val CORE_LIBRARY = "rexc-core"
  const val JS_BRIDGE_LIBRARY = "expo-modules-v2"

  init {
    // Through Kolibri alone: it marks itself loading first, which kolibri's own classes (initialized
    // while JNI_OnLoad registers their natives) require. Expo's later `Kolibri.load("expo-modules-v2")`
    // calls are then no-ops, so nothing pulls the JSI bridge in.
    Kolibri.load(CORE_LIBRARY)
  }

  fun ensureLoaded() = Unit

  fun loadJavaScriptBridge() {
    System.loadLibrary(JS_BRIDGE_LIBRARY)
  }

  /** The address of the static `rexc_api` table: what a Rust library is handed at startup. */
  @CriticalNative @JvmStatic external fun nativeApi(): Long

  @FastNative @JvmStatic external fun nativeCreateHost(host: RexcHost): Long

  @FastNative @JvmStatic external fun nativeDestroyHost(pointer: Long)

  /** Settles the Rust call [id]: on success the result is the first [length] bytes of this thread's buffer. */
  @JvmStatic external fun nativeComplete(id: Long, ok: Boolean, length: Int, code: String?, message: String?, fields: ByteArray?)

  /** Hands the first [length] bytes of this thread's buffer to each Rust subscription in [ids]. */
  @JvmStatic external fun nativeEmit(ids: LongArray, length: Int)

  /** Single-subscriber fast path of [nativeEmit]: avoids passing a [LongArray] across JNI. */
  @JvmStatic external fun nativeEmitSingle(id: Long, length: Int)

  /** Reports activity [id] created or destroyed to the Rust subscribers of `rexc_api.activity_subscribe`. */
  @CriticalNative @JvmStatic external fun nativeActivity(id: Int, created: Boolean)

  /**
   * Runs the Rust closure behind [pointer] inline via `@CriticalNative` (no `JNIEnv*`, no `jclass`,
   * no object params). Returns `>= 0` written bytes on this thread's buffer, or `-2` when a pending
   * error was stored in TLS (caller invokes [nativeThrowClosureError]).
   * Caller must keep the owning [RustFunction] reachable across the call.
   */
  @CriticalNative @JvmStatic external fun nativeCallClosureFast(pointer: Long, length: Int): Int

  /**
   * Runs the Rust closure behind [pointer] inline with its arguments in eight 64-bit slots via
   * `@CriticalNative`. Returns the result slot; if an error occurred, a TLS flag is set and
   * [nativeHasClosureError] is checked on the cold sentinel or via [nativeCallSlots].
   * Actually: since any 64-bit value can be a valid slot result, we return `Long` and check
   * [nativeCallSlotsFast] only when we know or check a fast TLS flag, OR return status.
   * Here we keep [nativeCallSlots] `@FastNative` for arbitrary 64-bit return values and also expose
   * [nativeThrowClosureError] for `@CriticalNative` buffered calls.
   */
  @FastNative @JvmStatic external fun nativeCallSlots(
    function: RustFunction, pointer: Long,
    a0: Long, a1: Long, a2: Long, a3: Long, a4: Long, a5: Long, a6: Long, a7: Long,
  ): Long

  /** Throws the [RexcCallException] stashed in TLS by [nativeCallClosureFast]. */
  @FastNative @JvmStatic external fun nativeThrowClosureError(): Nothing

  /** [nativeCallClosureFast] with arguments too large for the thread's buffer: the first [length] bytes of [arguments]. */
  @FastNative @JvmStatic @JvmName("nativeCallClosureBuffer") external fun nativeCallClosureBuffer(function: RustFunction, pointer: Long, arguments: BinaryBuffer, length: Int): Int

  /**
   * Starts the async Rust closure behind [function] for the call [id]: its arguments are the first [length]
   * bytes of [arguments], or of this thread's buffer when that is null. Returns the result's length on this
   * thread's buffer when the future was ready at once, or -2 (pending); throws [RexcCallException].
   */
  @JvmStatic @JvmName("nativeStartClosure") external fun nativeStartClosure(function: RustFunction, pointer: Long, arguments: BinaryBuffer?, length: Int, id: Long): Int

  /** The call [id] was cancelled: Rust drops its future. */
  @CriticalNative @JvmStatic external fun nativeCancelClosureFast(pointer: Long, id: Long)

  /** Whether a shared library whose file name contains [name] is mapped into this process. */
  @JvmStatic external fun nativeIsLoaded(name: String): Boolean
}
