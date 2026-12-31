package dev.improve.rexc.testing

import java.util.concurrent.TimeUnit
import org.junit.runner.JUnitCore
import org.junit.runners.model.FrameworkMethod
import org.junit.runners.model.TestClass
import org.robolectric.RobolectricTestRunner
import org.robolectric.shadows.ShadowLooper

/**
 * The `main` for `@RexcTest(robolectric = true)`: serves on the main thread of Robolectric, as the body of one of its tests.
 * `robolectric.properties` configures it, as for any other test in the package of `commands`.
 */
public fun serveRobolectric(commands: Class<out RexcTestCommands>) {
  endOnUncaught()
  try {
    // Another test in a shared process gets another application, looper and handles, as with JUnit. Statics stay.
    do {
      val failure = JUnitCore().run(Runner(commands)).failures.firstOrNull()
      if (failure != null) crash("main", failure.exception)
    } while (isShared)
  } catch (error: NoClassDefFoundError) {
    throw IllegalStateException("@RexcTest(robolectric = true) needs Robolectric: add it as testImplementation", error)
  }
  end(0)
}

/** Its one test has no `@Test`, by which the project's own test task would find and run it. */
private class Runner(commands: Class<*>) : RobolectricTestRunner(commands) {
  override fun computeTestMethods() = serving(testClass)

  // Runs it once its class is loaded with Robolectric's Android.
  override fun getHelperTestRunner(loaded: Class<*>): HelperTestRunner = object : HelperTestRunner(loaded) {
    override fun computeTestMethods() = serving(testClass)
  }

  private fun serving(commands: TestClass) = listOf(FrameworkMethod(commands.javaClass.getMethod("serveRobolectric")))
}

/** Robolectric's clock stands still between calls, and goes on while a suspend function is waited for. */
internal fun serveOnMainLooper(commands: RexcTestCommands) {
  serveConnection(commands) { ShadowLooper.idleMainLooper(it, TimeUnit.NANOSECONDS) }
}
