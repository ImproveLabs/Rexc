package rexc.test

import io.github.expo.modules.v2.async.AsyncContext
import io.github.expo.modules.v2.testsupport.HermesRuntime
import java.lang.management.ManagementFactory
import kotlin.test.Test
import dev.improve.rexc.RexcHost

/** Rust-to-Kotlin cost per call, beside the same members called from JavaScript (Hermes). */
class BenchmarkTest {
  @Test
  fun `cost per call`() {
    val host = RexcHost.start(RexcTestApp.modules)
    val rust = RustKit.bench(host, 1_000_000)
    println("REXC-BENCH rust: $rust")
    println("REXC-BENCH floor: raw JNI static call %.1fns".format(RustKit.rawFloor(1_000_000)))

    // JVM bytes allocated per Rust call, on the calling (JNI-attached) thread.
    val threads = ManagementFactory.getThreadMXBean() as com.sun.management.ThreadMXBean
    for ((kind, name) in listOf(0 to "add(Int,Int)", 1 to "greet(String)", 2 to "centroid(List<Point>)")) {
      RustKit.loop(host, kind, 50_000) // warm up
      val n = 200_000
      val before = threads.getThreadAllocatedBytes(Thread.currentThread().id)
      RustKit.loop(host, kind, n)
      val after = threads.getThreadAllocatedBytes(Thread.currentThread().id)
      println("REXC-BENCH rust alloc $name: %.1f bytes/call".format((after - before).toDouble() / n))
    }

    // Kotlin calling Rust closures through the lambdas a module holds.
    val handlers = ClosureBench.install(host)
    println("REXC-BENCH closure: ${ClosureBench.run(handlers, 1_000_000)}")
    for (kind in listOf(0, 1, 2, 6, 7, 8)) {
      ClosureBench.loop(handlers, kind, 50_000)
      val n = 200_000
      val before = threads.getThreadAllocatedBytes(Thread.currentThread().id)
      ClosureBench.loop(handlers, kind, n)
      val after = threads.getThreadAllocatedBytes(Thread.currentThread().id)
      println("REXC-BENCH closure alloc kind $kind: %.1f bytes/call".format((after - before).toDouble() / n))
    }

    RexcHost.loadJavaScriptBridge()
    HermesRuntime(AsyncContext(), host.context).use { js ->
      fun timeJs(name: String, call: String, n: Int) {
        val script = """
          (function () {
            const m = expo.modules.RexcTest; const p = [{x:1,y:2},{x:3,y:4}]; let s = 0;
            for (let i = 0; i < 20000; i++) { s += $call; }
            const t0 = Date.now();
            for (let i = 0; i < $n; i++) { s += $call; }
            return String((Date.now() - t0) * 1e6 / $n);
          })()
        """.trimIndent()
        val before = threads.getThreadAllocatedBytes(Thread.currentThread().id)
        val ns = js.evaluate(script).getString()
        val after = threads.getThreadAllocatedBytes(Thread.currentThread().id)
        println("REXC-BENCH js $name: ${ns.toDouble().let { "%.1f".format(it) }}ns/call, JVM alloc %.1f bytes/call".format((after - before).toDouble() / (n + 20000)))
      }
      timeJs("add(Int,Int)", "m.add(i, 1)", 1_000_000)
      timeJs("greet(String)", "m.greet('Rexc').length", 1_000_000)
      timeJs("centroid(List<Point>)", "m.centroid(p).x", 500_000)
      timeJs("counter(get)", "m.counter", 1_000_000)
    }
    host.close()
  }
}
