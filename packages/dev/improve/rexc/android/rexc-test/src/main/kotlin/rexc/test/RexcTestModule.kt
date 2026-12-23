package rexc.test

import io.github.expo.modules.v2.JS
import io.github.expo.modules.v2.JavaScriptThrowable
import io.github.expo.modules.v2.jsi.JavaScriptValue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.withTimeoutOrNull
import dev.improve.rexc.RexcCallException
import kotlinx.coroutines.delay
import io.github.expo.modules.v2.module
import rexc.extra.ClipboardModule
import dev.improve.rexc.RexcModule
import dev.improve.rexc.RexcSharedRef
import io.github.expo.modules.v2.SharedRef
import java.lang.ref.WeakReference

class RexcTestError(override val code: String, message: String) : JavaScriptThrowable(message)

/** A plain object a module hands Rust by reference (`SharedRef<Token>`): nothing Rexc or Expo knows. */
class Token(val name: String) {
  override fun toString(): String = "Token($name)"
}

/**
 * The spike's module: one class, written once, that JavaScript (through Expo's unchanged JSI path)
 * and Rust (through the Rexc C ABI) both call - on the one instance Rexc created.
 */
@RexcModule
class RexcTestModule : RexcTestSpec() {
  val starts = AtomicInteger()
  val stops = AtomicInteger()

  /** Counted down when [hang]'s coroutine is cancelled: Rust dropped its future. */
  @Volatile
  var hangCancelled = CountDownLatch(1)

  /** Run by the tick event's hooks and by [blockFor]: what a test does there, such as throw. */
  @Volatile
  var whenObserved: (() -> Unit)? = null

  @Volatile
  var whenUnobserved: (() -> Unit)? = null

  @Volatile
  var whenBlocked: (() -> Unit)? = null

  override fun onTickObserved() {
    starts.incrementAndGet()
    whenObserved?.invoke()
  }

  override fun onTickUnobserved() {
    stops.incrementAndGet()
    whenUnobserved?.invoke()
  }

  // --- Synchronous: primitives in JNI slots ---------------------------------------------------

  override fun add(a: Int, b: Int): Int = a + b

  override fun scale(x: Double, by: Double): Double = x * by

  override fun isEven(n: Long): Boolean = n % 2 == 0L

  // --- Strings and nullables: the buffer in, a slot (String) or the buffer out ------------------

  override fun greet(name: String): String = "Hello, $name"

  override fun maybeGreet(name: String?): String? = name?.let { "Hi, $it" }

  // --- Records, lists, enums and unions: the buffer --------------------------------------------

  override fun centroid(points: List<Point>): Point =
    Point(points.sumOf { it.x } / points.size, points.sumOf { it.y } / points.size)

  override fun describe(mode: Mode, target: Target): String = when (target) {
    is Target.Index -> "${mode.value}:#${target.value}"
    is Target.At -> "${mode.value}:(${target.x},${target.y})"
    Target.None -> "${mode.value}:none"
  }

  override fun pick(index: Int): Target = when {
    index < 0 -> Target.None
    index % 2 == 0 -> Target.Index(index)
    else -> Target.At(index.toDouble(), -index.toDouble())
  }

  // --- Properties -------------------------------------------------------------------------------

  override var counter: Int = 0

  override var attachment: ByteArray? = null

  override val title: String
    get() = "Rexc"

  // --- Async: suspend functions -----------------------------------------------------------------

  override suspend fun doubleLater(x: Int, delayMs: Long): Int {
    delay(delayMs)
    return x * 2
  }

  override suspend fun fail(code: String): Int {
    delay(1)
    throw RexcTestError(code, "failed with $code")
  }

  override suspend fun hang(): Int {
    try {
      awaitCancellation()
    } finally {
      hangCancelled.countDown()
    }
  }

  // --- Async: Promise results and async closures ------------------------------------------------

