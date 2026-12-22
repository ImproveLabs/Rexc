package rexc.test

import java.lang.reflect.Method
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import dev.improve.rexc.RexcBuffer
import dev.improve.rexc.RexcBufferException
import dev.improve.rexc.RexcHost
import rexc.test.buffers.FrameView

/**
 * Rexc buffers: one region Kotlin and Rust both read and write every frame, handed over once, with no
 * copy and no allocation per frame; the call-scoped path; lifetime, threads and layout drift. Runs on
 * the JVM (rexc-test) and on ART (rexc-device).
 */
class BufferTest {
  private val host by lazy { RexcHost.start(RexcTestApp.modules) }

  @Test
  fun `the Rust-driven frame loop checks every frame and allocates nothing on either side`() {
    BufferModule.counter = Allocations.counter()
    try {
      BufferKit.frameLoop(host, 20_000) // warm up both sides (the JIT included)
      // Three measured runs: a JIT event (a deoptimisation re-materialising an eliminated object)
      // can land in any one; per-frame allocation would show in all three, 10,000 times over.
      val runs = List(3) { BufferKit.frameLoop(host, FRAMES) }
      val report = runs.minBy { it.int("kotlin_bytes") }
      println("REXC-BUFFERS frame loop: $report; Kotlin bytes per run ${runs.map { it.int("kotlin_bytes") }}")
      runs.forEach { assertEquals(0, it.int("errors"), it.toString()); assertEquals(0, it.int("rust_allocations")) }
      runs.forEach { assertTrue(it.int("kotlin_bytes") < FRAMES / 4, it.toString()) }
      // Each timed run is checked frame by frame, plus the frame computed just before timing began.
      assertEquals(FRAMES + 1, report.int("checked"), report.toString())
      assertEquals(0, report.int("kotlin_bytes"), "Kotlin bytes allocated by $FRAMES frames in the best of three runs")
    } finally {
      BufferModule.counter = null
      Allocations.stopCounter()
    }
  }

  @Test
  fun `the Kotlin-driven frame loop - one plain JNI call per frame - allocates nothing on either side`() {
    val view = FrameView.allocate()
    val handle = BufferKit.bind(host, view.buffer)
    assertTrue(handle != 0L)
    try {
      fun run(from: Int, frames: Int): Int {
        var errors = 0
        for (tick in from until from + frames) {
          FrameInput.write(view, tick)
          view.seq = tick
          BufferKit.step(handle)
          if (FrameInput.problem(view, tick) != null) errors++
        }
        return errors
      }
      run(1, 20_000)
      BufferKit.countAllocations(true)
      val runs = List(3) { i -> Allocations.measure { run(20_001 + i * FRAMES, FRAMES) } }
      val rustAllocations = BufferKit.countAllocations(false)
      println("REXC-BUFFERS kotlin-driven: errors ${runs.map { it.first }}, Kotlin bytes ${runs.map { it.second }}, Rust allocations $rustAllocations over $FRAMES frames each")
      runs.forEach { assertEquals(0, it.first) }
      assertEquals(0L, rustAllocations)
      runs.forEach { assertTrue(it.second < FRAMES / 4, runs.toString()) }
      assertEquals(0L, runs.minOf { it.second })
    } finally {
      BufferKit.unbind(handle)
    }
  }

  @Test
  fun `the Kotlin-driven frame loop through a snapshot - one load and one commit per frame - allocates nothing`() {
    val view = FrameView.allocate()
    val snap = view.snapshot(check = true)
    val handle = BufferKit.bind(host, view.buffer)
    try {
      fun run(from: Int, frames: Int): Int {
        var errors = 0
        for (tick in from until from + frames) {
          FrameInput.write(snap, tick)
          snap.commit()
          view.seq = tick
          BufferKit.step(handle)
          snap.load()
          if (FrameInput.problem(snap, tick) != null) errors++
        }
        return errors
      }
      snap.load()
      run(1, 20_000)
      BufferKit.countAllocations(true)
      val runs = List(3) { i -> Allocations.measure { run(20_001 + i * FRAMES, FRAMES) } }
      val rustAllocations = BufferKit.countAllocations(false)
      println("REXC-BUFFERS snapshot-driven: errors ${runs.map { it.first }}, Kotlin bytes ${runs.map { it.second }}, Rust allocations $rustAllocations over $FRAMES frames each")
      runs.forEach { assertEquals(0, it.first) }
      assertEquals(0L, rustAllocations)
      runs.forEach { assertTrue(it.second < FRAMES / 4, runs.toString()) }
      assertEquals(0L, runs.minOf { it.second })
    } finally {
      BufferKit.unbind(handle)
    }
  }

