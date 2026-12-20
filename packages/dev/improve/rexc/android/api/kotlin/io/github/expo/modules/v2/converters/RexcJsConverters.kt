package io.github.expo.modules.v2.converters

import dev.improve.rexc.JsOption
import dev.improve.rexc.JsonValue
import dev.improve.rexc.OrderedMap
import io.github.expo.kolibri.binary.BinaryBuffer
import io.github.expo.modules.v2.types.CppType
import io.github.expo.modules.v2.types.ParametrizedConverterFactory
import io.github.expo.modules.v2.types.TypeCodesWriter
import io.github.expo.modules.v2.types.TypeDescriptor
import io.github.expo.modules.v2.types.anyConverter

private const val MAX_JSON_DEPTH = 128

private const val JS_OPTION_TAG_UNDEFINED = 0
private const val JS_OPTION_TAG_NULL = 1
private const val JS_OPTION_TAG_VALUE = 2

private const val JSON_TAG_UNDEFINED = 0
private const val JSON_TAG_NULL = 1
private const val JSON_TAG_BOOL = 2
private const val JSON_TAG_NUMBER = 3
private const val JSON_TAG_TEXT = 4
private const val JSON_TAG_ARRAY = 5
private const val JSON_TAG_OBJ = 6

/**
 * Binary trampoline codec for [JsOption].
 * Wire format matches Rust's `rexc::JsOption<T>`: tag byte `0` = Undefined, `1` = Null,
 * `2` = Value followed by encoded `T`.
 */
class JsOptionConverter(
  typeDescriptor: TypeDescriptor.Parametrized,
) : TypeConverter<JsOption<*>>(typeDescriptor.isNullable) {
  private val valueConverter: TypeConverter<Any> =
    typeDescriptor.params[0].anyConverter

  override val kind: CppType get() = CppType.ANY

  override fun writeTypeParameters(out: TypeCodesWriter) {
    valueConverter.writeTypeCodes(out)
  }

  override val isPassthrough: Boolean get() = false

  override fun fromJni(value: Any?): JsOption<*>? =
    handleNullable(value) { it as JsOption<*> }

  override fun toJni(value: JsOption<*>?): Any? = value

  override fun writeToBuffer(buf: BinaryBuffer, value: JsOption<*>?) =
    buf.writePresent(value) { option ->
      when (option) {
        JsOption.Undefined -> buf.putTag(JS_OPTION_TAG_UNDEFINED)
        JsOption.Null -> buf.putTag(JS_OPTION_TAG_NULL)
        is JsOption.Value<*> -> {
          buf.putTag(JS_OPTION_TAG_VALUE)
          valueConverter.writeToBuffer(buf, option.value)
        }
      }
    }

  override fun readFromBuffer(buf: BinaryBuffer): JsOption<*>? =
    buf.readPresent {
      when (val tag = buf.getTag()) {
        JS_OPTION_TAG_UNDEFINED -> JsOption.Undefined
        JS_OPTION_TAG_NULL -> JsOption.Null
        JS_OPTION_TAG_VALUE -> JsOption.Value(valueConverter.readFromBuffer(buf))
        else -> throw IllegalStateException("Invalid JsOption tag: $tag")
      }
    }
}

object JsOptionConverterFactory : ParametrizedConverterFactory {
  override fun create(descriptor: TypeDescriptor.Parametrized): TypeConverter<*> =
    JsOptionConverter(descriptor)
}

/**
 * Binary trampoline codec for [OrderedMap].
 * Wire format matches Rust's `rexc::OrderedMap<V>`: `Int` count followed by `(String, V)` pairs
 * in exact insertion order.
 */
class OrderedMapConverter(
  typeDescriptor: TypeDescriptor.Parametrized,
) : TypeConverter<OrderedMap<*>>(typeDescriptor.isNullable) {
  private val valueConverter: TypeConverter<Any> =
    typeDescriptor.params[0].anyConverter

  override val kind: CppType get() = CppType.MAP

  override fun writeTypeParameters(out: TypeCodesWriter) {
    valueConverter.writeTypeCodes(out)
  }

  override val isPassthrough: Boolean get() = false

  override fun fromJni(value: Any?): OrderedMap<*>? =
    handleNullable(value) { it as OrderedMap<*> }

  override fun toJni(value: OrderedMap<*>?): Any? = value

  override fun writeToBuffer(buf: BinaryBuffer, value: OrderedMap<*>?) =
    buf.writePresent(value) { map ->
      buf.putInt(map.size)
      for ((key, item) in map) {
        buf.putString(key)
        valueConverter.writeToBuffer(buf, item)
      }
    }

  override fun readFromBuffer(buf: BinaryBuffer): OrderedMap<*>? =
    buf.readPresent {
      val count = buf.getInt()
      require(count >= 0) { "Negative OrderedMap count: $count" }
      val entries = ArrayList<Pair<String, Any?>>(count)
      repeat(count) {
        val key = buf.getString()
        val item = valueConverter.readFromBuffer(buf)
        entries.add(key to item)
      }
      OrderedMap(entries)
    }
}

