package dev.improve.rexc.testing

import java.io.IOException
import java.net.UnixDomainSocketAddress
import java.nio.channels.Channels
import java.nio.channels.SocketChannel

/**
 * The `main` of a desktop JVM: serves the test that started this process, over the Unix socket that `REXC_TEST_SOCKET` names.
 * An error that no thread catches ends the process, as on Android, and the test gets what it printed.
 */
public fun serveJvm(create: () -> RexcTestCommands) {
  endOnUncaught()
  do serveConnection(create()) while (isShared)
  end(0)
}

/** Whether this process serves one test after another, each with a connection and handles of its own. */
internal val isShared: Boolean get() = System.getenv("REXC_TEST_SHARED") != null

internal fun endOnUncaught() {
  Thread.setDefaultUncaughtExceptionHandler { thread, error ->
    crash(thread.name, error)
  }
}

internal fun crash(thread: String, error: Throwable) {
  System.err.println("Exception in thread \"$thread\" ${shortened(error.stackTraceToString().trim().lines())}")
  end(1)
}

internal fun serveConnection(commands: RexcTestCommands, loop: RexcMainLoop? = null) {
  val socket = checkNotNull(System.getenv("REXC_TEST_SOCKET")) { "only a test in TypeScript starts this" }
  val channel = try {
    SocketChannel.open(UnixDomainSocketAddress.of(socket))
  } catch (error: IOException) {
    // The test that shared this process has ended.
    if (isShared) end(0)
    throw error
  }
  channel.use {
    serve(commands, Channels.newInputStream(it), Channels.newOutputStream(it), loop)
  }
}

private const val START = 60
private const val END = 20

/** The test keeps only the end of what is printed, and the trace of a full stack would push out what it is of. */
private fun shortened(trace: List<String>): String {
  val left = trace.size - START - END
  if (left <= 0) return trace.joinToString("\n")
  return (trace.take(START) + "\t... $left lines ..." + trace.takeLast(END)).joinToString("\n")
}

/** Whatever threads the Kotlin under test has left. */
internal fun end(code: Int) {
  System.out.flush()
  System.err.flush()
  Runtime.getRuntime().halt(code)
}
