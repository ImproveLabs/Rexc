package rexc.test

import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import dev.improve.rexc.RexcHost

/** ByteArray, string maps, and arguments and results over Expo's 256 KiB buffer, from Rust. */
class ValuesTest {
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
  fun `Rust passes bytes and maps and values over the buffer capacity`() {
    val report = RustKit.values(host)
    println(report)
    val lines = report.lines()
    fun line(prefix: String) = lines.single { it.startsWith(prefix) }.removePrefix(prefix).trim()

    assertEquals("258", line("checksum:"))
    assertEquals("7000000", line("checksum 1 MB:"))
    assertEquals("500000500000", line("sumInts 1M:"))
    assertEquals("${Long.MAX_VALUE / 2 - 2}", line("sumLongs:"))
    assertEquals("-0.25", line("sumFloats:"))
    assertEquals("3.75", line("sumDoubles:"))
    assertEquals("3", line("countTrue:"))
    assertEquals("0", line("sumInts empty:"))
    assertEquals("\"x:2.0,5.0\"", line("scaleAll:"))
    assertEquals("[3, 2, 1]", line("reversed:"))
    assertEquals("true", line("reversed 1 MB:"))
    assertEquals("Some([3, 2, 1])", line("maybeReversed:"))
    assertEquals("Some([])", line("maybeReversed empty:"))
    assertEquals("None", line("maybeReversed none:"))
    assertEquals("true", line("maybeReversed 1 MB:"))
    assertEquals("Some([2, 1])", line("maybeReversedLater:"))
    assertEquals("None", line("maybeReversedLater none:"))
    assertEquals("None, Some([7]), None", line("attachment:"))
    assertEquals("\"[1, 2] [3] [0.5] [1.5] [true, false]\"", line("maybeLists:"))
    assertEquals("\"null null null null null\"", line("maybeLists none:"))
    assertEquals("Some([0, 1, 2])", line("maybeInts:"))
    assertEquals("None", line("maybeInts none:"))
    assertEquals("1000", line("blobSize:"))
    assertEquals("(\"m\", [0, 1, 2, 3, 4])", line("makeBlob:"))
    assertEquals("[(\"a\", 3), (\"b\", 0)]", line("totals:"))
    assertEquals("\"big:40000:39999.0\"", line("pointCount 640 KB:"))
    assertEquals("(40000, Some((39999.0, -39999.0)))", line("manyPoints 640 KB:"))
    assertEquals("\"small:2:1.0\"", line("after:"))
    assertEquals("300007", line("greet 300 KB:"))
    assertEquals("true", line("greet emoji+nul:"))
  }
}
