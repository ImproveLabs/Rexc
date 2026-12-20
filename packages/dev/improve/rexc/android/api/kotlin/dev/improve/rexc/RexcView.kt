package dev.improve.rexc

import java.lang.invoke.VarHandle
import java.nio.Buffer
import java.nio.ByteBuffer

/**
 * 2-arg `sun.misc.Unsafe` accessors (`get*(null, addr)` / `put*(null, addr, val)`).
 * On AOSP ART ARM64, 1-arg `Unsafe.getInt(long)` is a 22 ns JNI call, whereas 2-arg
 * `Unsafe.getInt(Object, long)` with `o = null` is an ART `kUnsafeGet`/`kUnsafePut` intrinsic
 * compiling to a single `LDR`/`STR`/`LDAR`/`STLR` instruction (~1.5 ns).
 */
@PublishedApi
internal object RexcUnsafe {
  @JvmField
  val instance: Any? = try {
    val cls = Class.forName("sun.misc.Unsafe")
    val field = try {
      cls.getDeclaredField("theUnsafe")
    } catch (_: NoSuchFieldException) {
      cls.getDeclaredField("THE_ONE")
    }
    field.isAccessible = true
    field.get(null)
  } catch (_: Throwable) {
    null
  }

  private val unsafe: sun.misc.Unsafe? = instance as? sun.misc.Unsafe

  private val bufferAddressField = try {
    Buffer::class.java.getDeclaredField("address").apply { isAccessible = true }
  } catch (_: Throwable) {
    null
  }

  fun directAddress(io: ByteBuffer): Long {
    if (io.capacity() == 0) return 0L
    val f = bufferAddressField ?: return 0L
    return try {
      f.getLong(io)
    } catch (_: Throwable) {
      0L
    }
  }

  @JvmStatic fun getInt(addr: Long): Int = unsafe!!.getInt(null, addr)
  @JvmStatic fun putInt(addr: Long, value: Int) { unsafe!!.putInt(null, addr, value) }
  @JvmStatic fun getFloat(addr: Long): Float = unsafe!!.getFloat(null, addr)
  @JvmStatic fun putFloat(addr: Long, value: Float) { unsafe!!.putFloat(null, addr, value) }
  @JvmStatic fun getLong(addr: Long): Long = unsafe!!.getLong(null, addr)
  @JvmStatic fun putLong(addr: Long, value: Long) { unsafe!!.putLong(null, addr, value) }
  @JvmStatic fun getDouble(addr: Long): Double = unsafe!!.getDouble(null, addr)
  @JvmStatic fun putDouble(addr: Long, value: Double) { unsafe!!.putDouble(null, addr, value) }
  @JvmStatic fun getShort(addr: Long): Short = unsafe!!.getShort(null, addr)
  @JvmStatic fun putShort(addr: Long, value: Short) { unsafe!!.putShort(null, addr, value) }
  @JvmStatic fun getByte(addr: Long): Byte = unsafe!!.getByte(null, addr)
  @JvmStatic fun putByte(addr: Long, value: Byte) { unsafe!!.putByte(null, addr, value) }
  @JvmStatic fun getIntVolatile(addr: Long): Int = unsafe!!.getIntVolatile(null, addr)
  @JvmStatic fun putOrderedInt(addr: Long, value: Int) { unsafe!!.putOrderedInt(null, addr, value) }
  @JvmStatic fun getLongVolatile(addr: Long): Long = unsafe!!.getLongVolatile(null, addr)
  @JvmStatic fun putOrderedLong(addr: Long, value: Long) { unsafe!!.putOrderedLong(null, addr, value) }
}

/**
 * The base of every view `rexc_buffer::codegen` generates from a Rust layout: one accessor per field at
 * its fixed offset in [buffer], each a single aligned access of the field's width - the region
 * contract Rust relies on (DESIGN.md, "Buffers"). A view made from a buffer checks once that the buffer
 * holds its layout; nested views are made with their parent, unchecked, so no access allocates.
 */
