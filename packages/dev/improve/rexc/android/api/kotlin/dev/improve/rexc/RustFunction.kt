package dev.improve.rexc

import io.github.expo.kolibri.CalledFromNative
import io.github.expo.kolibri.NativeObject
import io.github.expo.kolibri.NativePointer
import io.github.expo.kolibri.binary.BinaryBuffer
import io.github.expo.modules.v2.JavaScriptThrowable
import io.github.expo.modules.v2.args.Trampoline
import io.github.expo.modules.v2.binary.newSharedView
import io.github.expo.modules.v2.converters.BufferedFunction
import io.github.expo.modules.v2.converters.ForeignFunction
import io.github.expo.modules.v2.converters.SlotFunction
import io.github.expo.modules.v2.converters.TypeConverter
import io.github.expo.modules.v2.converters.FunctionSignature
import io.github.expo.modules.v2.async.Promise
import java.nio.BufferOverflowException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong
import kotlin.coroutines.Continuation
import kotlin.coroutines.intrinsics.startCoroutineUninterceptedOrReturn
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.suspendCancellableCoroutine

/** A failure of a call from Kotlin into Rust, such as a dropped or panicking closure, with its [code]. */
class RexcCallException @CalledFromNative(by = "rexc/RexcCore.cpp") constructor(
  override val code: String,
  message: String,
) : JavaScriptThrowable(message)

/**
 * A Rust closure Rust passed to a function-typed parameter (shape code `f`). Expo's
 * `FunctionConverter` asks it for the lambda the parameter declares, so the module receives the same
 * plain `(A) -> R` it receives for a JavaScript function.
 *
 * The lambda calls Rust inline on the thread that invokes it: no thread hop, no latch. Arguments
 * are written to the thread's binary buffer with the parameter's own converters (the format Rust
 * already reads for buffered arguments), and the result is read back with the result's converter.
 *
 * Lifetime: this object holds one reference to the closure; kolibri's cleaner releases it when the
 * object, and so every lambda made from it, is collected. Rust holds another until it drops its
 * `Closure` (revoking: later calls throw `ERR_REXC_CLOSURE_DROPPED`) or detaches it.
 */