  @Test
  fun `a snapshot checks the phase rule at commit and names the field`() {
    fun code(block: () -> Unit): String = try { block(); "ok" } catch (e: dev.improve.rexc.RexcBufferException) { "${e.code}: ${e.message}" }
    val view = FrameView.allocate()
    val handle = BufferKit.bind(host, view.buffer)
    try {
      // Written through a snapshot, read through the view; out fields are never copied back.
      val snap = view.snapshot(check = true)
      assertTrue(code { snap.commit() }.startsWith("ERR_REXC_PHASE: commit() without load()"))
      snap.load()
      snap.wrist.limit = 4.5f
      snap.gesture.input = 77
      snap.commit()
      assertEquals(4.5f, view.wrist.limit)
      assertEquals(77, view.gesture.input)

      // Rust runs while a snapshot is open: commit refuses (what Kotlin read is stale).
      snap.load()
      view.seq = 1
      BufferKit.step(handle)
      val stale = code { snap.commit() }
      println("REXC-BUFFERS phase: $stale")
      assertTrue(stale.startsWith("ERR_REXC_PHASE: layout Frame: Rust wrote out field 'gesture.result' while this snapshot was open"), stale)

      // Two snapshots of one buffer: the second commit would lose the first's update.
      val a = view.snapshot(check = true).load()
      val b = view.snapshot(check = true).load()
      b.wrist.limit = 1f
      b.commit()
      a.wrist.limit = 2f
      val lost = code { a.commit() }
      assertTrue(lost.startsWith("ERR_REXC_PHASE: another snapshot committed"), lost)

      // Kotlin writes an out field through a nested snapshot: refused, since commit would drop it.
      val c = view.snapshot(check = true).load()
      c.wrist.result.tx = 9f
      val outWrite = code { c.commit() }
      assertTrue(outWrite.startsWith("ERR_REXC_PHASE: layout Frame: Kotlin wrote out field 'wrist.result.tx'"), outWrite)

      // Unchecked snapshots skip all of this; the out field is still never copied back.
      val d = view.snapshot(check = false).load()
      view.seq = 2
      BufferKit.step(handle)
      d.wrist.limit = 3f
      d.wrist.result.tx = -1f
      assertEquals("ok", code { d.commit() })
      assertEquals(3f, view.wrist.limit)
      assertTrue(view.wrist.result.tx != -1f)

      // A closed buffer: no load, no commit.
      val e = view.snapshot(check = true).load()
      view.buffer.close()
      assertTrue(code { e.commit() }.startsWith("ERR_REXC_BUFFER_CLOSED"))
      assertTrue(code { e.load() }.startsWith("ERR_REXC_BUFFER_CLOSED"))
    } finally {
      BufferKit.unbind(handle)
    }
  }

  @Test
  fun `no-call mode - a Rust thread answers each frame through the seq and ack words`() {
    if (!Allocations.hasVarHandles) {
      println("REXC-BUFFERS no-call: skipped (Acquire/Release needs API 33)")
      return
    }
    val view = FrameView.allocate()
    val responder = BufferKit.startResponder(host, view.buffer)
    assertTrue(responder != 0L)
    fun run(from: Int, frames: Int): Int {
      var errors = 0
      for (tick in from until from + frames) {
        FrameInput.write(view, tick)
        view.setSeqRelease(tick)
        while (view.ackAcquire() != tick) Thread.onSpinWait()
        if (FrameInput.problem(view, tick) != null) errors++
      }
      return errors
    }
    try {
      run(1, 20_000)
      // Three measured runs, as for the frame loop: one-off JIT events aside, every run must be zero.
      val runs = List(3) { i -> Allocations.measure { run(20_001 + i * FRAMES, FRAMES) } }
      println("REXC-BUFFERS no-call: errors ${runs.map { it.first }}, Kotlin bytes ${runs.map { it.second }} over $FRAMES frames each")
      runs.forEach { assertEquals(0, it.first) }
      runs.forEach { assertTrue(it.second < FRAMES / 4, runs.toString()) }
      assertEquals(0L, runs.minOf { it.second })
    } finally {
      assertEquals(3L * FRAMES + 20_000L, BufferKit.stopResponder(responder))
    }
  }