object OrderedMapConverterFactory : ParametrizedConverterFactory {
  override fun create(descriptor: TypeDescriptor.Parametrized): TypeConverter<*> =
    OrderedMapConverter(descriptor)
}

/**
 * Binary trampoline codec for [JsonValue].
 * Wire format matches Rust's `rexc::JsonValue`: tag byte `0` = Undefined, `1` = Null, `2` = Bool,
 * `3` = Number (Double), `4` = Text (String), `5` = Array, `6` = Obj (OrderedMap).
 */
class JsonValueConverter(isNullable: Boolean) : TypeConverter<JsonValue>(isNullable) {
  override val kind: CppType get() = CppType.ANY

  override val isPassthrough: Boolean get() = false

  override fun fromJni(value: Any?): JsonValue? =
    handleNullable(value) { it as JsonValue }

  override fun toJni(value: JsonValue?): Any? = value

  override fun writeToBuffer(buf: BinaryBuffer, value: JsonValue?) =
    buf.writePresent(value) { json -> writeJsonValue(buf, json) }

  override fun readFromBuffer(buf: BinaryBuffer): JsonValue? =
    buf.readPresent { readJsonValue(buf, 0) }
}

private fun writeJsonValue(buf: BinaryBuffer, value: JsonValue) {
  when (value) {
    JsonValue.Undefined -> buf.putTag(JSON_TAG_UNDEFINED)
    JsonValue.Null -> buf.putTag(JSON_TAG_NULL)
    is JsonValue.Bool -> {
      buf.putTag(JSON_TAG_BOOL)
      buf.putBoolean(value.value)
    }
    is JsonValue.Number -> {
      buf.putTag(JSON_TAG_NUMBER)
      buf.putDouble(value.value)
    }
    is JsonValue.Text -> {
      buf.putTag(JSON_TAG_TEXT)
      buf.putString(value.value)
    }
    is JsonValue.Array -> {
      buf.putTag(JSON_TAG_ARRAY)
      buf.putInt(value.items.size)
      for (item in value.items) {
        writeJsonValue(buf, item)
      }
    }
    is JsonValue.Obj -> {
      buf.putTag(JSON_TAG_OBJ)
      buf.putInt(value.entries.size)
      for ((key, item) in value.entries) {
        buf.putString(key)
        writeJsonValue(buf, item)
      }
    }
  }
}

private fun readJsonValue(buf: BinaryBuffer, depth: Int): JsonValue {
  if (depth > MAX_JSON_DEPTH) {
    throw IllegalStateException("JsonValue nesting exceeds maximum depth")
  }
  return when (val tag = buf.getTag()) {
    JSON_TAG_UNDEFINED -> JsonValue.Undefined
    JSON_TAG_NULL -> JsonValue.Null
    JSON_TAG_BOOL -> JsonValue.Bool(buf.getBoolean())
    JSON_TAG_NUMBER -> JsonValue.Number(buf.getDouble())
    JSON_TAG_TEXT -> JsonValue.Text(buf.getString())
    JSON_TAG_ARRAY -> {
      val count = buf.getInt()
      require(count >= 0) { "Negative JsonValue array count: $count" }
      val items = ArrayList<JsonValue>(count)
      repeat(count) {
        items.add(readJsonValue(buf, depth + 1))
      }
      JsonValue.Array(items)
    }
    JSON_TAG_OBJ -> {
      val count = buf.getInt()
      require(count >= 0) { "Negative JsonValue object count: $count" }
      val entries = ArrayList<Pair<String, JsonValue>>(count)
      repeat(count) {
        val key = buf.getString()
        entries.add(key to readJsonValue(buf, depth + 1))
      }
      JsonValue.Obj(OrderedMap(entries))
    }
    else -> throw IllegalStateException("Invalid JsonValue tag: $tag")
  }
}

fun jsonValueConverter(isNullable: Boolean): TypeConverter<*> = JsonValueConverter(isNullable)