class RustFunction @CalledFromNative(by = "rexc/RexcCore.cpp") private constructor(
  pointer: Long,
) : NativeObject(NativePointer(pointer)), ForeignFunction, SlotFunction, BufferedFunction {
  /** Cached non-volatile pointer to avoid a volatile load per closure call. */
  @JvmField internal val ptr: Long = pointer

  /** A primitive `fun interface`'s call: the arguments in slots, straight to Rust; nothing boxed, nothing allocated. */
  override fun callSlots(a0: Long, a1: Long, a2: Long, a3: Long, a4: Long, a5: Long, a6: Long, a7: Long): Long =
    RexcNatives.nativeCallSlots(this, ptr, a0, a1, a2, a3, a4, a5, a6, a7)

  override fun beginBuffered(): BinaryBuffer = view().let { view ->
    view.buffer.limit = view.capacity
    view.buffer.position = 0
    view.mark = view.lent.size
    view.buffer
  }

  override fun invokeBuffered(buffer: BinaryBuffer): Int {
    // Read before the call: Rust may call back into Kotlin, which begins calls of its own on this thread.
    val view = view()
    val mark = view.mark
    try {
      return RexcNatives.nativeCallClosureFast(this, ptr, buffer.position)
    } finally {
      view.lent.releaseTo(mark)
    }
  }

  override fun failBuffered(failure: Throwable): Int {
    val view = view()
    view.lent.releaseTo(view.mark)
    throw failure
  }

  override fun resultBuffer(written: Int): BinaryBuffer = view().buffer.also {
    it.position = 0
    it.limit = written
  }

  override fun invokeBufferedLarge(params: Array<TypeConverter<Any>>, args: Array<Any?>): Int {
    val view = view()
    // The first attempt's mark: what it lent before it overflowed is released with what the last one lends.
    val mark = view.mark
    try {
      var size = 2 * view.capacity
      while (true) {
        val candidate = BinaryBuffer.allocate(size)
        try {
          args.forEachIndexed { index, value -> params[index].writeToBuffer(candidate, value) }
          return RexcNatives.nativeCallClosureBuffer(this, ptr, candidate, candidate.position)
        } catch (_: BufferOverflowException) {
          size *= 2
        }
      }
    } finally {
      view.lent.releaseTo(mark)
    }
  }

  override fun toLambda(signature: FunctionSignature): Function<Any?> {
    check(!(signature.isSuspend && signature.returnsPromise)) {
      "a Rust closure for a suspend lambda that returns a Promise is not supported"
    }
    // The compiler plugin refuses a function type of more than Trampoline.MAX_ARGUMENTS parameters, so every lambda
    // a module can declare has a class below.
    check(signature.arity <= Trampoline.MAX_ARGUMENTS) {
      "a Rust closure takes at most ${Trampoline.MAX_ARGUMENTS} arguments, this lambda takes ${signature.arity}"
    }
    val caller = Caller(this, signature)
    if (signature.isSuspend) {
      return when (signature.arity) {
        0 -> SuspendLambda0(caller)
        1 -> SuspendLambda1(caller)
        2 -> SuspendLambda2(caller)
        3 -> SuspendLambda3(caller)
        4 -> SuspendLambda4(caller)
        5 -> SuspendLambda5(caller)
        6 -> SuspendLambda6(caller)
        7 -> SuspendLambda7(caller)
        else -> SuspendLambda8(caller)
      }
    }
    if (signature.returnsPromise) {
      return when (signature.arity) {
        0 -> PromiseLambda0(caller)
        1 -> PromiseLambda1(caller)
        2 -> PromiseLambda2(caller)
        3 -> PromiseLambda3(caller)
        4 -> PromiseLambda4(caller)
        5 -> PromiseLambda5(caller)
        6 -> PromiseLambda6(caller)
        7 -> PromiseLambda7(caller)
        else -> PromiseLambda8(caller)
      }
    }
    return when (signature.arity) {
      0 -> Lambda0(caller)
      1 -> Lambda1(caller)
      2 -> Lambda2(caller)
      3 -> Lambda3(caller)
      4 -> Lambda4(caller)
      5 -> Lambda5(caller)
      6 -> Lambda6(caller)
      7 -> Lambda7(caller)
      else -> Lambda8(caller)
    }
  }

  internal class Caller(internal val function: RustFunction, private val signature: FunctionSignature) {
    private val params = signature.params
    private val returns = signature.returns

    /** Where this thread's lent handles ([RexcRefs]) end before the arguments are written. */
    fun mark(): Int = view().lent.size

    /** Deletes the handles this call lent, once Rust has returned. */
    fun release(mark: Int) = view().lent.releaseTo(mark)

    /** The thread's buffer from position 0, for the arguments. */
    fun begin(): BinaryBuffer = view().let { view ->
      view.buffer.limit = view.capacity
      view.buffer.position = 0
      view.buffer
    }

    fun arg(buffer: BinaryBuffer, index: Int, value: Any?) = params[index].writeToBuffer(buffer, value)

    fun finish(buffer: BinaryBuffer): Any? =
      readResult(RexcNatives.nativeCallClosureFast(function, function.ptr, buffer.position))

    /**
     * Arguments that do not fit the thread's buffer (256 KiB): encoded again into a direct buffer
     * that holds them, which Rust reads in place. The result still comes back on the thread's buffer.
     */
    fun callLarge(args: Array<Any?>): Any? {
      val buffer = encodeLarge(args)
      return readResult(RexcNatives.nativeCallClosureBuffer(function, function.ptr, buffer, buffer.position))
    }

    private fun encodeLarge(args: Array<Any?>): BinaryBuffer {
      var size = 2 * view().capacity
      while (true) {
        val buffer = BinaryBuffer.allocate(size)
        try {
          args.forEachIndexed { index, value -> params[index].writeToBuffer(buffer, value) }
          return buffer
        } catch (_: BufferOverflowException) {
          size *= 2
        }
      }
    }

    /** The result of a call that returned [written] bytes on the thread's buffer. */
    fun readResult(written: Int): Any? {
      if (signature.returnsUnit) {
        return Unit
      }
      val result = view().buffer
      result.position = 0
      result.limit = written
      return returns.readFromBuffer(result)
    }

    internal fun readSettled(buffer: BinaryBuffer): Any? {
      if (signature.returnsUnit) {
        return Unit
      }
      buffer.position = 0
      return returns.readFromBuffer(buffer)
    }

    /**
     * Starts the async Rust closure for the call [id] with [args]. Returns the result's length on
     * the thread's buffer when the future was ready at its first poll, or [PENDING]: then Rust
     * settles [id] later through [RexcClosureCalls.settle], on whichever thread wakes the future.
     * Rust decodes the arguments before it returns, so what they lent is released here either way.
     */
    fun start(args: Array<Any?>, id: Long): Int {
      val mark = mark()
      try {
        val buffer = begin()
        try {
          args.forEachIndexed { index, value -> params[index].writeToBuffer(buffer, value) }
        } catch (_: BufferOverflowException) {
          val large = encodeLarge(args)
          return RexcNatives.nativeStartClosure(function, function.ptr, large, large.position, id)
        }
        return RexcNatives.nativeStartClosure(function, function.ptr, null, buffer.position, id)
      } finally {
        release(mark)
      }
    }

    /** `suspend (A) -> R`: suspends until the Rust future settles; cancelling the coroutine drops the future. */
    suspend fun await(args: Array<Any?>): Any? = suspendCancellableCoroutine { continuation ->
      val id = RexcClosureCalls.register(this, continuation, null)
      continuation.invokeOnCancellation { RexcClosureCalls.cancel(id) }
      if (!continuation.isActive) {
        RexcClosureCalls.forget(id)
        return@suspendCancellableCoroutine
      }
      val written = try {
        start(args, id)
      } catch (throwable: Throwable) {
        RexcClosureCalls.fail(id, throwable)
        return@suspendCancellableCoroutine
      }
      if (written != PENDING) {
        RexcClosureCalls.ready(id, written)
      } else if (!continuation.isActive) {
        // Cancelled before Rust had the call: that cancel found nothing to end, and no other comes.
        RexcClosureCalls.cancel(id)
      }
    }

    /** `(A) -> Promise<R>`: a promise that settles when the Rust future does. */
    fun promise(args: Array<Any?>): Promise<Any?> {
      val promise = Promise<Any?>()
      val id = RexcClosureCalls.register(this, null, promise)
      val written = try {
        start(args, id)
      } catch (throwable: Throwable) {
        RexcClosureCalls.fail(id, throwable)
        return promise
      }
      if (written != PENDING) {
        RexcClosureCalls.ready(id, written)
      }
      return promise
    }

    fun suspending(args: Array<Any?>, continuation: Continuation<Any?>): Any? {
      val block: suspend () -> Any? = { await(args) }
      return block.startCoroutineUninterceptedOrReturn(continuation)
    }

    /**
     * A sync call with [args] in an array: the path of the wider lambdas (5 to 8 arguments), which allocate the
     * array; the narrower ones write their parameters directly.
     */
    fun call(args: Array<Any?>): Any? {
      val mark = mark()
      try {
        val buffer = begin()
        try {
          args.forEachIndexed { index, value -> arg(buffer, index, value) }
        } catch (_: BufferOverflowException) {
          return callLarge(args)
        }
        return finish(buffer)
      } finally {
        release(mark)
      }
    }
  }

  internal class Lambda0(private val caller: Caller) : Function0<Any?> {
    override fun invoke(): Any? = caller.finish(caller.begin())
  }

  internal class Lambda1(private val caller: Caller) : Function1<Any?, Any?> {
    override fun invoke(p1: Any?): Any? {
      val mark = caller.mark()
      try {
        val buffer = caller.begin()
        try {
          caller.arg(buffer, 0, p1)
        } catch (_: BufferOverflowException) {
          return caller.callLarge(arrayOf(p1))
        }
        return caller.finish(buffer)
      } finally {
        caller.release(mark)
      }
    }
  }

  internal class Lambda2(private val caller: Caller) : Function2<Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?): Any? {
      val mark = caller.mark()
      try {
        val buffer = caller.begin()
        try {
          caller.arg(buffer, 0, p1)
          caller.arg(buffer, 1, p2)
        } catch (_: BufferOverflowException) {
          return caller.callLarge(arrayOf(p1, p2))
        }
        return caller.finish(buffer)
      } finally {
        caller.release(mark)
      }
    }
  }

  internal class Lambda3(private val caller: Caller) : Function3<Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?): Any? {
      val mark = caller.mark()
      try {
        val buffer = caller.begin()
        try {
          caller.arg(buffer, 0, p1)
          caller.arg(buffer, 1, p2)
          caller.arg(buffer, 2, p3)
        } catch (_: BufferOverflowException) {
          return caller.callLarge(arrayOf(p1, p2, p3))
        }
        return caller.finish(buffer)
      } finally {
        caller.release(mark)
      }
    }
  }

  internal class Lambda4(private val caller: Caller) : Function4<Any?, Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?): Any? {
      val mark = caller.mark()
      try {
        val buffer = caller.begin()
        try {
          caller.arg(buffer, 0, p1)
          caller.arg(buffer, 1, p2)
          caller.arg(buffer, 2, p3)
          caller.arg(buffer, 3, p4)
        } catch (_: BufferOverflowException) {
          return caller.callLarge(arrayOf(p1, p2, p3, p4))
        }
        return caller.finish(buffer)
      } finally {
        caller.release(mark)
      }
    }
  }

  // `suspend (A...) -> R`: the compiled form of a suspend lambda takes the continuation last.
  internal class SuspendLambda0(private val caller: Caller) : Function1<Continuation<Any?>, Any?> {
    override fun invoke(c: Continuation<Any?>): Any? = caller.suspending(arrayOf(), c)
  }

  internal class SuspendLambda1(private val caller: Caller) : Function2<Any?, Continuation<Any?>, Any?> {
    override fun invoke(p1: Any?, c: Continuation<Any?>): Any? = caller.suspending(arrayOf(p1), c)
  }

  internal class SuspendLambda2(private val caller: Caller) : Function3<Any?, Any?, Continuation<Any?>, Any?> {
    override fun invoke(p1: Any?, p2: Any?, c: Continuation<Any?>): Any? = caller.suspending(arrayOf(p1, p2), c)
  }

  internal class SuspendLambda3(private val caller: Caller) : Function4<Any?, Any?, Any?, Continuation<Any?>, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, c: Continuation<Any?>): Any? =
      caller.suspending(arrayOf(p1, p2, p3), c)
  }

  internal class SuspendLambda4(private val caller: Caller) : Function5<Any?, Any?, Any?, Any?, Continuation<Any?>, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?, c: Continuation<Any?>): Any? =
      caller.suspending(arrayOf(p1, p2, p3, p4), c)
  }

  internal class PromiseLambda0(private val caller: Caller) : Function0<Any?> {
    override fun invoke(): Any? = caller.promise(arrayOf())
  }

  internal class PromiseLambda1(private val caller: Caller) : Function1<Any?, Any?> {
    override fun invoke(p1: Any?): Any? = caller.promise(arrayOf(p1))
  }

  internal class PromiseLambda2(private val caller: Caller) : Function2<Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?): Any? = caller.promise(arrayOf(p1, p2))
  }

  internal class PromiseLambda3(private val caller: Caller) : Function3<Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?): Any? = caller.promise(arrayOf(p1, p2, p3))
  }

  internal class PromiseLambda4(private val caller: Caller) : Function4<Any?, Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?): Any? = caller.promise(arrayOf(p1, p2, p3, p4))
  }

  // 5 to 8 arguments, up to Trampoline.MAX_ARGUMENTS: the compiler plugin refuses a wider function type.
  internal class Lambda5(private val caller: Caller) : Function5<Any?, Any?, Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?): Any? =
      caller.call(arrayOf(p1, p2, p3, p4, p5))
  }

  internal class Lambda6(private val caller: Caller) : Function6<Any?, Any?, Any?, Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?, p6: Any?): Any? =
      caller.call(arrayOf(p1, p2, p3, p4, p5, p6))
  }

  internal class Lambda7(private val caller: Caller) : Function7<Any?, Any?, Any?, Any?, Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?, p6: Any?, p7: Any?): Any? =
      caller.call(arrayOf(p1, p2, p3, p4, p5, p6, p7))
  }

  internal class Lambda8(private val caller: Caller) :
    Function8<Any?, Any?, Any?, Any?, Any?, Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?, p6: Any?, p7: Any?, p8: Any?): Any? =
      caller.call(arrayOf(p1, p2, p3, p4, p5, p6, p7, p8))
  }

  internal class SuspendLambda5(private val caller: Caller) :
    Function6<Any?, Any?, Any?, Any?, Any?, Continuation<Any?>, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?, c: Continuation<Any?>): Any? =
      caller.suspending(arrayOf(p1, p2, p3, p4, p5), c)
  }

  internal class SuspendLambda6(private val caller: Caller) :
    Function7<Any?, Any?, Any?, Any?, Any?, Any?, Continuation<Any?>, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?, p6: Any?, c: Continuation<Any?>): Any? =
      caller.suspending(arrayOf(p1, p2, p3, p4, p5, p6), c)
  }

  internal class SuspendLambda7(private val caller: Caller) :
    Function8<Any?, Any?, Any?, Any?, Any?, Any?, Any?, Continuation<Any?>, Any?> {
    override fun invoke(
      p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?, p6: Any?, p7: Any?, c: Continuation<Any?>,
    ): Any? = caller.suspending(arrayOf(p1, p2, p3, p4, p5, p6, p7), c)
  }

  internal class SuspendLambda8(private val caller: Caller) :
    Function9<Any?, Any?, Any?, Any?, Any?, Any?, Any?, Any?, Continuation<Any?>, Any?> {
    override fun invoke(
      p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?, p6: Any?, p7: Any?, p8: Any?, c: Continuation<Any?>,
    ): Any? = caller.suspending(arrayOf(p1, p2, p3, p4, p5, p6, p7, p8), c)
  }

  internal class PromiseLambda5(private val caller: Caller) : Function5<Any?, Any?, Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?): Any? =
      caller.promise(arrayOf(p1, p2, p3, p4, p5))
  }

  internal class PromiseLambda6(private val caller: Caller) : Function6<Any?, Any?, Any?, Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?, p6: Any?): Any? =
      caller.promise(arrayOf(p1, p2, p3, p4, p5, p6))
  }

  internal class PromiseLambda7(private val caller: Caller) :
    Function7<Any?, Any?, Any?, Any?, Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?, p6: Any?, p7: Any?): Any? =
      caller.promise(arrayOf(p1, p2, p3, p4, p5, p6, p7))
  }

  internal class PromiseLambda8(private val caller: Caller) :
    Function8<Any?, Any?, Any?, Any?, Any?, Any?, Any?, Any?, Any?> {
    override fun invoke(p1: Any?, p2: Any?, p3: Any?, p4: Any?, p5: Any?, p6: Any?, p7: Any?, p8: Any?): Any? =
      caller.promise(arrayOf(p1, p2, p3, p4, p5, p6, p7, p8))
  }

  internal companion object {
    /** What [RexcNatives.nativeStartClosure] returns while the Rust future is still pending. */
    const val PENDING = -2

    /**
     * One view of each thread's buffer, kept: a fresh view per call would allocate. Beside it, the handles the thread
     * has lent, so that every call can release its own without looking them up or knowing what its arguments are.
     */
    class View(val thread: Thread, val buffer: BinaryBuffer) {
      val capacity: Int = buffer.limit

      @JvmField val lent: RexcRefs.Lent = RexcRefs.ofThread()

      /** Where [lent] ended at the last [beginBuffered], for the call that follows it. */
      @JvmField var mark = 0
    }

    private val views = ThreadLocal<View>()

    @Volatile
    private var last: View? = null

    fun view(): View {
      val thread = Thread.currentThread()
      val cached = last
      if (cached != null && cached.thread === thread) {
        return cached
      }
      val view = views.get() ?: View(thread, BinaryBuffer.newSharedView()).also(views::set)
      last = view
      return view
    }
  }
}

