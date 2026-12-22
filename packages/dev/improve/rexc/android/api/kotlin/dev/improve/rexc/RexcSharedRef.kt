package dev.improve.rexc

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
 *   the object. Every caller does, whatever its arguments are: a [RexcBuffer] is lent too, also from inside a list.
 * - [take] adopts a global reference Rust gave as a closure's result.
 */
@CalledFromNative(by = "rexc/RexcCore.cpp")
internal object RexcRefs {
  init {
    RexcNatives.ensureLoaded()
  }

  /** The handles a thread has lent and not yet released, innermost call last. */
  class Lent {
    @JvmField var handles = LongArray(4)
    @JvmField var size = 0

    /** Deletes the handles lent since the size was [mark]. */
    fun releaseTo(mark: Int) {
      while (size > mark) {
        nativeRefRelease(handles[--size])
      }
    }
  }

  private val lent = ThreadLocal.withInitial(::Lent)

  /** This thread's handles, for a caller that keeps them beside the thread's buffer ([RustFunction]). */
  fun ofThread(): Lent = lent.get()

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
  fun releaseTo(mark: Int) = lent.get().releaseTo(mark)

  /** The object behind a handle Rust gave; the handle is deleted. */
  fun take(handle: Long): Any = checkNotNull(nativeRefTake(handle)) { "Rust gave a SharedRef handle to a collected object" }

  @JvmStatic external fun nativeRefLend(value: Any): Long

  @JvmStatic external fun nativeRefRelease(handle: Long)

  @JvmStatic external fun nativeRefTake(handle: Long): Any?
}
