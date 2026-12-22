package dev.improve.rexc

import io.github.expo.kolibri.CalledFromNative
import io.github.expo.modules.v2.JavaScriptThrowable
import io.github.expo.modules.v2.SharedObject
import io.github.expo.modules.v2.sharedobjects.SharedObjectRegistry
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Memory Kotlin and Rust share without copying (DESIGN.md, "Buffers").
 *
 * The memory is a direct [ByteBuffer] ([io], little-endian): it never moves, and ART frees it only when
 * nothing refers to this object - neither Kotlin nor Rust, which holds a JNI global reference to it. So
 * no side can free it under another, and nothing needs freeing by hand.
 *
 * A `@Rexc` member takes or returns a [RexcBuffer] as it is (shape code `X`): Rust gets the same memory
 * at the same address, once; from then on both sides read and write it through views generated from
 * one Rust layout ([RexcView]), with no call. To JavaScript it is an opaque shared object.
 *
 * [close] retires the buffer: it can no longer be handed over or get a new view, but views already
 * made keep working and the memory stays until the last holder lets go.
 */
@CalledFromNative(by = "rexc/RexcBuffers.cpp")
class RexcBuffer private constructor(
  /** The memory, little-endian. Read and write it through a generated view; never reorder or flip it. */
  @JvmField val io: ByteBuffer,
) : SharedObject() {
  /** The length in bytes. */
  @JvmField val size: Int = io.capacity()

  @Volatile
  @JvmField
  internal var closed: Boolean = false

  /** Snapshot commits so far ([RexcSnapshot]'s lost-update check). */
  @JvmField internal var commits: Int = 0

  private var layout: String? = null

  /** The memory's address, initialized eagerly when available or by the native side on first hand-over. */
  @Volatile
  @JvmField
  internal var address: Long = RexcUnsafe.directAddress(io)

  /** The last Rust layout descriptor checked against [layout] (its address; 0 for none): Rust's fast path. */
  @Volatile
  @JvmField
  internal var rustLayoutKey: Long = 0

  val isClosed: Boolean get() = closed

  /** Retires the buffer (see the class comment). Idempotent; frees nothing. */
  @CalledFromNative(by = "rexc/RexcBuffers.cpp")
  fun close() {
    closed = true
  }

  /** The layout recorded in the buffer: the canonical text of the first view made of it, or null. */
  val recordedLayout: String? @Synchronized get() = layout

  /**
   * Records [canonical] as the buffer's layout if it has none. Returns null when the buffer now holds
   * that layout, or the layout it holds instead.
   */
  @Synchronized
  @CalledFromNative(by = "rexc/RexcBuffers.cpp")
  fun recordLayout(canonical: String): String? {
    val current = layout
    if (current == null) {
      layout = canonical
      return null
    }
    return if (current == canonical) null else current
  }

  /**
   * Checks that a view of [canonical] ([bytes] long, at [base]) may be made: the buffer is open, large
   * enough, and holds that layout (recording it when it holds none). Throws [RexcBufferException].
   */
  fun bind(canonical: String, bytes: Int, base: Int = 0) {
    if (closed) throw RexcBufferException(ERR_CLOSED, "the buffer is closed; no new ${layoutName(canonical)} view")
    if (base < 0 || base.toLong() + bytes > size) {
      throw RexcBufferException(ERR_TOO_SMALL, "layout ${layoutName(canonical)} needs $bytes bytes at $base, the buffer has $size")
    }
    val other = recordLayout(canonical) ?: return
    throw RexcBufferException(ERR_LAYOUT_DRIFT, RexcLayouts.describeDrift(canonical, other, "Rust or another view") + "; regenerate the views")
  }

  override fun getAdditionalMemoryPressure(): Int = size

  override fun toString(): String = "RexcBuffer($size bytes${if (closed) ", closed" else ""})"

  companion object {
    init {
      // JavaScript sees a RexcBuffer as an opaque shared object (no exports): Expo initialises this class
      // the first time a module names it, and finds it registered here.
      SharedObjectRegistry.register("RexcBuffer", RexcBuffer::class.java)
    }

    const val ERR_CLOSED = "ERR_REXC_BUFFER_CLOSED"
    const val ERR_LAYOUT_DRIFT = "ERR_REXC_LAYOUT_DRIFT"
    const val ERR_TOO_SMALL = "ERR_REXC_BUFFER_TOO_SMALL"

    /** A new zeroed buffer of [size] bytes. */
    @JvmStatic
    @CalledFromNative(by = "rexc/RexcBuffers.cpp")
    fun allocate(size: Int): RexcBuffer {
      require(size >= 0) { "a buffer cannot have $size bytes" }
      return RexcBuffer(ByteBuffer.allocateDirect(size).order(ByteOrder.LITTLE_ENDIAN))
    }

    /**
     * A buffer over existing direct memory (shared, not copied). Its address must be 8-byte aligned:
     * the hand-over to Rust checks it.
     */
    @JvmStatic
    fun wrap(direct: ByteBuffer): RexcBuffer {
      require(direct.isDirect) { "a RexcBuffer needs a direct ByteBuffer" }
      val whole = direct.duplicate()
      whole.clear()
      return RexcBuffer(whole.order(ByteOrder.LITTLE_ENDIAN))
    }

    private fun layoutName(canonical: String) = canonical.substringBefore('(')
  }
}

/** A buffer failure, with the same codes Rust and Swift use. */
class RexcBufferException(override val code: String, message: String) : JavaScriptThrowable(message) {
  internal companion object {
    /** Rust sent a buffer where Kotlin can't take one. Rust's side names the member (`Function::failure`). */
    fun unsupportedPosition() = RexcBufferException(
      "ERR_REXC_BUFFER_POSITION",
      "Rust can't pass a RexcBuffer inside a list, a record or another value, or return one from a closure: " +
        "give it a parameter of its own",
    )
  }
}
