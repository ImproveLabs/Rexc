package dev.improve.rexc

import io.github.expo.kolibri.CalledFromNative
import io.github.expo.modules.v2.args.Trampoline
import io.github.expo.modules.v2.async.AsyncContext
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

  /** Fast path when exactly one event has exactly one Rust subscriber: skips map lookup and LongArray JNI crossing. */
  private class Single(val event: Event<*>, val id: Long)

  @Volatile
  private var single: Single? = null

  private val owners = HashMap<Long, Event<*>>()

  private fun publishSnapshot() {
    single = if (subscriptions.size == 1) {
      val (onlyEvent, onlyIds) = subscriptions.entries.first()
      if (onlyIds.size == 1) Single(onlyEvent, onlyIds[0]) else null
    } else {
      null
    }
    snapshot = if (subscriptions.isEmpty()) emptyMap() else HashMap(subscriptions)
  }

  fun subscribe(event: Event<*>, subscription: Long) {
    synchronized(lock) {
      val ids = subscriptions[event] ?: LongArray(0)
      subscriptions[event] = ids + subscription
      owners[subscription] = event
      publishSnapshot()
      if (ids.isEmpty()) {
        // Rust's first subscriber: one more observer in the event's single count.
        event.attach(this)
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
      publishSnapshot()
      if (ids.isEmpty()) {
        // Rust's last subscriber left; the hook runs only if no runtime observes either.
        event.detach(this)
      }
    }
  }

  override fun deliverEvent(
    event: Event<*>,
    name: String,
    descriptor: TypeDescriptor,
    useBuffer: Boolean,
    payload: Any?,
  ) {
    val fastId: Long
    val ids: LongArray?
    val only = single
    if (only != null && only.event === event) {
      fastId = only.id
      ids = null
    } else {
      val map = snapshot
      if (map.isEmpty()) return
      val found = map[event] ?: return
      if (found.size == 1) {
        fastId = found[0]
        ids = null
      } else {
        fastId = 0L
        ids = found
      }
    }
    // A platform object in the payload is lent to Rust's handlers until the emit returns (RexcRefs).
    val mark = RexcRefs.mark()
    try {
      // Reuse this thread's cached BinaryBuffer view instead of allocating a DirectByteBuffer duplicate per emit.
      val view = RustFunction.view()
      val buffer = view.buffer
      buffer.position = 0
      buffer.limit = view.capacity
      val length = Trampoline.writeResultTo(buffer, payload, descriptor)
      if (length < 0) {
        platformLogger.error("emitting '$name' to Rust: the payload does not fit the binary buffer", null)
        return
      }
      if (ids == null) {
        RexcNatives.nativeEmitSingle(fastId, length)
      } else {
        RexcNatives.nativeEmit(ids, length)
      }
    } catch (throwable: Throwable) {
      platformLogger.error("emitting '$name' to Rust failed", throwable)
    } finally {
      RexcRefs.releaseTo(mark)
    }
  }

  fun close() {
    synchronized(lock) {
      subscriptions.keys.forEach { it.detach(this) }
      subscriptions.clear()
      owners.clear()
      single = null
      snapshot = emptyMap()
    }
  }
}
