package example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.View
import dev.improve.rexc.testing.RexcTest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.robolectric.RuntimeEnvironment

internal data class Edges(val left: Int, val top: Int, val right: Int, val bottom: Int)

private fun Rect.edges() = Edges(left, top, right, bottom)

@RexcTest(robolectric = true)
internal fun partOf(of: Edges, share: Float): Edges = part(Rect(of.left, of.top, of.right, of.bottom), share).edges()

@RexcTest
internal fun bundled(values: Map<String, Int>): Map<String, Int> {
  val bundle = Bundle().apply { for ((name, value) in values) putInt(name, value) }
  return bundle.keySet().associateWith { bundle.getInt(it) }
}

/** A picture that is laid out, again and again. */
@RexcTest
internal class PlacedPicture(share: Float) : AutoCloseable {
  private val context = RuntimeEnvironment.getApplication()
  private val picture = View(context)
  private val placed = Placed(context, picture, share)

  fun layOut(width: Int, height: Int): Edges {
    fun exactly(size: Int) = View.MeasureSpec.makeMeasureSpec(size, View.MeasureSpec.EXACTLY)
    placed.measure(exactly(width), exactly(height))
    placed.layout(0, 0, width, height)
    return Edges(picture.left, picture.top, picture.right, picture.bottom)
  }

  override fun close() {
    Counted.closed++
  }
}

internal object Counted {
  @RexcTest var posted = 0
  @RexcTest var closed = 0
}

@RexcTest internal fun post() {
  Handler(Looper.getMainLooper()).post { Counted.posted++ }
}
@RexcTest internal fun postFailure() {
  Handler(Looper.getMainLooper()).post { error("a task failed") }
}
@RexcTest internal fun isMain(): Boolean = Looper.myLooper() == Looper.getMainLooper()
@RexcTest internal suspend fun afterMain(milliseconds: Long): Boolean = withContext(Dispatchers.Default) {
  withContext(Dispatchers.Main) {
    delay(milliseconds)
    isMain()
  }
}
@RexcTest internal fun refuse(): Unit = throw IllegalStateException("not now")
@RexcTest internal fun quit(): Unit = Runtime.getRuntime().halt(3)
@RexcTest internal fun failElsewhere() {
  Thread { error("nobody catches this") }.apply { start() }.join()
}
@RexcTest internal fun greeting(): String = RuntimeEnvironment.getApplication().getString(R.string.greeting)
/** What robolectric.properties asks for. */
@RexcTest internal fun setup(): List<String> =
  listOf("${Build.VERSION.SDK_INT}", RuntimeEnvironment.getQualifiers(), "${drawn()}")

/** Only native graphics draw. */
private fun drawn(): Boolean {
  val bitmap = Bitmap.createBitmap(2, 2, Bitmap.Config.ARGB_8888)
  Canvas(bitmap).drawColor(Color.RED)
  return bitmap.getPixel(1, 1) == Color.RED
}
