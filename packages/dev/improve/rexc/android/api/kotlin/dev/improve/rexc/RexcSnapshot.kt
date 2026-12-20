package dev.improve.rexc

import java.nio.ByteOrder
import java.nio.IntBuffer

/**
 * A frame-local copy of one record in a [RexcBuffer], for Kotlin code that reads or writes many fields
 * per frame: [load] copies the record into a reused `IntArray` (one bulk copy), the generated
 * `Snapshot` accessors then read and write that array at array speed, and [commit] copies the fields
 * Kotlin may write (not `out`, not `sync`) back in one bulk copy per contiguous run. No call allocates.
 *
 * Snapshots rely on the phase rule (DESIGN.md, "Buffers"): between [load] and [commit], nobody else
 * writes the record. With [check] (the default; see [checks]) the snapshot enforces it at [commit]:
 * the buffer must not be closed, the snapshot must have been loaded, no other snapshot may have
 * committed to the buffer since this one loaded (a lost update), and the `out` fields - which only Rust
 * writes - must still hold what [load] saw (Rust ran during the snapshot, so what Kotlin read is stale).
 * Each violation throws [RexcBufferException] with `ERR_REXC_PHASE`, naming the field.
 */
class RexcSnapshot(
  view: RexcView,
  private val bytes: Int,
  private val layout: String,
  /** Word runs Kotlin writes back: pairs of (first word, word count). */
  private val commitRuns: IntArray,
  /** Words only Rust writes: triples of (first word, end word, index into [outNames]). */
  private val outWords: IntArray,
  private val outNames: Array<String>,
  @JvmField val check: Boolean = checks,
) {
  private val buffer: RexcBuffer = view.buffer
  private val full = bytes ushr 2
  private val ints: IntBuffer = buffer.io.duplicate().also { it.position(view.base); it.limit(view.base + full * 4) }
    .slice().order(ByteOrder.LITTLE_ENDIAN).asIntBuffer()
  private val tailBase = view.base + full * 4
  private val hasTail = (bytes and 3) != 0

  /** The record, one little-endian word per 4 bytes. */
  @JvmField val words = IntArray((bytes + 3) ushr 2)
  private val loaded: IntArray? = if (check) IntArray(words.size) else null
  // The record as it is in memory at commit (checks only): one bulk copy, then array compares.
  private val current: IntArray? = if (check) IntArray(words.size) else null
  private var seen = -1

  /** Copies the record in. */
  fun load() {
    if (buffer.closed) throw closed()
    ints.position(0)
    ints.get(words, 0, full)
    if (hasTail) words[full] = readTail()
    if (loaded != null) {
      System.arraycopy(words, 0, loaded, 0, words.size)
      seen = buffer.commits
    }
  }

  /** Copies the fields Kotlin writes back (one bulk copy per run). */
  fun commit() {
    if (buffer.closed) throw closed()
    if (loaded != null) verify()
    var i = 0
    while (i < commitRuns.size) {
      val start = commitRuns[i]
      val count = commitRuns[i + 1]
      if (start + count > full) {
        if (count > 1) { ints.position(start); ints.put(words, start, count - 1) }
        writeTail(words[full])
      } else {
        ints.position(start)
        ints.put(words, start, count)
      }
      i += 2
    }
    buffer.commits++
    if (loaded != null) seen = buffer.commits
  }

  private fun verify() {
    if (seen < 0) throw phase("commit() without load() on a snapshot of $layoutName")
    if (buffer.commits != seen) throw phase("another snapshot committed to this $layoutName buffer after this one loaded; load() again")
    val loaded = loaded!!
    val current = current!!
    ints.position(0)
    ints.get(current, 0, full)
    if (hasTail) current[full] = readTail()
    var i = 0
    while (i < outWords.size) {
      for (w in outWords[i] until outWords[i + 1]) {
        if (words[w] != loaded[w]) {
          throw phase("layout $layoutName: Kotlin wrote out field '${outNames[outWords[i + 2]]}', which only Rust writes and commit() never copies back")
        }
        if (current[w] != loaded[w]) {
          throw phase("layout $layoutName: Rust wrote out field '${outNames[outWords[i + 2]]}' while this snapshot was open; load() after the call")
        }
      }
      i += 3
    }
  }

  private val layoutName: String get() = layout.substringBefore('(')
  private fun closed() = RexcBufferException(RexcBuffer.ERR_CLOSED, "the buffer behind this $layoutName snapshot is closed")
  private fun phase(message: String) = RexcBufferException("ERR_REXC_PHASE", message)

  private fun readTail(): Int {
    var word = 0
    for (k in 0 until bytes - full * 4) word = word or ((buffer.io.get(tailBase + k).toInt() and 0xff) shl (8 * k))
    return word
  }

  private fun writeTail(word: Int) {
    for (k in 0 until bytes - full * 4) buffer.io.put(tailBase + k, (word ushr (8 * k)).toByte())
  }

  // Field access at byte offset [at] in the record (the generated accessors' only calls).
  inline fun i32(at: Int): Int = words[at ushr 2]
  inline fun setI32(at: Int, value: Int) { words[at ushr 2] = value }
  inline fun f32(at: Int): Float = Float.fromBits(words[at ushr 2])
  inline fun setF32(at: Int, value: Float) { words[at ushr 2] = value.toRawBits() }
  inline fun i64(at: Int): Long = (words[at ushr 2].toLong() and 0xFFFFFFFFL) or (words[(at ushr 2) + 1].toLong() shl 32)
  inline fun setI64(at: Int, value: Long) { words[at ushr 2] = value.toInt(); words[(at ushr 2) + 1] = (value ushr 32).toInt() }
  inline fun f64(at: Int): Double = Double.fromBits(i64(at))
  inline fun setF64(at: Int, value: Double) = setI64(at, value.toRawBits())
  inline fun i16(at: Int): Short = (words[at ushr 2] ushr ((at and 3) shl 3)).toShort()
  inline fun setI16(at: Int, value: Short) {
    val shift = (at and 3) shl 3
    val w = at ushr 2
    words[w] = (words[w] and (0xFFFF shl shift).inv()) or ((value.toInt() and 0xFFFF) shl shift)
  }
  inline fun i8(at: Int): Byte = (words[at ushr 2] ushr ((at and 3) shl 3)).toByte()
  inline fun setI8(at: Int, value: Byte) {
    val shift = (at and 3) shl 3
    val w = at ushr 2
    words[w] = (words[w] and (0xFF shl shift).inv()) or ((value.toInt() and 0xFF) shl shift)
  }
  inline fun bool(at: Int): Boolean = i8(at) != 0.toByte()
  inline fun setBool(at: Int, value: Boolean) = setI8(at, if (value) 1 else 0)

  /** The byte offset of element [index] of [count], each [width] bytes; throws past the end. */
  inline fun element(index: Int, count: Int, width: Int): Int {
    if (index < 0 || index >= count) throw IndexOutOfBoundsException("index $index of $count")
    return index * width
  }

  companion object {
    /**
     * Whether new snapshots check the phase rule at [commit] (one bulk copy of the record and a compare of
     * its `out` words). The default follows the app: on when it is debuggable (Android's
     * `ApplicationInfo.FLAG_DEBUGGABLE`) or off Android (JVM tests), off in a release app. Set it before
     * making snapshots to override.
     */
    @JvmField @Volatile var checks: Boolean = appIsDebuggable()

    /** Whether this process's app is debuggable; true off Android or when it cannot be read. */
    @JvmStatic fun appIsDebuggable(): Boolean = try {
      val application = Class.forName("android.app.ActivityThread").getMethod("currentApplication").invoke(null)
      if (application == null) {
        true
      } else {
        val info = application.javaClass.getMethod("getApplicationInfo").invoke(application)
        val flags = info.javaClass.getField("flags").getInt(info)
        (flags and 2) != 0 // ApplicationInfo.FLAG_DEBUGGABLE
      }
    } catch (_: Throwable) {
      true
    }
  }
}
