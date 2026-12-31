package dev.improve.rexc.testing

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** Reads and writes a `T` as the JSON that the generated TypeScript declares. `at` says where, for the error. */
public abstract class RexcCodec<T> {
  public abstract fun read(json: JsonElement, at: String): T
  public abstract fun write(value: T, at: String): JsonElement
}

/** A value that doesn't have the declared type, or that JSON or JavaScript can't hold. */
public class RexcValueException(message: String) : IllegalArgumentException(message)

private fun refuse(message: String): Nothing = throw RexcValueException(message)

private class NumberCodec<T : Any>(
  private val name: String,
  private val parse: (String) -> T?,
  private val print: (value: T, at: String) -> JsonElement,
) : RexcCodec<T>() {
  override fun read(json: JsonElement, at: String): T {
    val text = (json as? JsonPrimitive)?.takeIf { !it.isString && it !is JsonNull }?.content
    return text?.let(parse) ?: refuse("$at is $json, which is no $name")
  }

  override fun write(value: T, at: String): JsonElement = print(value, at)
}

/** What a JavaScript number holds exactly: `Number.MAX_SAFE_INTEGER`. */
private const val SAFE = (1L shl 53) - 1

private fun safe(value: Long, at: String): JsonElement {
  if (value !in -SAFE..SAFE) refuse("$at is $value, which JavaScript doesn't hold exactly")
  return JsonPrimitive(value)
}

/** The codecs that generated code names. */
public object RexcCodecs {
  public val byte: RexcCodec<Byte> = NumberCodec("Byte", String::toByteOrNull) { it, _ -> JsonPrimitive(it) }
  public val short: RexcCodec<Short> = NumberCodec("Short", String::toShortOrNull) { it, _ -> JsonPrimitive(it) }
  public val int: RexcCodec<Int> = NumberCodec("Int", String::toIntOrNull) { it, _ -> JsonPrimitive(it) }
  public val long: RexcCodec<Long> = NumberCodec("Long", String::toLongOrNull, ::safe)
  public val uByte: RexcCodec<UByte> = NumberCodec("UByte", String::toUByteOrNull) { it, _ -> JsonPrimitive(it.toInt()) }
  public val uShort: RexcCodec<UShort> = NumberCodec("UShort", String::toUShortOrNull) { it, _ -> JsonPrimitive(it.toInt()) }
  public val uInt: RexcCodec<UInt> = NumberCodec("UInt", String::toUIntOrNull) { it, _ -> JsonPrimitive(it.toLong()) }
  public val uLong: RexcCodec<ULong> = NumberCodec("ULong", String::toULongOrNull) { it, at ->
    if (it > SAFE.toULong()) refuse("$at is $it, which JavaScript doesn't hold exactly")
    JsonPrimitive(it.toLong())
  }

  public val float: RexcCodec<Float> = NumberCodec("Float", { it.toFloatOrNull()?.takeIf(Float::isFinite) }) { it, at ->
    if (!it.isFinite()) refuse("$at is $it, which JSON can't say")
    JsonPrimitive(it)
  }
  public val double: RexcCodec<Double> = NumberCodec("Double", { it.toDoubleOrNull()?.takeIf(Double::isFinite) }) { it, at ->
    if (!it.isFinite()) refuse("$at is $it, which JSON can't say")
    JsonPrimitive(it)
  }
  public val boolean: RexcCodec<Boolean> = NumberCodec("Boolean", String::toBooleanStrictOrNull) { it, _ -> JsonPrimitive(it) }

  public val string: RexcCodec<String> = object : RexcCodec<String>() {
    override fun read(json: JsonElement, at: String): String =
      (json as? JsonPrimitive)?.takeIf { it.isString }?.content ?: refuse("$at is $json, which is no String")

    override fun write(value: String, at: String): JsonElement = JsonPrimitive(value)
  }

  public val char: RexcCodec<Char> = object : RexcCodec<Char>() {
    override fun read(json: JsonElement, at: String): Char =
      string.read(json, at).singleOrNull() ?: refuse("$at is $json, which is no single Char")

    override fun write(value: Char, at: String): JsonElement = JsonPrimitive(value.toString())
  }

