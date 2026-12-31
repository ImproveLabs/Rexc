package example.board

import android.Manifest
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import androidx.test.platform.app.InstrumentationRegistry
import dev.improve.rexc.testing.RexcTest
import dev.improve.rexc.testing.colors
import dev.improve.rexc.testing.drawn
import dev.improve.rexc.testing.launch
import dev.improve.rexc.testing.onMain
import dev.improve.rexc.testing.png
import dev.improve.rexc.testing.waitForFrame
import dev.improve.rexc.testing.waitUntil
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

private val instrumentation get() = InstrumentationRegistry.getInstrumentation()

/** The activity on the screen, and the taps that it told of. */
@RexcTest
internal class ShownBoard : AutoCloseable {
  private val activity = launch<BoardActivity>()
  private val taps = LinkedBlockingQueue<Int>()

  init {
    onMain { activity.onTap = { taps += it } }
    waitForFrame()
  }

  fun size(): List<Int> = onMain { listOf(activity.halves.width, activity.halves.height) }
  fun colors(columns: Int, rows: Int): List<List<String>> = activity.halves.drawn().colors(columns, rows)
  fun picture(): String = activity.halves.drawn().png()
  fun tapSoon(milliseconds: Long) {
    Handler(Looper.getMainLooper()).postDelayed({ activity.halves.performClick() }, milliseconds)
  }
  fun nextTap(): Int = checkNotNull(taps.poll(5, TimeUnit.SECONDS)) { "no tap" }
  fun waitForTaps(count: Int) = waitUntil("$count taps") { activity.taps == count }

  override fun close() {
    onMain { activity.finish() }
    Closed.count++
  }
}

@RexcTest internal object Closed { var count = 0 }

@RexcTest internal fun processId(): Int = android.os.Process.myPid()
@RexcTest internal fun appPackage(): String = instrumentation.targetContext.packageName
@RexcTest internal fun isMain(): Boolean = Looper.myLooper() == Looper.getMainLooper()
@RexcTest internal fun isMainInOnMain(): Boolean = onMain(::isMain)
@RexcTest internal fun argument(name: String): String? = InstrumentationRegistry.getArguments().getString(name)
@RexcTest internal fun canUseCamera(): Boolean =
  instrumentation.targetContext.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

@RexcTest internal fun refuse(): Unit = throw IllegalStateException("not now")
@RexcTest internal fun refuseOnMain(): Unit = onMain { throw IllegalStateException("not on main") }
@RexcTest internal fun waitForNothing(): Unit = waitUntil("nothing", 100) { false }
@RexcTest internal fun failOnMain() {
  Handler(Looper.getMainLooper()).post { error("a task failed") }
  Thread.sleep(10_000)
}
@RexcTest internal fun failElsewhere() {
  Thread { error("nobody catches this") }.apply { start() }.join()
}
@RexcTest internal fun abort() {
  android.system.Os.kill(android.os.Process.myPid(), android.system.OsConstants.SIGABRT)
  Thread.sleep(10_000)
}
