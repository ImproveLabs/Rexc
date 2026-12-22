package rexc.test

import io.github.expo.modules.v2.Module
import java.lang.ref.WeakReference
import dev.improve.rexc.Rexc
import dev.improve.rexc.RexcBuffer
import dev.improve.rexc.RexcBufferException
import dev.improve.rexc.RexcModule
import rexc.test.buffers.FrameView
import rexc.test.buffers.WristV0View
import rexc.test.buffers.WristView
import kotlin.math.sqrt

/**
 * Rexc buffers from Kotlin's side: the frame buffer Kotlin owns and hands to Rust once, the per-frame
 * exchange (Kotlin checks Rust's last commands and writes the next input, through generated views),
 * and the members the call-scoped, lifetime and drift scenarios call.
 */
@RexcModule
class BufferModule : RexcBuffersSpec() {
  companion object {
    /** Set by a test: ThreadMXBean on a JVM, Debug on ART. */
    @JvmStatic var counter: java.util.function.LongSupplier? = null
  }

  private var frame: RexcBuffer? = RexcBuffer.allocate(FrameView.BYTES)
  private var view: FrameView? = FrameView(frame!!)
  private var weak = WeakReference(frame)

  @Volatile private var checked = 0
  @Volatile private var errors = 0
  @Volatile private var firstError = ""
  @Volatile private var lastAddress = 0L

  override fun frame(): RexcBuffer = frame ?: throw RexcBufferException(RexcBuffer.ERR_CLOSED, "the frame buffer was forgotten")

  override fun exchange(tick: Int) {
    val view = view ?: return
    if (tick > 1 && view.seq == tick - 1) check(view, tick - 1)
    FrameInput.write(view, tick)
    view.seq = tick
  }

  override fun allocatedBytes(): Long = counter?.asLong ?: -1L

  override fun resetChecks() { checked = 0; errors = 0; firstError = "" }
  override fun checked(): Int = checked
  override fun errors(): Int = errors
  override fun firstError(): String = firstError

  private fun check(view: FrameView, tick: Int) {
    val problem = FrameInput.problem(view, tick)
    if (problem == null) {
      checked++
    } else {
      if (errors == 0) firstError = "frame $tick: $problem"
      errors++
    }
  }

  // --- Call-scoped -------------------------------------------------------------------------------

  override fun touch(buffer: RexcBuffer, offset: Int, value: Int): RexcBuffer {
    lastAddress = BufferKit.address(buffer.io)
    buffer.io.put(offset, value.toByte())
    return buffer
  }

  override fun sum(buffer: RexcBuffer, stride: Int): Long {
    var sum = 0L
    var offset = 0
    while (offset < buffer.size) {
      sum += buffer.io.get(offset).toLong() and 0xff
      offset += stride
    }
    return sum
  }

  override fun lastAddress(): Long = lastAddress

  override fun echo(buffer: RexcBuffer): RexcBuffer = buffer

  override fun echoBytes(data: ByteArray): ByteArray = data

  override fun take(buffer: RexcBuffer) = Unit

  override suspend fun sumLater(buffer: RexcBuffer): Int {
    kotlinx.coroutines.yield()
    var sum = 0
    for (i in 0 until minOf(buffer.size, 64)) sum += buffer.io.get(i).toInt()
    return sum
  }

  override fun nop(value: Int) = Unit

  override fun exchangeBytes(commands: ByteArray, tick: Int): ByteArray {
    val view = view ?: return commands
    view.buffer.io.duplicate().apply { position(576); put(commands, 576, 64) }
    FrameInput.write(view, tick)
    val out = ByteArray(FrameView.BYTES)
    view.buffer.io.duplicate().get(out)
    return out
  }

  // --- Lifetime ----------------------------------------------------------------------------------

  override fun closeFrame() { frame?.close() }