  @Test
  fun `a call-scoped buffer crosses without a copy at 1 MB and 16 MB`() {
    for (len in listOf(1 shl 20, 16 shl 20)) {
      val report = BufferKit.callScoped(host, len)
      println("REXC-BUFFERS call-scoped: $report")
      assertEquals("true", report["same_address_in_kotlin"], report.toString())
      assertEquals("true", report["same_address_returned"], report.toString())
      assertEquals("true", report["kotlin_saw_rust_bytes"], report.toString())
      assertEquals("true", report["rust_sees_kotlin_byte"], report.toString())
    }
  }

  @Test
  fun `closing retires a buffer and memory outlives every holder on either side`() {
    val report = BufferKit.lifetime(host)
    println("REXC-BUFFERS lifetime: $report")
    assertEquals("7", report["early_view_after_close"]) // views made before close keep working
    assertEquals("ERR_REXC_BUFFER_CLOSED", report["view_after_close"])
    assertEquals("ERR_REXC_BUFFER_CLOSED", report["hand_over_after_close"])
    assertEquals("ERR_REXC_BUFFER_CLOSED", report["kotlin_view_after_close"])
    // The async (suspend) path refuses a closed buffer as the sync path does, and still takes an open one.
    assertEquals("ERR_REXC_BUFFER_CLOSED", report["async_hand_over_after_close"])
    assertEquals("3", report["async_hand_over_open"])
    assertEquals("9", report["rust_view_after_kotlin_close"])
    assertEquals("ERR_REXC_BUFFER_CLOSED", report["rust_new_view_after_kotlin_close"])
    assertEquals("ERR_REXC_BUFFER_CLOSED", report["kotlin_hands_closed_buffer"])
    // Kotlin let go while Rust held it: not freed, and Rust's writes still land.
    assertEquals("false", report["collected_while_rust_holds"])
    assertEquals("5", report["rust_value_after_kotlin_forgot"])
    assertEquals("false", report["collected_while_a_clone_holds"])
    assertEquals("true", report["collected_after_rust_let_go"])
    // A buffer result Rust never read does not keep the memory alive.
    assertEquals("true", report["collected_after_unread_result"])
    // A suspend member's buffer result is held like a non-suspend one, awaited or not, and a closed one refused.
    assertEquals("seq=11 collected_while_held=false", report["async_result"])
    assertEquals("true", report["async_result_collected_after_drop"])
    assertEquals("true", report["async_result_unawaited_collected"])
    assertEquals("ERR_REXC_BUFFER_CLOSED", report["async_result_closed"])
    // Lent to a Rust closure: nothing holds it once the call is over, unless Rust kept a reference of its own.
    val size = rexc.test.buffers.FrameView.BYTES
    assertEquals("${size + 1}", report["closure_argument"])
    assertEquals("true", report["closure_argument_collected"])
    assertEquals("${2 * size}", report["closure_list"])
    assertEquals("true", report["closure_list_collected"])
    assertEquals("$size", report["async_closure_argument"])
    assertEquals("true", report["async_closure_argument_collected"])
    assertEquals("true", report["closure_argument_kept"])
    assertEquals("true", report["closure_argument_collected_after_drop"])
  }

  @Test
  fun `a Kotlin view of a closed buffer is an error`() {
    val buffer = RexcBuffer.allocate(FrameView.BYTES)
    buffer.close()
    val error = runCatching { FrameView(buffer) }.exceptionOrNull() as RexcBufferException
    assertEquals("ERR_REXC_BUFFER_CLOSED", error.code)
  }

  @Test
  fun `layout drift fails at bind time on either side and names the field`() {
    val report = BufferKit.drift(host)
    println("REXC-BUFFERS drift: $report")
    assertTrue(report["kotlin_stale_after_rust"]!!.startsWith("ERR_REXC_LAYOUT_DRIFT"), report.toString())
    assertTrue("field 'time' is i64 at 8 in this view but u64 at 8" in report["kotlin_stale_after_rust"]!!, report.toString())
    assertEquals("ok", report["kotlin_stale_first"])
    assertTrue(report["rust_after_stale"]!!.startsWith("ERR_REXC_LAYOUT_DRIFT"), report.toString())
    assertTrue("field 'time' is u64 at 8 in Rust but i64 at 8 on the Kotlin side" in report["rust_after_stale"]!!, report.toString())
    assertEquals("ok", report["kotlin_current_first"])
    assertEquals("ok", report["rust_after_current"])
    assertEquals("ERR_REXC_BUFFER_TOO_SMALL", report["rust_too_small"])
    assertEquals("ok ok", report["rust_remembered"])
    assertEquals("ERR_REXC_LAYOUT_DRIFT", report["rust_other_after_remembered"])
    assertEquals("ok", report["rust_remembered_after_other"])
    assertEquals("ERR_REXC_BUFFER_CLOSED", report["rust_remembered_closed"])
  }

