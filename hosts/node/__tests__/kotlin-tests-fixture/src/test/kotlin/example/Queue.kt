package example

import dev.improve.rexc.testing.PostedTasks
import dev.improve.rexc.testing.RexcTest

/** What waits for the thread that a test stands in for. */
@RexcTest
internal class Queue {
  private val posted = PostedTasks()
  private val ran = mutableListOf<Int>()

  fun add(number: Int) = posted.post { ran += number }
  /** Posts another one once it runs. */
  fun addTwice(number: Int) = posted.post(Runnable { ran += number; add(number + 1) })
  fun waiting(): Int = posted.count
  fun run() = posted.run()
  fun ran(): List<Int> = ran.toList()
}

internal class Closed(val code: String) : Exception("the shop is closed")
@RexcTest internal fun closed(): Unit = throw Closed("ERR_CLOSED")