  override fun freshFrame(): RexcBuffer {
    val buffer = RexcBuffer.allocate(FrameView.BYTES)
    frame = buffer
    view = FrameView(buffer)
    weak = WeakReference(buffer)
    return buffer
  }

  override suspend fun frameLater(): RexcBuffer {
    kotlinx.coroutines.yield()
    return freshFrame()
  }

  override suspend fun frameNow(): RexcBuffer = freshFrame()

  override suspend fun closedLater(): RexcBuffer {
    kotlinx.coroutines.yield()
    return RexcBuffer.allocate(8).also { it.close() }
  }

  override fun forgetFrame() { frame = null; view = null }

  override fun frameCollected(): Boolean {
    repeat(6) {
      System.gc()
      @Suppress("DEPRECATION") System.runFinalization()
      if (weak.get() == null) return true
      Thread.sleep(20)
    }
    return weak.get() == null
  }

  override fun withFrame(through: RexcCallback_RexcBuffer_Int_To_Int_bb55cd7d0e30b1d8, tick: Int): Int =
    through(freshFrame(), tick)

  /** Whether [withFrames] hands over a list that fails after its first element: a test's. */
  @Volatile var brokenFrames = false

  override fun withFrames(through: RexcCallback_ListRexcBuffer_To_Int_255db29ac9ceebbc): Int =
    through(if (brokenFrames) BrokenFrames(freshFrame()) else listOf(freshFrame(), RexcBuffer.allocate(FrameView.BYTES)))

  /** Two buffers, of which only [first] can be read. */
  private class BrokenFrames(private val first: RexcBuffer) : AbstractList<RexcBuffer>() {
    override val size: Int get() = 2
    override fun get(index: Int): RexcBuffer = if (index == 0) first else throw RexcTestError("E_BROKEN", "no second frame")
  }

  override suspend fun withFrameLater(through: RexcAsyncCallback_RexcBuffer_To_Int_469ca1f0aacd1d92): Int =
    through(freshFrame())

  override fun withMadeFrame(make: RexcCallback_Unit_To_RexcBuffer_a9eb8720e49375ef): Int = make().size

  override fun viewStatus(buffer: RexcBuffer): String {
    buffer.close()
    return try { FrameView(buffer); "ok" } catch (e: RexcBufferException) { e.code }
  }

  // --- Drift -------------------------------------------------------------------------------------

  override fun staleView(buffer: RexcBuffer): String =
    try { WristV0View(buffer); "ok" } catch (e: RexcBufferException) { "${e.code}: ${e.message}" }

  override fun wristView(buffer: RexcBuffer): String =
    try { WristView(buffer); "ok" } catch (e: RexcBufferException) { "${e.code}: ${e.message}" }
}

/** Kotlin's half of a frame: the input it writes for a tick, and the check of what Rust computed. */
object FrameInput {
  /// Writes the input records only: publishing them (`seq`) is the caller's, plainly before a call or
  /// with a Release store for the no-call mode.
  fun write(view: FrameView, tick: Int) {
    val wrist = view.wrist
    val t = tick.toFloat()
    wrist.op = tick % 3
    wrist.time = tick * 16_666_667L
    wrist.window.tx = t * 0.5f; wrist.window.ty = 1.25f; wrist.window.tz = -t
    wrist.point.x = 0.25f; wrist.point.y = t * 0.125f; wrist.point.z = 2f
    wrist.aim.qx = 0.1f; wrist.aim.qy = 0.2f; wrist.aim.qz = t * 0.01f; wrist.aim.qw = 0.97f
    wrist.hand.tx = t; wrist.hand.ty = 2f; wrist.hand.tz = 0.5f
    wrist.head.x = 1f; wrist.head.y = t * 0.5f; wrist.head.z = -0.5f
    wrist.limit = 1.5f + (tick % 5)
    view.gesture.op = tick % 4
    view.gesture.input = tick
    view.gesture.time = tick.toLong()
  }

