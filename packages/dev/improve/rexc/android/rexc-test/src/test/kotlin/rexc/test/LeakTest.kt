package rexc.test

import dev.improve.rexc.RexcClosureCalls
import dev.improve.rexc.RexcHost
import io.github.expo.modules.v2.Module
import io.github.expo.modules.v2.args.Trampoline
import java.lang.management.ManagementFactory
import java.nio.ByteBuffer
import javax.management.ObjectName
import kotlin.concurrent.thread
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * Nothing piles up: each scenario runs many times, and what is alive afterwards is counted, never guessed from the
 * heap's size. The counts are the JVM's global references (each keeps an object, such as a 16 MB buffer, for good),
 * the async closure calls still waiting on either side, and the test kit's own Rust allocations.
 */
class LeakTest {
  private lateinit var host: RexcHost
  private val module get() = host.instance("RexcTest") as RexcTestModule
  private val buffers get() = host.instance("RexcBuffers") as BufferModule

  @BeforeTest
  fun start() {
    host = RexcHost.start(RexcTestApp.modules)
  }

  @AfterTest
  fun stop() {
    module.whenObserved = null
    module.whenUnobserved = null
    module.whenBlocked = null
    host.close()
  }

  private data class Counts(val globalReferences: Int, val allocations: Long)

  private fun counts() = Counts(globalReferences(), RustKit.liveAllocations())

  /** The JVM's own count of its JNI global references, which a thread dump ends with. */
  private fun globalReferences(): Int {
    val dump = ManagementFactory.getPlatformMBeanServer().invoke(
      ObjectName("com.sun.management:type=DiagnosticCommand"), "threadPrint",
      arrayOf<Any>(emptyArray<String>()), arrayOf("[Ljava.lang.String;"),
    ) as String
    return checkNotNull(Regex("JNI global refs: (\\d+)").find(dump)) { dump }.groupValues[1].toInt()
  }

  /**
   * Runs [block] [times] times after a few runs that fill what is kept for the whole process (bound members, cached
   * classes, each thread's scratch), and checks that nothing more is alive than before. The collector frees what only
   * a collected object held, so it gets some time. [settleMs] is how long what a run started may stay after it, such as
   * a sleeping thread that wakes a call which is gone.
   */
  private fun assertNothingPilesUp(what: String, times: Int = 50, settleMs: Long = 0, block: () -> Unit) {
    repeat(3) { block() }
    Thread.sleep(settleMs)
    var before = collected { true }
    val more = collected { false } // What the warm-up left to the collector is gone after this.
    before = Counts(minOf(before.globalReferences, more.globalReferences), minOf(before.allocations, more.allocations))
    repeat(times) { block() }
    Thread.sleep(settleMs)
    val after = collected { it.globalReferences <= before.globalReferences && it.allocations <= before.allocations }
    println("REXC-LEAKS $what: $before -> $after after $times")
    assertEquals(0, maxOf(0, after.globalReferences - before.globalReferences), "global references that $times runs of '$what' left")
    assertEquals(0L, maxOf(0L, after.allocations - before.allocations), "Rust allocations that $times runs of '$what' left")
  }

  /** The counts once they satisfy [enough], or after ten collections. */
  private fun collected(enough: (Counts) -> Boolean): Counts {
    var counts = counts()
    repeat(10) {
      System.gc()
      Thread.sleep(20)
      counts = counts()
      if (enough(counts)) return counts
    }
    return counts
  }

  /** The lowest of some counts: the JVM itself takes a global reference for a moment now and then. */
  private fun settledReferences(): Int = (1..10).minOf {
    System.gc()
    Thread.sleep(20)
    globalReferences()
  }

  private fun scenario(name: String): String = RustKit.leakScenario(host, name, 1)

  @Test
  fun `every kind of call and value lets go of what it took`() {
    val scenarios = mapOf<String, () -> Unit>(
      "sync calls" to { RustKit.sync(host) },
      "closures" to { RustKit.closures(host) },
      "values" to { RustKit.values(host) },
      "changes" to { RustKit.changes(host) },
      "platform objects" to { RustKit.sharedRefs(RexcHost.apiPointer, host.nativePointer) },
      "installed closures" to { RustKit.installed(host) },
      "calls inside calls" to { RustKit.reentrant(host) },
      "events" to {
        val sink = RustKit.subscribe(host)
        RustKit.emit(host, 5)
        RustKit.unsubscribe(sink)
      },
      "a buffer from Kotlin" to { BufferKit.callScoped(host, 4096) },
    )
    scenarios.forEach { (what, block) -> assertNothingPilesUp(what, times = 20, block = block) }
  }

  @Test
  fun `async closures and calls let go of what they took`() {
    // One of its futures sleeps for 5 s on a thread of its own, long after Kotlin cancelled the call.
    assertNothingPilesUp("async closures", times = 10, settleMs = 5_500) { RustKit.asyncClosures(host) }
    assertEquals(0, RexcClosureCalls.pendingCount)
  }

  @Test
  fun `a result over 256 KiB is freed once Rust has read it`() {
    scenario("overflow") // Binds the member.
    // On a thread of its own: it would keep its last large result for as long as it lives.
    val alive = settledReferences()
    val before = java.util.concurrent.atomic.AtomicInteger()
    onThread {
      assertEquals("20000", scenario("overflow"))
      before.set(settledReferences())
      assertNull(Trampoline.takeOverflowResult(), "the thread still holds the Kotlin value of its last large result")
    }
    assertTrue(before.get() <= alive, "a large result left a global reference: $alive, then ${before.get()}")
    assertNothingPilesUp("large results") { scenario("overflow"); scenario("large") }
  }

