@file:JvmName("Slots")

package io.github.expo.modules.v2.converters

import io.github.expo.kolibri.binary.BinaryBuffer

/**
 * A function called directly over the thread's [BinaryBuffer] (Stage S7: unboxed `fun interface`
 * closures taking `@Record`s, strings, primitives, etc., with no `Any?` boxing and no `FunctionN`
 * wrapper). Implemented by `dev.improve.rexc.RustFunction` over JNI.
 */
interface BufferedFunction {
  /** Rewinds and returns this thread's shared [BinaryBuffer] for writing arguments. */
  fun beginBuffered(): BinaryBuffer

  /**
   * Calls the closure with the bytes written to [buffer]. Returns the result's length on this
   * thread's buffer, or throws on error. Releases the handles (a `SharedRef`'s, a `RexcBuffer`'s) the
   * arguments lent since [beginBuffered], as [invokeBufferedLarge] and [failBuffered] do: one of the three ends every
   * call.
   */
  fun invokeBuffered(buffer: BinaryBuffer): Int

  /**
   * Ends a call whose arguments could not be written, or whose closure threw: releases what the arguments lent, and
   * throws [failure]. Never returns; its type is the call's.
   */
  fun failBuffered(failure: Throwable): Int

  /** This thread's shared [BinaryBuffer] rewound to `[0, written]` for reading the result. */
  fun resultBuffer(written: Int): BinaryBuffer

  /** Re-encodes overflowed arguments into a direct buffer and invokes the closure. */
  fun invokeBufferedLarge(params: Array<TypeConverter<Any>>, args: Array<Any?>): Int
}

/**
 * A function called with its arguments in eight 64-bit slots and returning one: the path of a primitive
 * `fun interface` parameter, whose method takes and returns only `Int`, `Long`, `Float`, `Double` and `Boolean` (or
 * returns `Unit`). Nothing is boxed and nothing is allocated on the way.
 *
 * Argument i is in slot i: an `Int`, `Long` or `Boolean` as its value (`Boolean` as 0 or 1), a `Float` or a `Double`
 * as its IEEE bits, zero-extended. The unused slots are 0. The result comes back the same way, 0 for `Unit`.
 *
 * The compiler plugin implements the module's interface with a lambda over one of these ([PrimitiveLambda]); a Rust
 * closure is one directly (`dev.improve.rexc.RustFunction`), and a JavaScript function is wrapped in one.
 */
interface SlotFunction {
  fun callSlots(a0: Long, a1: Long, a2: Long, a3: Long, a4: Long, a5: Long, a6: Long, a7: Long): Long
}

/**
 * What the compiler plugin records for a primitive `fun interface` parameter: its [shape], one letter per parameter
 * (`I` Int, `J` Long, `F` Float, `D` Double, `Z` Boolean), `>`, then the result's letter or `V` for `Unit`; and the
 * [factory] that makes the interface's object from a [SlotFunction].
 */
class PrimitiveLambda(val shape: String, val factory: (SlotFunction) -> Any) {
  val params: String = shape.substringBefore('>')
  val returns: Char = shape.substringAfter('>').single()
}

// The slot encoding, called by the plugin's lambdas (and inlined by ART: each is a register move or a bit cast).
fun slotOfInt(value: Int): Long = value.toLong()

fun slotOfLong(value: Long): Long = value

fun slotOfFloat(value: Float): Long = value.toRawBits().toLong() and 0xFFFF_FFFFL

fun slotOfDouble(value: Double): Long = value.toRawBits()

fun slotOfBoolean(value: Boolean): Long = if (value) 1L else 0L

fun intOfSlot(slot: Long): Int = slot.toInt()

fun longOfSlot(slot: Long): Long = slot

fun floatOfSlot(slot: Long): Float = Float.fromBits(slot.toInt())

fun doubleOfSlot(slot: Long): Double = Double.fromBits(slot)

fun booleanOfSlot(slot: Long): Boolean = slot != 0L

/** A boxed value as its slot, by its shape letter: the JavaScript path, which boxes anyway. */
internal fun slotOf(letter: Char, value: Any?): Long = when (letter) {
  'I' -> slotOfInt((value as Number).toInt())
  'J' -> slotOfLong((value as Number).toLong())
  'F' -> slotOfFloat((value as Number).toFloat())
  'D' -> slotOfDouble((value as Number).toDouble())
  'Z' -> slotOfBoolean(value as Boolean)
  else -> 0L
}

/** A slot as the boxed value its shape letter names: the JavaScript path. */
internal fun valueOf(letter: Char, slot: Long): Any? = when (letter) {
  'I' -> intOfSlot(slot)
  'J' -> longOfSlot(slot)
  'F' -> floatOfSlot(slot)
  'D' -> doubleOfSlot(slot)
  'Z' -> booleanOfSlot(slot)
  else -> Unit
}

/** A boxed lambda (a JavaScript function's) as a [SlotFunction] of [shape]: what JavaScript hands a primitive parameter. */
internal class BoxedSlotFunction(private val lambda: Function<Any?>, private val shape: PrimitiveLambda) : SlotFunction {
  @Suppress("UNCHECKED_CAST")
  override fun callSlots(a0: Long, a1: Long, a2: Long, a3: Long, a4: Long, a5: Long, a6: Long, a7: Long): Long {
    val slots = longArrayOf(a0, a1, a2, a3, a4, a5, a6, a7)
    val args = Array(shape.params.length) { valueOf(shape.params[it], slots[it]) }
    val result = when (args.size) {
      0 -> (lambda as () -> Any?)()
      1 -> (lambda as (Any?) -> Any?)(args[0])
      2 -> (lambda as (Any?, Any?) -> Any?)(args[0], args[1])
      3 -> (lambda as (Any?, Any?, Any?) -> Any?)(args[0], args[1], args[2])
      4 -> (lambda as (Any?, Any?, Any?, Any?) -> Any?)(args[0], args[1], args[2], args[3])
      5 -> (lambda as (Any?, Any?, Any?, Any?, Any?) -> Any?)(args[0], args[1], args[2], args[3], args[4])
      6 -> (lambda as (Any?, Any?, Any?, Any?, Any?, Any?) -> Any?)(args[0], args[1], args[2], args[3], args[4], args[5])
      7 -> (lambda as (Any?, Any?, Any?, Any?, Any?, Any?, Any?) -> Any?)(
        args[0], args[1], args[2], args[3], args[4], args[5], args[6],
      )
      else -> (lambda as (Any?, Any?, Any?, Any?, Any?, Any?, Any?, Any?) -> Any?)(
        args[0], args[1], args[2], args[3], args[4], args[5], args[6], args[7],
      )
    }
    return slotOf(shape.returns, result)
  }
}