abstract class RexcView protected constructor(
  @JvmField val buffer: RexcBuffer,
  /** The view's first byte in [buffer]. */
  @JvmField val base: Int,
  layout: String,
  bytes: Int,
  check: Boolean,
) {
  @JvmField protected val io: ByteBuffer = buffer.io

  /** Native address of [buffer]'s memory (0 when unavailable, e.g. on JVM without reflective access). */
  @JvmField @PublishedApi internal val rawAddress: Long = buffer.address

  init {
    if (check) buffer.bind(layout, bytes, base)
  }

  /** The byte offset of element [index] of [count], each [width] bytes; throws past the end. */
  protected inline fun element(index: Int, count: Int, width: Int): Int {
    if (index < 0 || index >= count) throw IndexOutOfBoundsException("index $index of $count")
    return index * width
  }

  // Scalar accessors using 2-arg Unsafe ART intrinsics when available, falling back to ByteBuffer.
  protected inline fun i32(at: Int): Int {
    val addr = rawAddress
    return if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.getInt(addr + at) else io.getInt(at)
  }
  protected inline fun setI32(at: Int, value: Int) {
    val addr = rawAddress
    if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.putInt(addr + at, value) else io.putInt(at, value)
  }
  protected inline fun f32(at: Int): Float {
    val addr = rawAddress
    return if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.getFloat(addr + at) else io.getFloat(at)
  }
  protected inline fun setF32(at: Int, value: Float) {
    val addr = rawAddress
    if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.putFloat(addr + at, value) else io.putFloat(at, value)
  }
  protected inline fun i64(at: Int): Long {
    val addr = rawAddress
    return if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.getLong(addr + at) else io.getLong(at)
  }
  protected inline fun setI64(at: Int, value: Long) {
    val addr = rawAddress
    if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.putLong(addr + at, value) else io.putLong(at, value)
  }
  protected inline fun f64(at: Int): Double {
    val addr = rawAddress
    return if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.getDouble(addr + at) else io.getDouble(at)
  }
  protected inline fun setF64(at: Int, value: Double) {
    val addr = rawAddress
    if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.putDouble(addr + at, value) else io.putDouble(at, value)
  }
  protected inline fun i16(at: Int): Short {
    val addr = rawAddress
    return if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.getShort(addr + at) else io.getShort(at)
  }
  protected inline fun setI16(at: Int, value: Short) {
    val addr = rawAddress
    if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.putShort(addr + at, value) else io.putShort(at, value)
  }
  protected inline fun i8(at: Int): Byte {
    val addr = rawAddress
    return if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.getByte(addr + at) else io.get(at)
  }
  protected inline fun setI8(at: Int, value: Byte) {
    val addr = rawAddress
    if (RexcUnsafe.instance != null && addr != 0L) RexcUnsafe.putByte(addr + at, value) else io.put(at, value)
  }
  protected inline fun bool(at: Int): Boolean = i8(at) != 0.toByte()
  protected inline fun setBool(at: Int, value: Boolean) = setI8(at, if (value) 1 else 0)

  // Acquire/Release for `sync` fields: 2-arg Unsafe volatile/ordered ART intrinsics (LDAR/STLR) when
  // available, falling back to aligned ByteBuffer access with VarHandle fences.
  protected inline fun acquireInt(at: Int): Int {
    val addr = rawAddress
    if (RexcUnsafe.instance != null && addr != 0L) return RexcUnsafe.getIntVolatile(addr + at)
    val value = io.getInt(at)
    VarHandle.acquireFence()
    return value
  }
  protected inline fun releaseInt(at: Int, value: Int) {
    val addr = rawAddress
    if (RexcUnsafe.instance != null && addr != 0L) {
      RexcUnsafe.putOrderedInt(addr + at, value)
    } else {
      VarHandle.releaseFence()
      io.putInt(at, value)
    }
  }
  protected inline fun acquireLong(at: Int): Long {
    val addr = rawAddress
    if (RexcUnsafe.instance != null && addr != 0L) return RexcUnsafe.getLongVolatile(addr + at)
    val value = io.getLong(at)
    VarHandle.acquireFence()
    return value
  }
  protected inline fun releaseLong(at: Int, value: Long) {
    val addr = rawAddress
    if (RexcUnsafe.instance != null && addr != 0L) {
      RexcUnsafe.putOrderedLong(addr + at, value)
    } else {
      VarHandle.releaseFence()
      io.putLong(at, value)
    }
  }
}

/** Layout texts as Rust writes them (`rexc_buffer::LayoutDesc::canonical`). */
object RexcLayouts {
  private class Parsed(val name: String, val size: String, val fields: List<Triple<String, String, String>>)

  private fun parse(text: String): List<Parsed> = text.split('+').filter { it.isNotEmpty() }.mapNotNull { part ->
    val open = part.indexOf('(')
    val close = part.indexOf(')')
    if (open < 0 || close < open) return@mapNotNull null
    val body = part.substring(close + 1).removePrefix("{").removeSuffix("}")
    val fields = ArrayList<Triple<String, String, String>>()
    var depth = 0
    var start = 0
    fun add(end: Int) {
      val field = body.substring(start, end)
      val colon = field.indexOf(':')
      val at = field.lastIndexOf('@')
      if (colon > 0 && at > colon) fields += Triple(field.substring(0, colon), field.substring(colon + 1, at), field.substring(at + 1))
    }
    for ((i, c) in body.withIndex()) {
      when (c) {
        '[' -> depth++
        ']' -> depth--
        ',' -> if (depth == 0) { add(i); start = i + 1 }
      }
    }
    if (start < body.length) add(body.length)
    Parsed(part.substring(0, open), part.substring(open + 1, close).substringBefore('/'), fields)
  }

  /** Where [theirs] (recorded by [side]) first differs from [ours], naming the layout and the field. */
  fun describeDrift(ours: String, theirs: String, side: String): String {
    val mine = parse(ours)
    val other = parse(theirs)
    val root = mine.firstOrNull() ?: return "the layout recorded by $side ($theirs) is not this view's ($ours)"
    val theirRoot = other.firstOrNull() ?: return "the layout recorded by $side ($theirs) is not this view's ($ours)"
    if (root.name != theirRoot.name) {
      return "the buffer holds a layout ${theirRoot.name} (recorded by $side), but this view is ${root.name}"
    }
    for (layout in mine) {
      val their = other.firstOrNull { it.name == layout.name } ?: return "layout ${layout.name}: missing on $side"
      for ((name, kind, offset) in layout.fields) {
        val match = their.fields.firstOrNull { it.first == name } ?: return "layout ${layout.name}: field '$name' is missing on $side"
        if (match.second != kind || match.third != offset) {
          return "layout ${layout.name}: field '$name' is $kind at $offset in this view but ${match.second} at ${match.third} on $side"
        }
      }
      their.fields.firstOrNull { f -> layout.fields.none { it.first == f.first } }?.let { (name, kind, offset) ->
        return "layout ${layout.name}: field '$name' ($kind at $offset) exists only on $side"
      }
      if (layout.size != their.size) return "layout ${layout.name}: it is ${layout.size} bytes in this view but ${their.size} on $side"
      if (layout.fields.map { it.first } != their.fields.map { it.first }) {
        return "layout ${layout.name}: its fields are declared in another order on $side"
      }
    }
    other.firstOrNull { o -> mine.none { it.name == o.name } }?.let { return "layout ${it.name}: exists only on $side" }
    return "the layout recorded by $side differs from this view's"
  }
}
