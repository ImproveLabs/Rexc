package dev.improve.rexc

import io.github.expo.kolibri.CalledFromNative
import io.github.expo.kolibri.binary.BinaryBuffer
import io.github.expo.modules.v2.args.Trampoline
import io.github.expo.modules.v2.async.AsyncContext
import io.github.expo.modules.v2.binary.newSharedView
import io.github.expo.modules.v2.events.Event
import io.github.expo.modules.v2.logging.platformLogger
import io.github.expo.modules.v2.types.TypeDescriptor

/**
 * Rust's subscriptions, as ONE observer of each event.
 *
 * There is one listener count per event and it is not kept by either host: it is the observer set of
 * Expo's [Event], on the module instance Rexc owns. Every JavaScript runtime reports its first and
 * last listener into it (`EventSupport.observe`), and Rexc reports Rust's first and last subscription
 * the same way, through [attach]/[detach]. `onStartObserving` runs on the first observer from either
 * host, `onStopObserving` after the last of all of them, and `Event.isObserved` reads the same set.
 *
 * An emit reaches Rust synchronously on the emitting thread - never through a JavaScript thread - with
 * the payload encoded on that thread's binary buffer the way a buffered result is.
 */
internal class RexcEvents(private val host: RexcHost) : AsyncContext(InlineScheduler) {
  private val lock = Any()
  private val subscriptions = HashMap<Event<*>, LongArray>()

  /** Read without the lock on the emit path; replaced, never mutated. */
  @Volatile
  private var snapshot: Map<Event<*>, LongArray> = emptyMap()

  private val owners = HashMap<Long, Event<*>>()

  fun subscribe(event: Event<*>, subscription: Long) {
    synchronized(lock) {
      val ids = subscriptions[event] ?: LongArray(0)
      subscriptions[event] = ids + subscription
      owners[subscription] = event
      snapshot = HashMap(subscriptions)
      if (ids.isEmpty()) {
        // Rust's first subscriber: one more observer in the event's single count.
        try {
          event.attach(this)
        } catch (failure: Throwable) {
          // The module's start hook threw, so Rust gets no subscription: nothing would ever end this one.
          runCatching { unsubscribe(subscription) }.exceptionOrNull()?.let(failure::addSuppressed)
          throw failure
        }
      }
    }
  }

  @CalledFromNative(by = "rexc/RexcCore.cpp")
  fun unsubscribe(subscription: Long) {
    synchronized(lock) {
      val event = owners.remove(subscription) ?: return
      val ids = subscriptions[event]?.filter { it != subscription }?.toLongArray() ?: return
      if (ids.isEmpty()) {
        subscriptions.remove(event)
      } else {
        subscriptions[event] = ids
      }
      snapshot = HashMap(subscriptions)
      if (ids.isEmpty()) {
        // Rust's last subscriber left; the hook runs only if no runtime observes either.
        event.detach(this)
      }
    }
  }

  private class SharedView(val buffer: BinaryBuffer) {
    val capacity: Int = buffer.limit
  }

  private val sharedViews = ThreadLocal.withInitial { SharedView(BinaryBuffer.newSharedView()) }

  override fun deliverEvent(
    event: Event<*>,
    name: String,
    descriptor: TypeDescriptor,
    useBuffer: Boolean,
    payload: Any?,
  ) {
    val ids = snapshot[event] ?: return
    // A platform object in the payload is lent to Rust's handlers until the emit returns (RexcRefs).
    val mark = RexcRefs.mark()
    try {
      val view = sharedViews.get()
      view.buffer.limit = view.capacity
      view.buffer.position = 0
      val length = Trampoline.writeResultTo(view.buffer, payload, descriptor)
      if (length < 0) {
        Trampoline.takeOverflowResult() // Not for Rust: the thread lets go of the value.
        platformLogger.error("emitting '$name' to Rust: the payload does not fit the binary buffer", null)
        return
      }
      RexcNatives.nativeEmit(ids, length)
    } catch (throwable: Throwable) {
      platformLogger.error("emitting '$name' to Rust failed", throwable)
    } finally {
      if (RexcRefs.mark() != mark) {
        RexcRefs.releaseTo(mark)
      }
    }
  }

  fun close() {
    synchronized(lock) {
      val events = subscriptions.keys.toList()
      subscriptions.clear()
      owners.clear()
      snapshot = emptyMap()
      // Every event lets go of this host, also when a module's stop hook throws.
      var failure: Throwable? = null
      events.forEach { event ->
        runCatching { event.detach(this) }.exceptionOrNull()?.let { thrown ->
          failure?.addSuppressed(thrown) ?: run { failure = thrown }
        }
      }
      failure?.let { throw it }
    }
  }
}