  @Test
  fun `two Rust threads share one Kotlin buffer through its sync words`() {
    val report = BufferKit.rustThreads(host, FRAMES)
    assertEquals("0", report["errors"], report.toString())
  }

  private fun Map<String, String>.int(key: String) = getValue(key).trim().toInt()

  companion object {
    const val FRAMES = 10_000
  }
}

/** Bytes this thread allocated on the Java heap while a block ran: ThreadMXBean on a JVM, Debug on ART. */
object Allocations {
  private val bean: Any? = runCatching {
    Class.forName("java.lang.management.ManagementFactory").getMethod("getThreadMXBean").invoke(null)
  }.getOrNull()
  private val jvmBytes: Method? = runCatching {
    Class.forName("com.sun.management.ThreadMXBean").getMethod("getThreadAllocatedBytes", Long::class.javaPrimitiveType)
  }.getOrNull()
  private val debug: Class<*>? = runCatching { Class.forName("android.os.Debug") }.getOrNull()

  /** Whether VarHandle's fences (what `sync` accessors use) exist here: a JVM, or ART at API 33+. */
  val hasVarHandles: Boolean = runCatching { java.lang.invoke.VarHandle.acquireFence() }.isSuccess

  /** A counter of this thread's bytes, read by Rust through `allocatedBytes()` (constant overhead per read). */
  fun counter(): java.util.function.LongSupplier {
    if (bean != null && jvmBytes != null) {
      val id = Thread.currentThread().id
      return java.util.function.LongSupplier { jvmBytes.invoke(bean, id) as Long }
    }
    val debug = debug ?: return java.util.function.LongSupplier { -1L }
    debug.getMethod("startAllocCounting").invoke(null)
    debug.getMethod("resetThreadAllocSize").invoke(null)
    val size = debug.getMethod("getThreadAllocSize")
    return java.util.function.LongSupplier { (size.invoke(null) as Int).toLong() }
  }

  fun stopCounter() {
    debug?.getMethod("stopAllocCounting")?.invoke(null)
  }

  fun <T> measure(block: () -> T): Pair<T, Long> {
    if (bean != null && jvmBytes != null) {
      val id = Thread.currentThread().id
      val before = jvmBytes.invoke(bean, id) as Long
      val value = block()
      val after = jvmBytes.invoke(bean, id) as Long
      // The second reflective call's own boxing: measured with an empty block.
      return value to (after - before - overhead)
    }
    val debug = debug ?: return block() to -1L
    @Suppress("DEPRECATION")
    run {
      debug.getMethod("startAllocCounting").invoke(null)
      debug.getMethod("resetThreadAllocSize").invoke(null)
      val value = block()
      val bytes = (debug.getMethod("getThreadAllocSize").invoke(null) as Int).toLong()
      debug.getMethod("stopAllocCounting").invoke(null)
      return value to (bytes - overhead)
    }
  }

  /**
   * What [measure] reports for a block that allocates nothing: subtracted from every measurement. Computed
   * when the object is made, before any measurement: ART's first reflective calls into `Debug` resolve and
   * cache what they need (40 bytes on the Quest and the emulator), which a lazy value counted in the
   * first test that measured.
   */
  private val overhead: Long = run {
    var least = Long.MAX_VALUE
    repeat(20) { least = minOf(least, rawMeasure()) }
    least
  }

  private fun rawMeasure(): Long {
    if (bean != null && jvmBytes != null) {
      val id = Thread.currentThread().id
      val before = jvmBytes.invoke(bean, id) as Long
      val after = jvmBytes.invoke(bean, id) as Long
      return after - before
    }
    val debug = debug ?: return 0
    debug.getMethod("startAllocCounting").invoke(null)
    debug.getMethod("resetThreadAllocSize").invoke(null)
    val bytes = (debug.getMethod("getThreadAllocSize").invoke(null) as Int).toLong()
    debug.getMethod("stopAllocCounting").invoke(null)
    return bytes
  }
}