  @Test
  fun `arguments that can't be written release what the ones before them lent`() {
    buffers.brokenFrames = true
    assertEquals("Err(\"E_BROKEN\")", scenario("refused arguments"))
    assertNothingPilesUp("refused arguments") { scenario("refused arguments") }
  }

  @Test
  fun `buffers inside an argument are lent for the call`() {
    assertEquals("2", scenario("buffer list argument"))
    assertNothingPilesUp("buffer list argument") { scenario("buffer list argument") }
  }

  @Test
  fun `a buffer a closure returns is refused by name and released`() {
    val error = scenario("buffer from a closure")
    assertTrue(error.startsWith("ERR_REXC_BUFFER_POSITION: 'withMadeFrame': "), error)
    assertNothingPilesUp("buffer from a closure") { scenario("buffer from a closure") }
  }

  @Test
  fun `an event whose start hook throws leaves no subscription`() {
    module.whenObserved = { throw RexcTestError("E_HOOK", "no ticks") }
    assertEquals("Err(\"E_HOOK\")", scenario("failed subscribe"))
    assertFalse(module.onTick.isObserved, "a subscription that failed still observes the event")
    assertNothingPilesUp("failed subscribe") { scenario("failed subscribe") }
    // The next one starts the event as the first does.
    module.whenObserved = null
    val starts = module.starts.get()
    assertEquals("Ok(())", scenario("failed subscribe"))
    assertEquals(starts + 1, module.starts.get())
  }

  @Test
  fun `an emit inside a subscriber leaves the outer payload alone`() {
    // The first subscriber emits before it notes the outer payload; the second gets that payload after it.
    repeat(3) {
      assertEquals("2:200000:true 2:200000:true 1:1000:true 1:1000:true", scenario("nested emit"))
    }
  }

  @Test
  fun `a call cancelled while it starts is dropped by both sides`() {
    val handler = RustKit.installNeverHandler(host)
    try {
      val handle = checkNotNull(module.asyncHandler)
      repeat(100) {
        val job = Job()
        module.whenBlocked = { job.cancel() } // Runs inside the Rust closure, before Rust has a future to cancel.
        CoroutineScope(job + Dispatchers.Unconfined).launch(start = CoroutineStart.UNDISPATCHED) { handle(1) }
      }
      module.whenBlocked = null
      assertEquals("futures=0 pending=0", RustKit.neverReport())
      assertEquals(0, RexcClosureCalls.pendingCount)
    } finally {
      RustKit.dropNeverHandler(handler)
    }
  }

  @Test
  fun `a call cancelled while its future is woken is dropped by both sides`() {
    val handler = RustKit.installNeverHandler(host)
    try {
      val handle = checkNotNull(module.asyncHandler)
      repeat(2_000) {
        val job = Job()
        CoroutineScope(job + Dispatchers.Unconfined).launch(start = CoroutineStart.UNDISPATCHED) { handle(1) }
        val waker = thread { RustKit.wakeNever() }
        job.cancel()
        waker.join()
      }
      assertEquals("futures=0 pending=0", RustKit.neverReport())
      assertEquals(0, RexcClosureCalls.pendingCount)
    } finally {
      RustKit.dropNeverHandler(handler)
    }
  }

  @Test
  fun `a call whose result can't be handed over fails instead of waiting for good`() {
    var seen = "nothing"
    // All of the JVM's direct memory, which the result needs.
    val taken = ArrayList<ByteBuffer>()
    val outcome = Thread { seen = scenario("no memory for a result") }.apply { isDaemon = true }
    try {
      try {
        while (true) taken.add(ByteBuffer.allocateDirect(4 shl 20))
      } catch (_: OutOfMemoryError) {
      }
      outcome.start()
      outcome.join(30_000)
      assertEquals("Err(\"error\")", seen)
      assertEquals(0, RexcClosureCalls.pendingCount)
    } finally {
      taken.clear()
    }
  }

  /** Not a module anybody can make. */
  class BrokenModule : Module() {
    init {
      throw RexcTestError("E_MODULE", "no such device")
    }
  }

  @Test
  fun `a host that fails to start or to close cleanly is let go of`() {
    assertNothingPilesUp("hosts which never start") {
      assertFailsWith<Throwable> { RexcHost.start(listOf(BrokenModule::class.java)) }
    }

    val other = RexcHost.start(RexcTestApp.modules)
    val sink = RustKit.subscribe(other)
    val bound = settledReferences()
    (other.instance("RexcTest") as RexcTestModule).whenUnobserved = { throw RexcTestError("E_HOOK", "won't stop") }
    assertFailsWith<RexcTestError> { other.close() }
    val left = settledReferences()
    assertTrue(left < bound, "a host whose event would not stop keeps its global references: $bound, then $left")
    RustKit.unsubscribe(sink) // The host is gone: nothing to tell it, and nothing to crash.
  }

  private fun onThread(block: () -> Unit) {
    var failure: Throwable? = null
    thread { failure = runCatching(block).exceptionOrNull() }.join()
    failure?.let { throw it }
  }
}
