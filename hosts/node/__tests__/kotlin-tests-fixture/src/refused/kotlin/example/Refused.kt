package example

import dev.improve.rexc.testing.RexcTest

@RexcTest private fun hidden(): Int = 1
@RexcTest internal fun <T> generic(value: T): T = value
@RexcTest internal fun String.extension(): Int = length
@RexcTest internal fun callback(listen: (Int) -> Unit) = listen(1)
@RexcTest internal fun many(vararg values: Int): Int = values.sum()
@RexcTest internal fun platform(thread: Thread): Boolean = thread.isAlive
@RexcTest internal fun keyed(values: Map<Int, String>): Int = values.size
@RexcTest internal fun twice(value: Int): Int = value * 2
@RexcTest internal fun twice(value: String): String = value + value

internal class Unmarked {
  @RexcTest fun member(): Int = 1
}

internal data class Secretive(private val secret: Int)

@RexcTest internal fun secretive(value: Secretive): Int = value.hashCode()