/**
 * Calls of async Rust closures (`suspend (A) -> R`, `(A) -> Promise<R>`) still waiting for their
 * future. Exactly one of these ends a call: [ready] (the future was ready at its first poll),
 * [settle] (Rust settled it later, or ended it for [cancel]), [fail] (starting it threw) or [forget]
 * (it was cancelled before it started). A cancelled call stays here until Rust has settled it: a
 * result already on its way then still finds its converter, which takes over what the result gives.
 */
@CalledFromNative(by = "rexc/RexcCore.cpp")
object RexcClosureCalls {
  internal class Waiter(
    val caller: RustFunction.Caller,
    val continuation: CancellableContinuation<Any?>?,
    val promise: Promise<Any?>?,
  ) {
    fun succeed(value: Any?) {
      continuation?.resume(value)
      promise?.resolve(value)
    }

    fun fail(throwable: Throwable) {
      continuation?.resumeWithException(throwable)
      promise?.reject(throwable)
    }
  }

  private val ids = AtomicLong()
  private val waiting = ConcurrentHashMap<Long, Waiter>()

  /** Calls still waiting: for tests. */
  val pendingCount: Int get() = waiting.size

  internal fun register(caller: RustFunction.Caller, continuation: CancellableContinuation<Any?>?, promise: Promise<Any?>?): Long {
    val id = ids.incrementAndGet()
    waiting[id] = Waiter(caller, continuation, promise)
    return id
  }

