package dev.improve.rexc.testing

import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.LinkedBlockingQueue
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

/**
 * Answers the calls of one test, in their order and on this thread, until `requests` ends. What starts the process and what
 * carries the lines is the caller's: nothing here is of the desktop's JVM.
 *
 * What a call throws is its answer, except that the virtual machine itself is in trouble (no memory, no stack).
 */
public fun serve(commands: RexcTestCommands, requests: InputStream, answers: OutputStream) {
  for (line in requests.bufferedReader().lineSequence()) {
    val request = Json.parseToJsonElement(line).jsonObject
    val command = request.getValue("command").jsonPrimitive.content
    val answer = try {
      val arguments = RexcFields(request.getValue("arguments"), "")
      JsonObject(mapOf("answer" to await { commands.run(command, arguments) }))
    } catch (error: VirtualMachineError) {
      throw error
    } catch (error: Throwable) {
      JsonObject(mapOf("error" to describe(error)))
    }
    answers.write("${ascii(answer.toString())}\n".toByteArray())
    answers.flush()
  }
}

/** `runBlocking`, without a version of kotlinx.coroutines that the project would then be tested with. */
private fun <T> await(block: suspend () -> T): T {
  val done = LinkedBlockingQueue<Result<T>>()
  block.startCoroutine(Continuation(EmptyCoroutineContext) { done.put(it) })
  return done.take().getOrThrow()
}

private const val CAUSES = 8

private fun describe(error: Throwable, causes: Int = CAUSES): JsonElement = JsonObject(
  mapOf(
    "type" to JsonPrimitive(error.javaClass.name),
    "message" to JsonPrimitive(error.message),
    "stack" to JsonPrimitive(error.stackTraceToString()),
    "cause" to (error.cause?.takeIf { causes > 0 }?.let { describe(it, causes - 1) } ?: JsonNull),
  ),
)

/** A half of a surrogate pair has no UTF-8, and would arrive as another character. */
private fun ascii(json: String): String {
  if (json.none(Char::isSurrogate)) return json
  return buildString {
    for (char in json) if (char.isSurrogate()) append("\\u").append(char.code.toString(16)) else append(char)
  }
}
