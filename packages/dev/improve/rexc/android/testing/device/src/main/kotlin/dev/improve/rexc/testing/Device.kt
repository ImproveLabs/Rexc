/** What device tests need again and again. All of it is called from where calls run, which isn't the main thread. */
package dev.improve.rexc.testing

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.view.Choreographer
import android.view.View
import java.io.ByteArrayOutputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

internal lateinit var device: Instrumentation

private val launched = mutableListOf<Activity>()

/**
 * What `block` answers on the main thread. What it throws rejects the call, while in `Instrumentation.runOnMainSync` it would end
 * the process.
 */
public fun <T> onMain(block: () -> T): T {
  if (Looper.myLooper() == Looper.getMainLooper()) return block()
  var result: Result<T>? = null
  val done = CountDownLatch(1)
  Handler(Looper.getMainLooper()).post {
    result = runCatching(block)
    done.countDown()
  }
  done.await()
  return checkNotNull(result).getOrThrow()
}

private const val PATIENCE = 5_000L
private const val STEP = 8L

/** Looks on the main thread, again and again, until `find` answers something. `what` is for the error when it doesn't in time. */
public fun <T : Any> waitFor(what: String, milliseconds: Long = PATIENCE, find: () -> T?): T {
  notOnMain()
  val end = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(milliseconds)
  while (true) {
    onMain(find)?.let { return it }
    if (System.nanoTime() >= end) throw TimeoutException("$what: not within $milliseconds ms")
    Thread.sleep(STEP)
  }
}

/** Looks on the main thread, again and again, until `condition` is true. */
public fun waitUntil(what: String, milliseconds: Long = PATIENCE, condition: () -> Boolean) {
  waitFor(what, milliseconds) { if (condition()) Unit else null }
}

/** Waits until the main thread has laid out and drawn a frame that begins after this call. */
public fun waitForFrame() {
  notOnMain()
  val drawn = CountDownLatch(1)
  // Views are laid out and drawn after the callbacks of a frame, and before the next message.
  onMain { Choreographer.getInstance().postFrameCallback { Handler(Looper.getMainLooper()).post(drawn::countDown) } }
  if (!drawn.await(PATIENCE, TimeUnit.MILLISECONDS)) throw TimeoutException("no frame within $PATIENCE ms: is the screen on?")
}

private fun notOnMain() = check(Looper.myLooper() != Looper.getMainLooper()) { "this would wait for the main thread on the main thread" }

/** Starts an activity of the app under test, or of the test's own manifest, and waits until it is there. It ends with the client. */
public inline fun <reified A : Activity> launch(noinline intent: Intent.() -> Unit = {}): A = launch(A::class.java, intent)

public fun <A : Activity> launch(type: Class<A>, intent: Intent.() -> Unit = {}): A {
  notOnMain()
  val start = Intent(device.targetContext, type).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK).apply(intent)
  return checkNotNull(type.cast(device.startActivitySync(start))).also(launched::add)
}

/** The next client of a shared process finds none of them. */
internal fun finishLaunched() {
  if (launched.isEmpty()) return
  onMain { for (activity in launched) activity.finish() }
  launched.clear()
  device.waitForIdleSync()
}

/** What the view draws in software. A surface or a texture in it, which the system composes, stays empty. */
public fun View.drawn(): Bitmap = onMain {
  check(width > 0 && height > 0) { "the view is $width by $height: it isn't laid out" }
  Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).also { draw(Canvas(it)) }
}

/** The colour in the middle of each cell of a grid over the picture, by row: `#ff0000`, or `#ff000080` where it isn't opaque. */
public fun Bitmap.colors(columns: Int, rows: Int): List<List<String>> = List(rows) { row ->
  List(columns) { column ->
    val color = getPixel((2 * column + 1) * width / (2 * columns), (2 * row + 1) * height / (2 * rows))
    val alpha = color ushr ALPHA
    "#%06x".format(color and RGB) + if (alpha == OPAQUE) "" else "%02x".format(alpha)
  }
}

private const val ALPHA = 24
private const val RGB = 0xffffff
private const val OPAQUE = 0xff

/** The whole picture, as a PNG in base64. */
public fun Bitmap.png(): String {
  val bytes = ByteArrayOutputStream()
  check(compress(Bitmap.CompressFormat.PNG, 100, bytes)) { "the picture can't be written as a PNG" }
  return Base64.encodeToString(bytes.toByteArray(), Base64.NO_WRAP)
}