  override suspend fun tripleLater(x: Int, delayMs: Long): Int {
    delay(delayMs)
    if (x < 0) throw RexcTestError("E_NEGATIVE", "negative $x")
    return x * 3
  }

  override suspend fun awaitClosure(f: RexcAsyncCallback_Int_To_Int_b037e30b585815f1, x: Int, timeoutMs: Long): String = try {
    val value = if (timeoutMs > 0) withTimeoutOrNull(timeoutMs) { f(x) } else f(x)
    value?.toString() ?: "timeout"
  } catch (e: RexcCallException) {
    "error ${e.code}: ${e.message}"
  } catch (e: CancellationException) {
    "cancelled: ${e.message}"
  }

  override suspend fun relay(f: RexcAsyncCallback_Int_To_Int_b037e30b585815f1, x: Int): Int = f(x)

  /** Keeps a suspend lambda to call later, as a long-lived handler would. */
  var asyncHandler: RexcAsyncCallback_Int_To_Int_b037e30b585815f1? = null

  override fun onAsync(handler: RexcAsyncCallback_Int_To_Int_b037e30b585815f1) {
    asyncHandler = handler
  }

  override suspend fun callAsyncHandler(x: Int): String = awaitClosure(checkNotNull(asyncHandler), x, 0)

  override suspend fun awaitText(f: RexcAsyncCallback_String_To_String_2e6bf133a9119d19, text: String): Int = f(text).length

  override fun textLength(f: RexcCallback_String_To_Int_9f953492fb008f95, text: String): Int = f(text)

  // --- Primitive arrays as top-level arguments ----------------------------------------------------

  override fun sumInts(values: IntArray): Long = values.fold(0L) { sum, v -> sum + v }

  override fun sumLongs(values: LongArray): Long = values.sum()

  override fun sumFloats(values: FloatArray): Double = values.fold(0.0) { sum, v -> sum + v }

  override fun sumDoubles(values: DoubleArray): Double = values.sum()

  override fun countTrue(values: BooleanArray): Int = values.count { it }

  override fun scaleAll(label: String, values: DoubleArray, factor: Int): String = "$label:" + values.joinToString(",") { (it * factor).toString() }

  // --- Events -----------------------------------------------------------------------------------

  override fun emitTick(count: Int) {
    onTick(Tick(count, "tick $count", if (count % 2 == 0) Point(count.toDouble(), 0.0) else null))
  }

  override fun echoTick(tick: Tick): Tick {
    onTick(tick)
    return tick.copy(label = tick.label + " echoed")
  }

  override fun threadName(): String = Thread.currentThread().name

  override fun clipboardText(): String? = context.module<ClipboardModule>()?.read()

  // --- Function-typed parameters: a JavaScript function, or a Rust closure (the same lambda type) ----

  @Volatile
  var keyHandler: RexcCallback_KeyEvent_To_Boolean_dc5676acc4f90900? = null

  /** Stores the handler, as a real `onKey` would; it is invoked later, from any thread. */
  // --- Bytes, string maps, and values over the 256 KiB buffer -----------------------------------

  override fun checksum(bytes: ByteArray): Long = bytes.fold(0L) { sum, byte -> sum + (byte.toInt() and 0xff) }

  override fun reversedBytes(bytes: ByteArray): ByteArray = bytes.reversedArray()

  override fun maybeReversed(bytes: ByteArray?): ByteArray? = bytes?.reversedArray()

  override suspend fun maybeReversedLater(bytes: ByteArray?): ByteArray? {
    delay(1)
    return bytes?.reversedArray()
  }

  override fun maybeLists(ints: List<Int>?, longs: List<Long>?, floats: List<Float>?, doubles: List<Double>?, flags: List<Boolean>?): String =
    "$ints $longs $floats $doubles $flags"

  override fun maybeInts(count: Int): List<Int>? = if (count < 0) null else List(count) { it }

  override fun blobSize(blob: Blob): Int = blob.data.size

  override fun makeBlob(name: String, size: Int): Blob = Blob(name, ByteArray(size) { it.toByte() })

