package example

import dev.improve.rexc.testing.RexcTest
import kotlin.concurrent.thread
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** What the test needs around the internals: it stands in for a listener, and writes down what that hears. */
@RexcTest
internal class Heard {
  private val heard = mutableListOf<String>()
  fun price(price: Price) {
    heard += "price ${price.coins}"
  }
  fun all(): List<String> = heard.toList()
}

internal data class Everything(
  val byte: Byte, val short: Short, val int: Int, val long: Long, val uInt: UInt, val float: Float, val double: Double,
  val flag: Boolean, val char: Char, val text: String, val ints: IntArray, val nothing: Coin?,
)

internal typealias Everythings = List<Everything>

@RexcTest internal fun echo(values: Everythings): Everythings = values
@RexcTest internal fun long(text: String): Long = text.toLong()
@RexcTest internal fun halves(text: String): List<String> = text.map(Char::toString)

@RexcTest
internal suspend fun later(value: Int): Int = withContext(Dispatchers.Default) {
  delay(5)
  value + 1
}

@RexcTest internal fun missingClass(): Unit = throw NoClassDefFoundError("Lens")
@RexcTest internal fun edition(): String? = System.getProperty("example.edition")
@RexcTest internal fun quit(): Unit = Runtime.getRuntime().halt(3)

@RexcTest
internal fun failElsewhere() {
  thread(name = "worker") { error("nobody catches this") }.join()
}

@RexcTest
internal fun overflow(depth: Int): Int = overflow(depth + 1) + 1
