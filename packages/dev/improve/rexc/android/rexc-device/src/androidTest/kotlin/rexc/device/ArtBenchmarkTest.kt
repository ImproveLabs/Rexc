package rexc.device

import android.os.Build
import android.os.Debug
import android.os.SystemClock
import android.util.Log
import kotlin.test.Test
import kotlin.test.assertTrue
import dev.improve.rexc.RexcHost
import rexc.test.ClosureBench
import rexc.test.RustKit

/**
 * Cost per call on ART, both directions, beside their floors. Every series runs [ROUNDS] rounds of
 * [CALLS] calls after a warm-up and is reported as median and min ns per call (the headset's thermal
 * state moves single rounds), plus JVM bytes allocated per call. Lines are logged under RexcBench.
 */
class ArtBenchmarkTest {
  private fun log(line: String) {
    Log.i("RexcBench", line)
    println("RexcBench $line")
  }

  @Suppress("DEPRECATION") // Debug's per-thread allocation counters are deprecated but still count on ART.
  private fun allocatedBytes(block: () -> Unit): Long {
    Debug.startAllocCounting()
    Debug.resetThreadAllocSize()
    block()
    val bytes = Debug.getThreadAllocSize().toLong()
    Debug.stopAllocCounting()
    return bytes
  }

  private class Series(val name: String, val run: (Int) -> Unit) {
    val nanos = ArrayList<Double>()
    var bytesPerCall = 0.0
  }

  private fun report(series: Series) {
    val sorted = series.nanos.sorted()
    val median = if (sorted.size % 2 == 1) sorted[sorted.size / 2] else (sorted[sorted.size / 2 - 1] + sorted[sorted.size / 2]) / 2
    log(
      "%-34s median %8.1f ns  min %8.1f ns  rounds %d  alloc %.1f B/call  all %s".format(
        series.name, median, sorted.first(), sorted.size, series.bytesPerCall,
        series.nanos.joinToString(",") { "%.0f".format(it) },
      ),
    )
  }

  @Test
  fun costPerCallOnArt() {
    log("device=${Build.MANUFACTURER} ${Build.MODEL} sdk=${Build.VERSION.SDK_INT} abi=${Build.SUPPORTED_ABIS.first()}")
    RexcHost.start(RexcDeviceApp.modules).use { host ->
      val handlers = ClosureBench.install(host)
      val all = listOf(
        Series("rust->kotlin add(Int,Int)") { n -> RustKit.loop(host, 0, n) },
        Series("rust->kotlin counter (property get)") { n -> RustKit.loop(host, 3, n) },
        Series("rust->kotlin greet(String)") { n -> RustKit.loop(host, 1, n) },
        Series("rust->kotlin centroid(List<Point>)") { n -> RustKit.loop(host, 2, n) },
        Series("rust->kotlin add via try_get() per call") { n -> RustKit.loop(host, 4, n) },
        Series("floor: raw JNI static call from Rust") { n -> RustKit.rawFloor(n) },
        Series("rust->kotlin frame() -> RexcBuffer") { n -> RustKit.loop(host, 5, n) },
        Series("rust->kotlin frame() + view per call") { n -> RustKit.loop(host, 6, n) },
        Series("floor: raw JNI call returning a buffer") { n -> RustKit.rawBufferFloor(n) },
        Series("kotlin->rust primitive onInt (Int)->Int") { n -> ClosureBench.loop(handlers, 0, n) },
        Series("kotlin->rust primitive onPrimitive (Int)->Int") { n -> ClosureBench.loop(handlers, 3, n) },
        Series("kotlin->rust primitive Action ()->Unit") { n -> ClosureBench.loop(handlers, 4, n) },
        Series("kotlin->rust primitive Ready ()->Boolean") { n -> ClosureBench.loop(handlers, 5, n) },
        Series("kotlin->rust installed cached (Int)->Int") { n -> ClosureBench.loop(handlers, 6, n) },
        Series("kotlin->rust installed getter (Int)->Int") { n -> ClosureBench.loop(handlers, 7, n) },
        Series("kotlin->rust closure (KeyEvent)->Boolean") { n -> ClosureBench.loop(handlers, 1, n) },
        Series("kotlin->rust closure (KeyEvent)->KeyEvent") { n -> ClosureBench.loop(handlers, 8, n) },
        Series("floor: static external fun (I)I") { n -> ClosureBench.loop(handlers, 2, n) },
      )
      for (series in all) {
        series.run(WARMUP)
        series.bytesPerCall = allocatedBytes { series.run(ALLOC_CALLS) }.toDouble() / ALLOC_CALLS
      }
      // Rounds interleave the series, so a thermal or scheduling change spreads over all of them.
      repeat(ROUNDS) {
        for (series in all) {
          if (series.name == "floor: raw JNI static call from Rust") {
            // Timed inside Rust: the floors return ns per call.
            series.nanos += RustKit.rawFloor(CALLS)
          } else if (series.name == "floor: raw JNI call returning a buffer") {
            series.nanos += RustKit.rawBufferFloor(CALLS)
          } else {
            val start = SystemClock.elapsedRealtimeNanos()
            series.run(CALLS)
            series.nanos += (SystemClock.elapsedRealtimeNanos() - start).toDouble() / CALLS
          }
        }
      }
      all.forEach(::report)
      // A primitive `fun interface` boxes nothing: its arguments start at 4096, past the JVM's cache of small Integers;
      // one with nothing in and nothing or a Boolean out allocates nothing either.
      val primitive = all.single { it.name == "kotlin->rust primitive onPrimitive (Int)->Int" }
      assertTrue(primitive.bytesPerCall < 1.0, "the primitive closure path allocated ${primitive.bytesPerCall} bytes per call")
      for (name in listOf(
        "kotlin->rust primitive onInt (Int)->Int", "kotlin->rust primitive Action ()->Unit",
        "kotlin->rust primitive Ready ()->Boolean", "kotlin->rust installed cached (Int)->Int",
        "kotlin->rust installed getter (Int)->Int",
      )) {
        val bytes = all.single { it.name == name }.bytesPerCall
        assertTrue(bytes < 1.0, "$name allocated $bytes bytes per call")
      }
      // A record in allocates nothing either: the thread keeps its record writer. A record out is at least the record.
      val record = all.single { it.name == "kotlin->rust closure (KeyEvent)->Boolean" }.bytesPerCall
      assertTrue(record < 1.0, "the record closure path allocated $record bytes per call")
      assertTrue(all.single { it.name == "kotlin->rust closure (KeyEvent)->KeyEvent" }.bytesPerCall >= 16.0, "a returned record allocated nothing: the measure is broken")
      assertTrue(all.all { it.nanos.size == ROUNDS })
    }
  }

  private companion object {
    const val ROUNDS = 7
    const val CALLS = 500_000
    const val WARMUP = 100_000
    const val ALLOC_CALLS = 100_000
  }
}
