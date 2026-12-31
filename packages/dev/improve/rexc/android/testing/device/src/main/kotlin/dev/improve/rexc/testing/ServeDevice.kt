package dev.improve.rexc.testing

import android.app.Instrumentation
import android.net.LocalServerSocket
import android.net.LocalSocket
import android.os.Bundle
import android.os.Process
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.runner.Description
import org.junit.runner.Runner
import org.junit.runner.notification.RunNotifier
import org.junit.runners.model.RunnerBuilder

/** What the generated class of a Kotlin file takes from the project's androidx.test. */
public interface RexcDeviceTests {
  public val instrumentation: Instrumentation
  public val arguments: Bundle
}

/**
 * Has the project's `AndroidJUnitRunner` serve a test in TypeScript: `-e runnerBuilder` names this class, and `-e class` the
 * generated one. Neither is a test by itself, so the project's own device tests find nothing of it.
 */
public class RexcDeviceRunnerBuilder : RunnerBuilder() {
  override fun runnerForClass(testClass: Class<*>): Runner? =
    if (RexcDeviceTests::class.java.isAssignableFrom(testClass)) DeviceRunner(testClass) else null
}

private class DeviceRunner(private val commands: Class<*>) : Runner() {
  private val served = Description.createTestDescription(commands, "serves")

  override fun getDescription(): Description = served

  override fun run(notifier: RunNotifier) {
    notifier.fireTestStarted(served)
    try {
      serveDevice { commands.getDeclaredConstructor().newInstance() as RexcTestCommands }
    } catch (error: Throwable) {
      // JUnit would take it for the result of a test. Uncaught, it ends the process, and the log says why.
      thread(name = Thread.currentThread().name) { throw error }.join()
    }
    notifier.fireTestFinished(served)
  }
}

/** How long the computer has to connect once it is told to. */
private const val CONNECTS = 60L

/**
 * Serves on the instrumentation's thread, as a JUnit test on a device runs, so that the main thread is free. The computer connects
 * to an abstract socket here, and not the other way round: an app may let `adb` connect to it, but may not connect to `adb`, and
 * for TCP it would need the permission INTERNET.
 *
 * The first connection carries nothing. It ends with the computer's process, or with the cable, and this process with it.
 */
private fun serveDevice(create: () -> RexcTestCommands) {
  val first = create()
  val tests = first as RexcDeviceTests
  val name = checkNotNull(tests.arguments.getString("rexcSocket")) { "only a test in TypeScript starts this" }
  val isShared = tests.arguments.getString("rexcShared") != null
  device = tests.instrumentation
  val server = LocalServerSocket(name)
  val connected = CountDownLatch(1)
  thread(name = "rexc-connects", isDaemon = true) {
    if (!connected.await(CONNECTS, TimeUnit.SECONDS)) Process.killProcess(Process.myPid())
  }
  tests.instrumentation.sendStatus(0, Bundle().apply { putString("rexcServes", "${Process.myPid()}") })
  val computer = server.acceptAdb()
  connected.countDown()
  thread(name = "rexc-computer", isDaemon = true) {
    try {
      while (computer.inputStream.read() >= 0) Unit
    } catch (_: IOException) {
    }
    Process.killProcess(Process.myPid())
  }
  var commands = first
  while (true) {
    val socket = server.acceptAdb()
    try {
      serve(commands, socket.inputStream, socket.outputStream)
    } finally {
      socket.close()
    }
    finishLaunched()
    if (!isShared) return
    commands = create()
  }
}

private const val ROOT = 0
private const val SHELL = 2000

/** Any app of the device can connect to an abstract socket, but only `adb` is the shell or root. */
private fun LocalServerSocket.acceptAdb(): LocalSocket {
  while (true) {
    val socket = accept()
    if (socket.peerCredentials.uid in listOf(ROOT, SHELL)) return socket
    socket.close()
  }
}
