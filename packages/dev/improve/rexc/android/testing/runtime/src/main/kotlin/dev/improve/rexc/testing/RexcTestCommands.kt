package dev.improve.rexc.testing

import java.util.IdentityHashMap
import kotlin.random.Random
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive

/** What the marked declarations of one Kotlin file answer to. The generator writes a subclass into the test compilation. */
public abstract class RexcTestCommands {
  // A handle of another process must not name an object of this one.
  private val process = Random.nextInt().toUInt().toString(16)
  private val objects = LinkedHashMap<String, Any>()
  private val handles = IdentityHashMap<Any, String>()
  private var made = 0

  public abstract suspend fun run(command: String, arguments: RexcFields): JsonElement

  /** What Robolectric's runner calls, as the one test of this class. */
  public fun serveRobolectric(): Unit = serveOnMainLooper(this)

  protected fun unknown(command: String): Nothing =
    throw IllegalArgumentException("nothing here is `$command`: the TypeScript and the compiled Kotlin differ, so build the tests again")

  protected fun <T> answer(codec: RexcCodec<T>, value: T): JsonElement = codec.write(value, "the answer")

  /** Objects of a marked class: the test gets a name for each, the same one for the same object. */
  protected inline fun <reified T : Any> handle(type: String): RexcCodec<T> = handle(type) { it as? T }

  @PublishedApi
  internal fun <T : Any> handle(type: String, cast: (Any) -> T?): RexcCodec<T> = object : RexcCodec<T>() {
    override fun read(json: JsonElement, at: String): T {
      val name = RexcCodecs.string.read(json, at)
      val found = objects[name] ?: throw RexcValueException("$at is $name, which was disposed or is of another process")
      return cast(found) ?: throw RexcValueException("$at is $name, which is no $type")
    }

    override fun write(value: T, at: String): JsonElement =
      JsonPrimitive(handles.getOrPut(value) { "$type#${++made}-$process".also { objects[it] = value } })
  }

  /** Forgets the object, and closes it if it can be closed. Again does nothing. */
  protected fun dispose(arguments: RexcFields): JsonElement {
    val found = objects.remove(arguments.read("this", RexcCodecs.string)) ?: return JsonNull
    handles.remove(found)
    (found as? AutoCloseable)?.close()
    return JsonNull
  }

  /** Closes what the test still holds, the newest first. One that fails keeps none of the others open. */
  internal fun disposeAll(): JsonElement {
    val left = objects.values.reversed()
    objects.clear()
    handles.clear()
    val failures = left.mapNotNull { runCatching { (it as? AutoCloseable)?.close() }.exceptionOrNull() }
    failures.firstOrNull()?.let { first ->
      failures.drop(1).filter { it !== first }.forEach(first::addSuppressed)
      throw first
    }
    return JsonNull
  }
}