  public fun <T : Any> nullable(of: RexcCodec<T>): RexcCodec<T?> = object : RexcCodec<T?>() {
    override fun read(json: JsonElement, at: String): T? = if (json is JsonNull) null else of.read(json, at)
    override fun write(value: T?, at: String): JsonElement = if (value == null) JsonNull else of.write(value, at)
  }

  private fun <T, C> collected(of: RexcCodec<T>, collect: (List<T>) -> C, each: (C) -> Iterable<T>): RexcCodec<C> =
    object : RexcCodec<C>() {
      override fun read(json: JsonElement, at: String): C {
        if (json !is JsonArray) refuse("$at is $json, which is no list")
        return collect(json.mapIndexed { index, item -> of.read(item, "$at[$index]") })
      }

      override fun write(value: C, at: String): JsonElement =
        JsonArray(each(value).mapIndexed { index, item -> of.write(item, "$at[$index]") })
    }

  public fun <T> list(of: RexcCodec<T>): RexcCodec<List<T>> = collected(of, { it }, { it })
  public fun <T> set(of: RexcCodec<T>): RexcCodec<Set<T>> = collected(of, { it.toSet() }, { it })
  public val byteArray: RexcCodec<ByteArray> = collected(byte, { it.toByteArray() }, { it.asIterable() })
  public val shortArray: RexcCodec<ShortArray> = collected(short, { it.toShortArray() }, { it.asIterable() })
  public val intArray: RexcCodec<IntArray> = collected(int, { it.toIntArray() }, { it.asIterable() })
  public val longArray: RexcCodec<LongArray> = collected(long, { it.toLongArray() }, { it.asIterable() })
  public val floatArray: RexcCodec<FloatArray> = collected(float, { it.toFloatArray() }, { it.asIterable() })
  public val doubleArray: RexcCodec<DoubleArray> = collected(double, { it.toDoubleArray() }, { it.asIterable() })
  public val booleanArray: RexcCodec<BooleanArray> = collected(boolean, { it.toBooleanArray() }, { it.asIterable() })

  /** Keys are strings in JSON: `key` is [string] or an [enum]. */
  public fun <K, V> map(key: RexcCodec<K>, of: RexcCodec<V>): RexcCodec<Map<K, V>> = object : RexcCodec<Map<K, V>>() {
    override fun read(json: JsonElement, at: String): Map<K, V> {
      if (json !is JsonObject) refuse("$at is $json, which is no map")
      return json.entries.associate { (name, item) ->
        key.read(JsonPrimitive(name), "a key of $at") to of.read(item, "$at.$name")
      }
    }

    override fun write(value: Map<K, V>, at: String): JsonElement = JsonObject(
      value.entries.associate { (name, item) ->
        val text = (key.write(name, "a key of $at") as JsonPrimitive).content
        text to of.write(item, "$at.$text")
      },
    )
  }

  public inline fun <reified T : Enum<T>> enum(): RexcCodec<T> = enumOf(enumValues<T>())

  @PublishedApi
  internal fun <T : Enum<T>> enumOf(entries: Array<T>): RexcCodec<T> = object : RexcCodec<T>() {
    override fun read(json: JsonElement, at: String): T {
      val name = string.read(json, at)
      return entries.find { it.name == name } ?: refuse("$at is \"$name\", which is none of ${entries.map { it.name }}")
    }

    override fun write(value: T, at: String): JsonElement = JsonPrimitive(value.name)
  }
}

/** The arguments of a call, or the fields of a data class, by name. */
public class RexcFields(json: JsonElement, private val at: String) {
  private val fields = json as? JsonObject ?: refuse("$at is $json, which is no object")

  /** JavaScript leaves out what is `undefined`, which a nullable takes for null. */
  public fun <T> read(name: String, codec: RexcCodec<T>): T = codec.read(fields[name] ?: JsonNull, if (at.isEmpty()) name else "$at.$name")
}
