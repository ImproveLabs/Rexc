package example

import dev.improve.rexc.testing.RexcTest

/** A meter, and what its listener was told. */
@RexcTest
internal class HeardMeter(step: Int) {
  private val heard = mutableListOf<Int>()
  private val meter = Meter(step, object : Meter.Listener {
    override fun stepped(count: Int) {
      heard += count
    }
  })

  fun feed(amount: Int) = meter.feed(amount)
  fun heard(): List<Int> = heard.toList()
}

@RexcTest internal fun edition(): String? = System.getProperty("example.edition")
/** What android.jar's classes do in a unit test without Robolectric. */
@RexcTest internal fun elapsed(): Long = android.os.SystemClock.elapsedRealtime()
@RexcTest internal fun canRunRobolectric(): Boolean = runCatching { org.robolectric.RuntimeEnvironment.getApplication() }.getOrNull() != null
