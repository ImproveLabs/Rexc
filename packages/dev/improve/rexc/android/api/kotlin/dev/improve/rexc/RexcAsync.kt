package dev.improve.rexc

import io.github.expo.kolibri.CalledFromNative
import io.github.expo.kolibri.binary.BinaryBuffer
import io.github.expo.modules.v2.args.Trampoline
import io.github.expo.modules.v2.async.AsyncContext
import io.github.expo.modules.v2.async.JSScheduler
import io.github.expo.modules.v2.async.PromiseHandle
import io.github.expo.modules.v2.binary.newSharedView
import io.github.expo.modules.v2.errors.ThrowableHelper
import io.github.expo.modules.v2.types.TypeDescriptor
import java.util.concurrent.ConcurrentHashMap

/**
 * Runs every job on the thread that hands it over. Rust has no JavaScript thread to hop to, so a
 * settle or an emit for Rust is delivered where it happens; Rust code moves it on if it wants to.
 */
internal object InlineScheduler : JSScheduler {
  override val isOnJSThread: Boolean get() = true

  override fun post(job: Runnable) = job.run()
}

/**
 * The [AsyncContext] of one Rust calling thread. Expo's `PromiseHandle` settles through it, and it
 * hands the outcome to the Rust future waiting on it instead of to a `jsi::Runtime`.
 *
 * One per thread, because `AsyncContext`'s inline-settle window is per call stack: two threads must
 * never share one.
 */
internal class RexcAsyncContext : AsyncContext(InlineScheduler) {
  override fun resolveOnJSThread(id: Long, value: Any?, type: TypeDescriptor, buffered: Boolean) {
    RexcCalls.resolve(id, value, type)
  }

  override fun rejectOnJSThread(id: Long, code: String, message: String, stack: String?, throwable: Throwable?) {
    RexcCalls.reject(id, code, message, throwable?.rexcFields())
  }
}

/** The async half of Rust calls: handles out, outcomes back, cancellation. */
@CalledFromNative(by = "rexc/RexcCore.cpp")
object RexcCalls {
  private val contexts = ThreadLocal.withInitial { RexcAsyncContext() }
  private val pending = ConcurrentHashMap<Long, PromiseHandle>()

  @JvmStatic
  @CalledFromNative(by = "rexc/RexcCore.cpp")
  fun errorFields(throwable: Throwable): ByteArray? = throwable.rexcFields()

  /** The handle an async trampoline settles, for the Rust call [id]. */
  @JvmStatic
  @CalledFromNative(by = "rexc/RexcCore.cpp")
  fun handle(id: Long): PromiseHandle = contexts.get().createPromise(id).also { pending[id] = it }

  /** Rust dropped the call [id]: cancel its coroutine. Its rejection then finds nobody waiting. */
  @JvmStatic
  @CalledFromNative(by = "rexc/RexcCore.cpp")
  fun cancel(id: Long) {
    pending.remove(id)?.job?.cancel()
  }

  /** The trampoline itself threw before any coroutine started. */
  @JvmStatic
  @CalledFromNative(by = "rexc/RexcCore.cpp")
  fun forget(id: Long) {
    pending.remove(id)
  }

  private class SharedView(val buffer: BinaryBuffer) {
    val capacity: Int = buffer.limit
  }

  private val sharedViews = ThreadLocal.withInitial { SharedView(BinaryBuffer.newSharedView()) }

  internal fun resolve(id: Long, value: Any?, type: TypeDescriptor) {
    pending.remove(id)
    // A platform object or a RexcBuffer in the result is lent (RexcRefs) until nativeComplete returns: Rust decodes the
    // result inside that call, taking references of its own, so nothing given is left for anyone to release.
    val mark = RexcRefs.mark()
    try {
      val view = sharedViews.get()
      view.buffer.limit = view.capacity
      view.buffer.position = 0
      val length = try {
        Trampoline.writeResultTo(view.buffer, value, type)
      } catch (throwable: Throwable) {
        reject(id, ThrowableHelper.codeOf(throwable), ThrowableHelper.messageOf(throwable))
        return
      }
      if (length < 0) {
        Trampoline.takeOverflowResult() // Not for Rust: the thread lets go of the value.
        reject(id, "ERR_REXC_RESULT_TOO_LARGE", "The result does not fit the binary buffer")
        return
      }
      RexcNatives.nativeComplete(id, true, length, null, null, null)
    } finally {
      if (RexcRefs.mark() != mark) {
        RexcRefs.releaseTo(mark)
      }
    }
  }

  internal fun reject(id: Long, code: String, message: String, fields: ByteArray? = null) {
    pending.remove(id)
    RexcNatives.nativeComplete(id, false, 0, code, message, fields)
  }
}
