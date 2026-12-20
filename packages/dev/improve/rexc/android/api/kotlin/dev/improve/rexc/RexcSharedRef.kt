package dev.improve.rexc

import dalvik.annotation.optimization.FastNative
import io.github.expo.kolibri.CalledFromNative
import io.github.expo.modules.v2.SharedRef
import io.github.expo.modules.v2.sharedobjects.SharedObjectRegistry

/**
 * A [SharedRef] that carries any platform object (DESIGN.md, "Platform objects"): what Rexc creates when Rust hands
 * Kotlin an object for a `SharedRef<T>` parameter or closure result, and what Kotlin code may create to hand one to
 * Rust. Expo Modules 2.0 makes [SharedRef] abstract; this is its plain concrete form.
 *
 * A `@Rexc` member declares `SharedRef<T>`, never this class, so that any `SharedRef` crosses. Rust holds a reference
 * to [ref], the carried object, not to this wrapper: an object handed to Rust and back arrives in a new wrapper.
 */
class RexcSharedRef<T : Any> @CalledFromNative(by = "rexc/RexcCore.cpp") constructor(ref: T) : SharedRef<T>(ref) {
  override fun toString(): String = "RexcSharedRef($ref)"

  private companion object {
    init {
      // JavaScript sees it as Expo's own SharedRef class.
      SharedObjectRegistry.register("SharedRef", RexcSharedRef::class.java, reportsMemoryPressure = false)
    }
  }
}

/**
 * A platform object's handle in the binary buffer, where it crosses as a closure's argument or result or as an
 * event's payload: a JNI global reference, as an `i64`. Arguments and payloads are lent, results are given:
 *
 * - [lend] makes a global reference that is valid until the call or emit that carries it returns; the caller takes
 *   a [mark] before encoding and [releaseTo] it after the native call, and Rust takes its own reference if it keeps
 *   the object.
 * - [take] adopts a global reference Rust gave as a closure's result.
 */
@CalledFromNative(by = "rexc/RexcCore.cpp")
internal object RexcRefs {
  init {
    RexcNatives.ensureLoaded()
  }

  /** The handles this thread has lent and not yet released, innermost call last. */
  private class Lent {
    var handles = LongArray(4)
    var size = 0
  }

  private val lent = ThreadLocal.withInitial(::Lent)

  /** Where this thread's lent handles end now: what [releaseTo] returns to after the call. */
  fun mark(): Int = lent.get().size

  /** A handle to [value] for Rust, valid until the call that carries it returns. */
  fun lend(value: Any): Long {
    val handle = nativeRefLend(value)
    val list = lent.get()
    if (list.size == list.handles.size) {
      list.handles = list.handles.copyOf(list.size * 2)
    }
    list.handles[list.size++] = handle
    return handle
  }

  /** Deletes the handles lent since [mark] (a call's, once it has returned). */
  fun releaseTo(mark: Int) {
    val list = lent.get()
    while (list.size > mark) {
      nativeRefRelease(list.handles[--list.size])
    }
  }

  /** The object behind a handle Rust gave; the handle is deleted. */
  fun take(handle: Long): Any = checkNotNull(nativeRefTake(handle)) { "Rust gave a SharedRef handle to a collected object" }

  @FastNative @JvmStatic external fun nativeRefLend(value: Any): Long

  @FastNative @JvmStatic external fun nativeRefRelease(handle: Long)

  @FastNative @JvmStatic external fun nativeRefTake(handle: Long): Any?
}
