package dev.improve.rexc.testing

import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** The main thread's queue of tasks, where that thread is the one that serves. */
public fun interface RexcMainLoop {
  /** Runs what is due once `nanoseconds` more have passed. What a task throws is not the answer of a call, and ends the process. */
  public fun run(nanoseconds: Long)
}

/** From a task of the main thread. */
private class TaskFailure(override val cause: Throwable) : Error(cause)

/**
 * Answers the calls of one test, in their order and on this thread, until `requests` ends. What starts the process and what
 * carries the lines is the caller's: nothing here is of the desktop's JVM.
 *
 * What a call throws is its answer, except that the virtual machine itself is in trouble (no memory, no stack).
 *
 * With a `loop`, what a call has posted runs before the next one, and while a suspend function is waited for.
 */
public fun serve(commands: RexcTestCommands, requests: InputStream, answers: OutputStream, loop: RexcMainLoop? = null) {
  val lines = requests.bufferedReader()
  while (true) {
    // The test may end without waiting for an answer.
    val line = orNull { lines.readLine() } ?: return
    loop?.run(0)
    val request = Json.parseToJsonElement(line).jsonObject
    val command = request.getValue("command").jsonPrimitive.content
    val answer = try {
      val arguments = RexcFields(request.getValue("arguments"), "")
      JsonObject(mapOf("answer" to await(loop) { if (command == DISPOSE_ALL) commands.disposeAll() else commands.run(command, arguments) }))
    } catch (error: VirtualMachineError) {
      throw error
    } catch (failure: TaskFailure) {
      throw failure.cause
    } catch (error: Throwable) {
      JsonObject(mapOf("error" to describe(error)))
    }
    orNull {
      answers.write("${ascii(answer.toString())}\n".toByteArray())
      answers.flush()
    } ?: return
  }
}

/** The last command of a test. The end of a single object is `~` and its class. */
private const val DISPOSE_ALL = "~"

private fun <T> orNull(transfer: () -> T): T? = try {
  transfer()
} catch (_: IOException) {
  null
}

/** `runBlocking`, without a version of kotlinx.coroutines that the project would then be tested with. */
private fun <T> await(loop: RexcMainLoop?, block: suspend () -> T): T {
  val done = LinkedBlockingQueue<Result<T>>()
  block.startCoroutine(Continuation(EmptyCoroutineContext) { done.put(it) })
  if (loop == null) return done.take().getOrThrow()
  var last = System.nanoTime()
  while (true) {
    done.poll(1, TimeUnit.MILLISECONDS)?.let { return it.getOrThrow() }
    val now = System.nanoTime()
    try {
      loop.run(now - last)
    } catch (error: Throwable) {
      throw TaskFailure(error)
    }
    last = now
  }
}

private const val CAUSES = 8

private fun describe(error: Throwable, causes: Int = CAUSES): JsonElement = JsonObject(
  mapOf(
    "type" to JsonPrimitive(error.javaClass.name),
    "message" to JsonPrimitive(error.message),
    "code" to JsonPrimitive(codeOf(error)),
    "stack" to JsonPrimitive(error.stackTraceToString()),
    "cause" to (error.cause?.takeIf { causes > 0 }?.let { describe(it, causes - 1) } ?: JsonNull),
  ),
)

/** The `code` that some exceptions have, by which their callers tell them apart. */
private fun codeOf(error: Throwable): String? =
  runCatching { error.javaClass.getMethod("getCode").invoke(error) as? String }.getOrNull()

/** A half of a surrogate pair has no UTF-8, and would arrive as another character. */
private fun ascii(json: String): String {
  if (json.none(Char::isSurrogate)) return json
  return buildString {
    for (char in json) if (char.isSurrogate()) append("\\u").append(char.code.toString(16)) else append(char)
  }
}
