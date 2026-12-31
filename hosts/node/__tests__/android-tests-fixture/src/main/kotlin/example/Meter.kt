package example

/** Tells its listener each whole step of what it is fed. */
internal class Meter(private val step: Int, private val heard: Listener) {
  interface Listener {
    fun stepped(count: Int)
  }

  private var fed = 0

  fun feed(amount: Int) {
    val before = fed / step
    fed += amount
    for (count in before + 1..fed / step) heard.stepped(count)
  }
}
