package dev.improve.rexc.testing

/** The tasks that the code under test posts, which run when the test says so. `post` takes the place of a `Handler`'s. */
public class PostedTasks {
  private val tasks = ArrayDeque<() -> Unit>()

  /** How many wait. */
  public val count: Int get() = synchronized(tasks) { tasks.size }

  public fun post(task: Runnable) {
    post(task::run)
  }

  public fun post(task: () -> Unit) {
    synchronized(tasks) { tasks += task }
  }

  /** Runs those that wait, in their order and on this thread. What they post waits for the next time. */
  public fun run() {
    val waiting = synchronized(tasks) { tasks.toList().also { tasks.clear() } }
    for (task in waiting) task()
  }
}
