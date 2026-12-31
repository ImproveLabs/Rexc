package example

import dev.improve.rexc.testing.RexcTest

enum class Coin { Penny, Dime, Dollar }

internal data class Price(val coins: Map<Coin, Int>, val note: String?, val parts: List<Price> = emptyList())

class EmptyTill(message: String, cause: Throwable) : IllegalStateException(message, cause)

/** Counts what is paid until it is closed. */
@RexcTest
internal class Till(private val limit: Int) : AutoCloseable {
  var paid = 0
    private set
  internal var label: String? = null

  /** What is paid by now. */
  fun pay(price: Price): Int {
    require(price.coins.isNotEmpty()) { "nothing to pay" }
    paid += price.coins.values.sum() + price.parts.sumOf { it.coins.values.sum() }
    check(paid <= limit) { "more than $limit" }
    return paid
  }

  fun refund(): Int = try {
    error("no coins")
  } catch (error: IllegalStateException) {
    throw EmptyTill("can't refund", error)
  }

  fun next(): Till = Till(limit - paid)
  fun same(other: Till): Boolean = this === other

  private fun secret() = limit

  override fun close() {
    Tills.closed += label
  }
}

internal object Tills {
  internal val closed = mutableListOf<String?>()

  @RexcTest
  fun labels(): List<String?> = closed.toList()
}

internal class Shop {
  companion object {
    @RexcTest
    internal fun open(names: Set<String>): List<Till> = names.sorted().map { Till(10).apply { label = it } }
    fun unopened() = Any()
  }
}
