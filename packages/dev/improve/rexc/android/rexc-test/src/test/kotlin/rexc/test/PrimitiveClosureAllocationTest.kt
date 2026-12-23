package rexc.test

import java.lang.management.ManagementFactory
import kotlin.test.Test
import kotlin.test.assertTrue
import dev.improve.rexc.RexcHost

/**
 * A Rust closure behind a primitive `fun interface` (the generated closure types of `onInt` and `onPrimitive`
 * `(Int) -> Int`, `onAction` `() -> Unit` and `onReady` `() -> Boolean`) allocates nothing per call on the JVM, and
 * neither does one that takes a record (`onKey`, `(KeyEvent) -> Boolean`), which goes through the buffer: one that
 * returns a record (`onRekey`) allocates that record. The ART suite asserts the same on a device (`ArtBenchmarkTest`).
 */
class PrimitiveClosureAllocationTest {
  @Test
  fun `a primitive fun interface calls Rust with nothing allocated`() {
    RexcHost.start(RexcTestApp.modules).use { host ->
      val handlers = ClosureBench.install(host)
      val threads = ManagementFactory.getThreadMXBean() as com.sun.management.ThreadMXBean
      fun bytesPerCall(kind: Int): Double {
        ClosureBench.loop(handlers, kind, 200_000) // warm up: the JIT compiles the loop and the lambda
        val n = 100_000
        val before = threads.getThreadAllocatedBytes(Thread.currentThread().id)
        ClosureBench.loop(handlers, kind, n)
        return (threads.getThreadAllocatedBytes(Thread.currentThread().id) - before).toDouble() / n
      }
      val int = bytesPerCall(0)
      val primitive = bytesPerCall(3)
      val action = bytesPerCall(4)
      val ready = bytesPerCall(5)
      val installedCached = bytesPerCall(6)
      val installedGetter = bytesPerCall(7)
      val record = bytesPerCall(1)
      val returned = bytesPerCall(8)
      println(
        ("REXC-BENCH closure alloc: onInt (Int)->Int %.2f B/call, onPrimitive (Int)->Int %.2f B/call, ()->Unit %.2f B/call, " +
          "()->Boolean %.2f B/call, installed cached %.2f B/call, installed getter %.2f B/call, onKey (KeyEvent)->Boolean %.2f B/call, " +
          "onRekey (KeyEvent)->KeyEvent %.2f B/call")
          .format(int, primitive, action, ready, installedCached, installedGetter, record, returned),
      )
      // Below one byte a call: a stray allocation of the measuring itself, never one per call.
      assertTrue(int < 1.0, "the onInt path allocated $int bytes per call")
      assertTrue(primitive < 1.0, "the primitive path allocated $primitive bytes per call")
      assertTrue(action < 1.0, "the () -> Unit path allocated $action bytes per call")
      assertTrue(ready < 1.0, "the () -> Boolean path allocated $ready bytes per call")
      assertTrue(installedCached < 1.0, "the installed cached path allocated $installedCached bytes per call")
      assertTrue(installedGetter < 1.0, "the installed getter path allocated $installedGetter bytes per call")
      // Stage S7 (BufferedFunction) calls non-primitive record closures straight over the thread's BinaryBuffer with no
      // `Object[]` or `FunctionN` wrapper, and the thread keeps the record writer (`RecordBuffers`).
      assertTrue(record < 1.0, "the onKey Stage S7 buffered path allocated $record bytes per call")
      // Only the result: the `KeyEvent` (24 bytes) and its name, a String (24) over its bytes (24), which Kolibri copies
      // out of the buffer through an array of its own (24). A record reader for each call would be 16 more.
      assertTrue(returned in 24.0..97.0, "the onRekey path allocated $returned bytes per call")
    }
  }
}
