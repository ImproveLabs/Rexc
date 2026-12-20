package dev.improve.rexc

/**
 * Three-state optional matching JavaScript's `T | null | undefined` and Rust's `rexc::JsOption<T>`.
 *
 * Unlike nullable Kotlin types (`T?`), [JsOption] keeps [Undefined] distinct from [Null] and [Value].
 * Wire format: tag byte `0` = [Undefined], `1` = [Null], `2` = [Value] followed by payload.
 */
sealed interface JsOption<out T> {
  data object Undefined : JsOption<Nothing>
  data object Null : JsOption<Nothing>
  data class Value<out T>(val value: T) : JsOption<T>

  val isUndefined: Boolean get() = this is Undefined
  val isNull: Boolean get() = this is Null
  val isValue: Boolean get() = this is Value<*>

  fun getOrNull(): T? = (this as? Value<T>)?.value

  companion object {
    fun <T> fromNullable(value: T?): JsOption<T> = if (value == null) Null else Value(value)
  }
}

/**
 * Insertion-ordered string-keyed map matching Rust's `rexc::OrderedMap<V>`.
 *
 * Preserves entry order (including integer-like keys and `"__proto__"`) across every Rexc target.
 * Wire format: `Int` count followed by `(String, V)` pairs in insertion order.
 */
class OrderedMap<V>(entries: List<Pair<String, V>> = emptyList()) : Iterable<Pair<String, V>> {
  private val backing: LinkedHashMap<String, V> = LinkedHashMap(entries.size)

  init {
    for ((key, value) in entries) {
      backing[key] = value
    }
  }

  val size: Int get() = backing.size
  fun isEmpty(): Boolean = backing.isEmpty()
  operator fun get(key: String): V? = backing[key]
  operator fun set(key: String, value: V) {
    backing[key] = value
  }
  fun containsKey(key: String): Boolean = backing.containsKey(key)
  fun remove(key: String): V? = backing.remove(key)
  val entries: List<Pair<String, V>> get() = backing.entries.map { it.key to it.value }
  override fun iterator(): Iterator<Pair<String, V>> = entries.iterator()

  override fun equals(other: Any?): Boolean =
    other is OrderedMap<*> && entries == other.entries

  override fun hashCode(): Int = entries.hashCode()
  override fun toString(): String = backing.toString()
}

/**
 * Arbitrary JSON value matching Rust's `rexc::JsonValue`.
 *
 * Preserves [Undefined] vs [Null], object key insertion order, and `"__proto__"`.
 * Wire format: tag byte `0` = [Undefined], `1` = [Null], `2` = [Bool], `3` = [Number],
 * `4` = [Text], `5` = [Array], `6` = [Obj].
 */
sealed interface JsonValue {
  data object Undefined : JsonValue
  data object Null : JsonValue
  data class Bool(val value: Boolean) : JsonValue
  data class Number(val value: Double) : JsonValue
  data class Text(val value: String) : JsonValue
  data class Array(val items: List<JsonValue>) : JsonValue
  data class Obj(val entries: OrderedMap<JsonValue>) : JsonValue
}