  internal fun ready(id: Long, written: Int) {
    val waiter = waiting.remove(id) ?: return
    val value = try {
      waiter.caller.readResult(written)
    } catch (throwable: Throwable) {
      waiter.fail(throwable)
      return
    }
    waiter.succeed(value)
  }

  internal fun fail(id: Long, throwable: Throwable) {
    waiting.remove(id)?.fail(throwable)
  }

  /** The coroutine was cancelled before its call started. */
  internal fun forget(id: Long) {
    waiting.remove(id)
  }

  /** The coroutine was cancelled: Rust drops the future and settles the call, unless it is doing so already. */
  internal fun cancel(id: Long) {
    val waiter = waiting[id] ?: return
    val function = waiter.caller.function
    RexcNatives.nativeCancelClosureFast(function, function.ptr, id)
  }

  /** A buffer for a settled result of [length] bytes, which the core fills before [settle]. */
  @JvmStatic
  @CalledFromNative(by = "rexc/RexcCore.cpp")
  @JvmName("buffer")
  fun buffer(length: Int): BinaryBuffer = BinaryBuffer.allocate(maxOf(length, 1))

  /**
   * Rust settled the call [id]: with the result encoded in [result], or with [code] and [message].
   * `ERR_REXC_CANCELLED` (Rust gave up on the call) cancels the waiting coroutine, or rejects the
   * promise with a `CancellationException`.
   */
  @JvmStatic
  @CalledFromNative(by = "rexc/RexcCore.cpp")
  @JvmName("settle")
  fun settle(id: Long, result: BinaryBuffer?, code: String?, message: String?) {
    val waiter = waiting.remove(id) ?: return
    if (result == null) {
      val failure = if (code == "ERR_REXC_CANCELLED") {
        kotlinx.coroutines.CancellationException(message ?: "the Rust future was cancelled")
      } else {
        RexcCallException(code ?: "ERR_REXC_CLOSURE", message ?: "the Rust future failed")
      }
      waiter.fail(failure)
      return
    }
    val value = try {
      waiter.caller.readSettled(result)
    } catch (throwable: Throwable) {
      waiter.fail(throwable)
      return
    }
    waiter.succeed(value)
  }
}
