package example.store

import android.app.Application
import androidx.test.platform.app.InstrumentationRegistry
import dev.improve.rexc.testing.RexcTest

/** The tests' manifest names it. */
class StoreTestApplication : Application() {
  internal var starts = 0
    private set

  override fun onCreate() {
    super.onCreate()
    starts++
  }
}

@RexcTest
internal class Vault : AutoCloseable {
  private val sealed = Sealed("rexc-example")

  fun seal(text: String): ByteArray = sealed.seal(text)
  fun open(bytes: ByteArray): String = sealed.open(bytes)
  override fun close() = sealed.forget()
}

@RexcTest internal fun starts(): Int =
  (InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as StoreTestApplication).starts