  override fun totals(scores: Map<String, List<Int>>): Map<String, Int> = scores.mapValues { it.value.sum() }

  override fun pointCount(points: List<Point>, label: String): String = "$label:${points.size}:${points.lastOrNull()?.x}"

  override fun manyPoints(count: Int): List<Point> = List(count) { Point(it.toDouble(), -it.toDouble()) }

  override fun onKey(handler: RexcCallback_KeyEvent_To_Boolean_dc5676acc4f90900) {
    keyHandler = handler
  }

  override fun pressKey(code: Int): Boolean = keyHandler?.invoke(KeyEvent(code, "key $code")) ?: false

  override fun pressKeyOnThread(code: Int): String {
    var outcome = ""
    val thread = Thread({
      outcome = runCatching { keyHandler?.invoke(KeyEvent(code, "key $code")).toString() }
        .getOrElse { (it as? JavaScriptThrowable)?.code ?: it.toString() }
    }, "rexc-key-thread")
    thread.start()
    thread.join()
    return outcome
  }

  override fun forgetKeyHandler() {
    keyHandler = null
  }

  @Volatile
  var intHandler: RexcCallback_Int_To_Int_8480b96b47989035? = null

  override fun onInt(handler: RexcCallback_Int_To_Int_8480b96b47989035) {
    intHandler = handler
  }

  @Volatile
  var primitiveHandler: RexcCallback_Int_To_Int_8480b96b47989035? = null

  override fun onPrimitive(handler: RexcCallback_Int_To_Int_8480b96b47989035) {
    primitiveHandler = handler
  }

  @Volatile
  var actionHandler: RexcCallback_Unit_To_Unit_95b193c000f0c6df? = null

  override fun onAction(handler: RexcCallback_Unit_To_Unit_95b193c000f0c6df) {
    actionHandler = handler
  }

  @Volatile
  var readyHandler: RexcCallback_Unit_To_Boolean_42fe5526356638d7? = null

  override fun onReady(handler: RexcCallback_Unit_To_Boolean_42fe5526356638d7) {
    readyHandler = handler
  }

  /** A record in and a record out, for `ClosureBench`. */
  @Volatile
  var rekeyHandler: RexcCallback_KeyEvent_To_KeyEvent_e275591670734b31? = null

  override fun onRekey(handler: RexcCallback_KeyEvent_To_KeyEvent_e275591670734b31) {
    rekeyHandler = handler
  }

  override fun pressPrimitive(code: Int): Int = primitiveHandler?.invoke(code) ?: -1

  override fun primitives(
    f: RexcCallback_Int_To_Int_8480b96b47989035,
    mix: RexcCallback_Int_Long_Float_Double_Boolean_To_Double_3560b0ce84fd3d56,
    action: RexcCallback_Unit_To_Unit_95b193c000f0c6df,
    floatOf: RexcCallback_Long_To_Float_8f1142fcb3bcb35d,
    test: RexcCallback_Double_To_Boolean_a89a0ec07f44f7f4,
  ): String {
    action()
    return listOf(
      f.invoke(f.invoke(-21)),
      mix.invoke(-3, Long.MIN_VALUE + 1, -1.5f, 2.25, true),
      floatOf(-(1L shl 40)),
      test(-0.0),
      test(Double.NaN),
    ).joinToString(" ")
  }

  override fun twice(f: RexcCallback_Int_To_Int_8480b96b47989035, x: Int): Int = f(f(x))

  override fun mapPoints(points: List<Point>, transform: RexcCallback_Point_To_Point_ce0cacf2f1a14f91): List<Point> = points.map { transform(it) }

  override fun each(labels: List<String>, visit: RexcCallback_Int_String_To_Unit_bc24f2daa2f187c2): Int {
    labels.forEachIndexed { index, label -> visit(index, label) }
    return labels.size
  }

