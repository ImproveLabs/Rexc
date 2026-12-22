package rexc.test

import dev.improve.rexc.RexcHost

/** The Rust test kit (`rust/rexc-android-testkit`): each entry runs Rust code against [RexcHost]. */
object RustKit {
  init {
    // On the desktop JVM the test task names the built library; on Android it is packaged in the APK.
    val path = System.getProperty("rexc.testkit")
    if (path != null) System.load(path) else System.loadLibrary("rexc_android_testkit")
  }

  /** The floor: ns per hand-written JNI static call of [rawAdd] from Rust, no Rexc. */
  @JvmStatic external fun rawFloor(iterations: Int): Double

  @JvmStatic fun rawAdd(a: Int, b: Int): Int = a + b

  /** The floor for a call that hands back a buffer: ns per hand-written JNI static call of [rawBuffer] from Rust. */
  @JvmStatic external fun rawBufferFloor(iterations: Int): Double

  private val rawBuffer: java.nio.ByteBuffer = java.nio.ByteBuffer.allocateDirect(640)

  @JvmStatic fun rawBuffer(): java.nio.ByteBuffer = rawBuffer

  @JvmStatic external fun sync(api: Long, host: Long): String
  @JvmStatic external fun asyncCalls(api: Long, host: Long): String
  @JvmStatic external fun threads(api: Long, host: Long, threads: Int, iterations: Int): String
  @JvmStatic external fun subscribe(api: Long, host: Long): Long
  @JvmStatic external fun received(sink: Long): String
  @JvmStatic external fun unsubscribe(sink: Long)
  @JvmStatic external fun emit(api: Long, host: Long, count: Int): String
  @JvmStatic external fun bench(api: Long, host: Long, iterations: Int): String
  @JvmStatic external fun loop(api: Long, host: Long, kind: Int, iterations: Int): Long
  @JvmStatic external fun drift(api: Long, host: Long, module: String): String
  @JvmStatic external fun clipboard(api: Long, host: Long): String
  @JvmStatic external fun reentrant(api: Long, host: Long): String
  @JvmStatic external fun coexistence(api: Long, host: Long): String
  @JvmStatic external fun sharedRefs(api: Long, host: Long): String
  @JvmStatic external fun keepToken(api: Long, host: Long, name: String): String
  @JvmStatic external fun dropToken(): Boolean
  @JvmStatic external fun surfaceWindow(api: Long, host: Long): String
  @JvmStatic external fun counterSum(api: Long, host: Long): String
  @JvmStatic external fun counterSumUnaided(api: Long): String
  @JvmStatic external fun adderAudience(api: Long, host: Long): String
  fun adderAudience(host: RexcHost) = adderAudience(RexcHost.apiPointer, host.nativePointer)
  @JvmStatic external fun loaded(api: Long, host: Long, name: String): Boolean
  @JvmStatic external fun uptime(api: Long, host: Long): String
  @JvmStatic external fun reaches(api: Long, host: Long): String
  @JvmStatic external fun closures(api: Long, host: Long): String
  @JvmStatic external fun installed(api: Long, host: Long): String
  @JvmStatic external fun installedReplacedDropped(): Boolean
  @JvmStatic external fun changes(api: Long, host: Long): String
  @JvmStatic external fun asyncClosures(api: Long, host: Long): String
  @JvmStatic external fun detachedDropped(): Boolean
  @JvmStatic external fun installBenchClosures(api: Long, host: Long)
  @JvmStatic external fun rawEcho(x: Int): Int
  @JvmStatic external fun values(api: Long, host: Long): String
  fun values(host: RexcHost) = values(RexcHost.apiPointer, host.nativePointer)
  @JvmStatic external fun watchActivities(api: Long, host: Long): Long
  @JvmStatic external fun activityReport(watch: Long, activityId: Int): String
  @JvmStatic external fun unwatchActivities(watch: Long)
  @JvmStatic external fun installReentrant(api: Long, host: Long): Long
  @JvmStatic external fun reentrantLog(handle: Long): String
  @JvmStatic external fun dropReentrant(handle: Long)
  fun installReentrant(host: RexcHost) = installReentrant(RexcHost.apiPointer, host.nativePointer)
  @JvmStatic external fun serviceProcess(api: Long, host: Long): String
  fun serviceProcess(host: RexcHost) = serviceProcess(RexcHost.apiPointer, host.nativePointer)
  @JvmStatic external fun liveAllocations(): Long
  @JvmStatic external fun leakScenario(api: Long, host: Long, scenario: String, times: Int): String
  fun leakScenario(host: RexcHost, scenario: String, times: Int) = leakScenario(RexcHost.apiPointer, host.nativePointer, scenario, times)
  @JvmStatic external fun installNeverHandler(api: Long, host: Long): Long
  fun installNeverHandler(host: RexcHost) = installNeverHandler(RexcHost.apiPointer, host.nativePointer)
  @JvmStatic external fun dropNeverHandler(handle: Long)
  @JvmStatic external fun wakeNever()
  @JvmStatic external fun neverReport(): String
  fun watchActivities(host: RexcHost) = watchActivities(RexcHost.apiPointer, host.nativePointer)

  fun sync(host: RexcHost) = sync(RexcHost.apiPointer, host.nativePointer)
  fun asyncCalls(host: RexcHost) = asyncCalls(RexcHost.apiPointer, host.nativePointer)
  fun threads(host: RexcHost, threads: Int, iterations: Int) = threads(RexcHost.apiPointer, host.nativePointer, threads, iterations)
  fun subscribe(host: RexcHost) = subscribe(RexcHost.apiPointer, host.nativePointer)
  fun emit(host: RexcHost, count: Int) = emit(RexcHost.apiPointer, host.nativePointer, count)
  fun bench(host: RexcHost, iterations: Int) = bench(RexcHost.apiPointer, host.nativePointer, iterations)
  fun loop(host: RexcHost, kind: Int, iterations: Int) = loop(RexcHost.apiPointer, host.nativePointer, kind, iterations)
  fun drift(host: RexcHost, module: String) = drift(RexcHost.apiPointer, host.nativePointer, module)
  fun clipboard(host: RexcHost) = clipboard(RexcHost.apiPointer, host.nativePointer)
  fun reentrant(host: RexcHost) = reentrant(RexcHost.apiPointer, host.nativePointer)
  fun loaded(host: RexcHost, name: String) = loaded(RexcHost.apiPointer, host.nativePointer, name)
  fun uptime(host: RexcHost) = uptime(RexcHost.apiPointer, host.nativePointer)
  fun reaches(host: RexcHost) = reaches(RexcHost.apiPointer, host.nativePointer)
  fun closures(host: RexcHost) = closures(RexcHost.apiPointer, host.nativePointer)
  fun installed(host: RexcHost) = installed(RexcHost.apiPointer, host.nativePointer)
  fun changes(host: RexcHost) = changes(RexcHost.apiPointer, host.nativePointer)
  fun asyncClosures(host: RexcHost) = asyncClosures(RexcHost.apiPointer, host.nativePointer)
  fun installBenchClosures(host: RexcHost) = installBenchClosures(RexcHost.apiPointer, host.nativePointer)
}
