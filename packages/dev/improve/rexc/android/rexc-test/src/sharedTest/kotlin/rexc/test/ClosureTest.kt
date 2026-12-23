package rexc.test

import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue
import dev.improve.rexc.RexcCallException
import dev.improve.rexc.RexcHost

/**
 * Closure parameters from Rust: `onKey(handler: RexcCallback_KeyEvent_To_Boolean_dc5676acc4f90900)`, the generated `fun interface`
 * `(KeyEvent) -> Boolean`, takes a Rust `Closure`, and the module gets the same object a JavaScript
 * function arrives as. Runs on the desktop JVM and on ART.
 */
class ClosureTest {
  private lateinit var host: RexcHost

  @BeforeTest
  fun start() {
    host = RexcHost.start(RexcTestApp.modules)
  }

  @AfterTest
  fun stop() {
    host.close()
  }

  @Test
  fun `Rust closures stand in for Kotlin lambdas and run inline on the invoking thread`() {
    val report = RustKit.closures(host)
    println(report)
    val lines = report.lines()
    fun line(prefix: String) = lines.single { it.startsWith(prefix) }.removePrefix(prefix).trim()

    assertEquals("()", line("onKey:"))
    assertEquals("true", line("pressKey(4):"))
    assertEquals("false", line("pressKey(3):"))
    assertEquals("true", line("inline on the caller's thread:"))
    // Stored, then called later from another thread.
    assertEquals("\"true\"", line("pressKeyOnThread(6):"))
    assertEquals("true", line("ran on Kotlin's thread:"))
    // Rust dropped the closure: an error, never a crash or a hang.
    assertEquals("Err(ERR_REXC_CLOSURE_DROPPED)", line("after drop pressKey(2):"))
    assertEquals("\"ERR_REXC_CLOSURE_DROPPED\"", line("after drop pressKeyOnThread(2):"))
    // A panic in the closure: a coded Kotlin exception.
    assertTrue(line("panic pressKey(1):").startsWith("Err(\"ERR_REXC_PANIC: boom 1"), report)
    assertEquals("\"ERR_REXC_PANIC\"", line("panic pressKeyOnThread(1):"))
    assertEquals("true", line("jni in buffered closure:"))
    assertEquals("true", line("jni in slot closure:"))
    assertEquals("true", line("emoji error roundtrip:"))
    // The closure calls back into the module while Kotlin is inside the call that invoked it.
    assertEquals("25", line("twice(add 10, 5):"))
    // A buffered call inside a closure inside a buffered call: both buffers intact.
    assertEquals("[Point { x: 10.0, y: 10.0 }, Point { x: 20.0, y: 30.0 }]", line("mapPoints:"))
    assertEquals("2 [\"0:a\", \"1:b\"]", line("each:"))
    assertEquals("\"1 2 3.5 true five 6.5 [7] (8, 9)\"", line("spread:"))
    // Borrowed bytes and text stay as Kotlin wrote them while the closure calls back into Kotlin.
    for (size in listOf(0, 1_000, 200_000, 300_000)) assertEquals("6", line("visitBlob $size:"))
    assertEquals("true", line("detached pressKey(9):"))
    // Primitive `fun interface`s: every kind through its slot, a negative zero and a NaN by their bits.
    assertEquals("\"-84 98.75 -0.5 true false\" actions=1", line("primitives:"))
    // One whose Rust closure was dropped throws as a lambda does.
    val dropped = assertFailsWith<RexcCallException> {
      (host.instance("RexcTest") as RexcTestModule).primitiveHandler!!.invoke(1)
    }
    assertEquals("ERR_REXC_CLOSURE_DROPPED", dropped.code)

    // A detached closure lives until Kotlin lets go of the lambda; then Rust's box is dropped.
    assertTrue(!RustKit.detachedDropped())
    (host.instance("RexcTest") as RexcTestModule).forgetKeyHandler()
    val deadline = System.nanoTime() + 10_000_000_000
    while (!RustKit.detachedDropped() && System.nanoTime() < deadline) {
      System.gc()
      System.runFinalization()
      Thread.sleep(20)
    }
    assertTrue(RustKit.detachedDropped(), "the detached closure was not dropped after Kotlin let go")
  }
}