  override fun spread(join: RexcCallback_Int_Long_Double_Boolean_String_Float_ListInt_Poi_024055375f3b72a2): String =
    join(1, 2L, 3.5, true, "five", 6.5f, listOf(7), Point(8.0, 9.0))

  // --- JavaScript-only: a JSI handle, so it stays @JS; it still runs on the same instance --------

  @JS
  fun kindOf(value: JavaScriptValue): String = "${value.kind()}:counter=$counter"

  @JS
  fun bump(): Int = ++counter

  // Capabilities a consumer needs that had no test (CoexistenceTest): a union and a ByteArray through a closure, and
  // blocking calls on one instance from two threads at once.

  override fun mapTarget(target: Target, transform: RexcCallback_Target_To_Target_03c0f92f02b6478d): Target = transform(target)

  /** The sum of what [visit] returns, called `times` times: Rust borrows the bytes and the name for each call. */
  override fun visitBlob(bytes: ByteArray, name: String, times: Int, visit: RexcCallback_ByteArray_String_Int_To_Int_963b1b97e23f5344): Int {
    var sum = 0
    for (index in 0 until times) sum += visit(bytes, name, index)
    return sum
  }

  override fun mapBytes(bytes: ByteArray, transform: RexcCallback_ByteArray_To_ByteArray_2cfb3f499524da99): ByteArray = transform(bytes)

  override fun failNow(code: String): Int = throw RexcTestError(code, "failed now with $code")

  override fun failPlain(message: String): Int = throw IllegalStateException(message)

  // --- Platform objects: SharedRef<T> in either direction (SharedRefTest; DESIGN.md, "Platform objects") ---------

  /** The last token [makeToken] made, weakly: whether Rust's reference keeps it alive. */
  @Volatile
  var lastToken: WeakReference<Token>? = null

  override fun makeToken(name: String): SharedRef<Token> = RexcSharedRef(Token(name).also { lastToken = WeakReference(it) })

  override suspend fun tokenLater(name: String): SharedRef<Token> {
    kotlinx.coroutines.yield()
    return makeToken(name)
  }

  override fun maybeToken(name: String?): SharedRef<Token>? = name?.let { RexcSharedRef(Token(it)) }

  override fun tokenName(token: SharedRef<Token>?): String = token?.ref?.name ?: "none"

  override fun withToken(name: String, use: RexcCallback_SharedRefrexctestToken_To_String_3dfb66531007a9f3): String = use(RexcSharedRef(Token(name)))

  override fun fromClosure(make: RexcCallback_Unit_To_SharedRefAny_b5f5436c70994dcc): String = make()?.ref?.let { "${it.javaClass.simpleName}:$it" } ?: "null"

  override fun emitToken(name: String) {
    onToken(RexcSharedRef(Token(name)))
  }

  @Volatile
  private var held: SharedRef<Any>? = null

  override fun hold(value: SharedRef<Any>?) {
    held = value
  }

  override fun held(): SharedRef<Any>? = held

  override fun describeObject(value: SharedRef<Any>): String = "${value.ref.javaClass.simpleName}:${value.ref}"

  override var currentToken: SharedRef<Token>? = null

  private val inside = AtomicInteger()
  private val peak = AtomicInteger()

  override fun blockFor(ms: Int): Int {
    peak.accumulateAndGet(inside.incrementAndGet(), ::maxOf)
    try {
      whenBlocked?.invoke()
      Thread.sleep(ms.toLong())
    } finally {
      inside.decrementAndGet()
    }
    return peak.get()
  }

  // --- Installed closures: the Spec holds them; this class writes no field and no bindX ----------

  override fun hasProfiles(): Boolean = profilesOrNull != null

  override fun createProfile(code: Int, name: String): Boolean = profiles.create(KeyEvent(code, name))

  override fun releaseProfile(id: Long) = profiles.release(id)

  override fun hasInstalledInt(): Boolean = installedIntOrNull != null

  override fun callInstalledInt(x: Int): Int = installedInt(x)
}