  /** Null when Rust's outputs for [tick] are what Rust's computation gives; else what differs. */
  fun problem(view: FrameView, tick: Int): String? {
    val wrist = view.wrist
    val t = tick.toFloat()
    val op = tick % 3
    val time = tick * 16_666_667L
    val limit = 1.5f + (tick % 5)
    if (wrist.step != op + (time % 7).toInt()) return "step ${wrist.step}"
    val x = t * 0.5f + 0.25f * limit
    val y = 1.25f + t * 0.125f * limit
    val z = -t + 2f * limit
    val result = wrist.result
    if (result.tx != x || result.ty != y || result.tz != z) return "result ${result.tx},${result.ty},${result.tz}"
    if (result.qz != t * 0.01f || result.qw != 0.97f) return "rotation"
    val dx = t - 1f
    val dy = 2f - t * 0.5f
    val dz = 0.5f + 0.5f
    val radius = sqrt(dx * dx + dy * dy + dz * dz)
    if (wrist.radius != radius) return "radius ${wrist.radius} != $radius"
    if (view.gesture.result != tick * 2 + tick % 4) return "gesture ${view.gesture.result}"
    val first = view.commands(0)
    val second = view.commands(1)
    if (first.kind != 1 || first.window != op || first.x != x || first.scale != radius || first.frame != tick) return "command 0"
    if (second.kind != 2 || second.window != tick || second.x != limit || second.z != time.toFloat() || second.frame != tick) return "command 1"
    return null
  }

  /** [write] through a snapshot (committed by the caller). */
  fun write(view: FrameView.Snapshot, tick: Int) {
    val wrist = view.wrist
    val t = tick.toFloat()
    wrist.op = tick % 3
    wrist.time = tick * 16_666_667L
    wrist.window.tx = t * 0.5f; wrist.window.ty = 1.25f; wrist.window.tz = -t
    wrist.point.x = 0.25f; wrist.point.y = t * 0.125f; wrist.point.z = 2f
    wrist.aim.qx = 0.1f; wrist.aim.qy = 0.2f; wrist.aim.qz = t * 0.01f; wrist.aim.qw = 0.97f
    wrist.hand.tx = t; wrist.hand.ty = 2f; wrist.hand.tz = 0.5f
    wrist.head.x = 1f; wrist.head.y = t * 0.5f; wrist.head.z = -0.5f
    wrist.limit = 1.5f + (tick % 5)
    view.gesture.op = tick % 4
    view.gesture.input = tick
    view.gesture.time = tick.toLong()
  }

  /** [problem] through a snapshot (loaded by the caller). */
  fun problem(view: FrameView.Snapshot, tick: Int): String? {
    val wrist = view.wrist
    val t = tick.toFloat()
    val op = tick % 3
    val time = tick * 16_666_667L
    val limit = 1.5f + (tick % 5)
    if (wrist.step != op + (time % 7).toInt()) return "step ${wrist.step}"
    val x = t * 0.5f + 0.25f * limit
    val y = 1.25f + t * 0.125f * limit
    val z = -t + 2f * limit
    val result = wrist.result
    if (result.tx != x || result.ty != y || result.tz != z) return "result ${result.tx},${result.ty},${result.tz}"
    if (result.qz != t * 0.01f || result.qw != 0.97f) return "rotation"
    val dx = t - 1f
    val dy = 2f - t * 0.5f
    val dz = 0.5f + 0.5f
    val radius = sqrt(dx * dx + dy * dy + dz * dz)
    if (wrist.radius != radius) return "radius ${wrist.radius} != $radius"
    if (view.gesture.result != tick * 2 + tick % 4) return "gesture ${view.gesture.result}"
    val first = view.commands(0)
    val second = view.commands(1)
    if (first.kind != 1 || first.window != op || first.x != x || first.scale != radius || first.frame != tick) return "command 0"
    if (second.kind != 2 || second.window != tick || second.x != limit || second.z != time.toFloat() || second.frame != tick) return "command 1"
    return null
  }
}
