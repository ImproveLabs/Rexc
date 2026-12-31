package dev.improve.rexc.testing.generator

import com.google.devtools.ksp.symbol.KSClassDeclaration

/** A type that a test and Kotlin pass each other. */
sealed interface Shape {
  /** The expression of its `RexcCodec` in the generated Kotlin. */
  val codec: String
  val typescript: String

  class Scalar(override val codec: String, override val typescript: String) : Shape

  class Nullable(val of: Shape) : Shape {
    override val codec get() = "RexcCodecs.nullable(${of.codec})"
    override val typescript get() = "${of.typescript} | null"
  }

  class Many(private val factory: String, val of: Shape) : Shape {
    override val codec get() = "RexcCodecs.$factory(${of.codec})"
    override val typescript get() = if (of is Nullable) "(${of.typescript})[]" else "${of.typescript}[]"
  }

  class Keyed(private val key: Shape, val of: Shape) : Shape {
    override val codec get() = "RexcCodecs.map(${key.codec}, ${of.codec})"
    override val typescript
      get() = if (key is Named) "{ [key in ${key.typescript}]?: ${of.typescript} }" else "{ [key: string]: ${of.typescript} }"
  }

  /** A data class, whose codec is an object of the generated file. */
  class Fields(val declaration: KSClassDeclaration, override val typescript: String) : Shape {
    override val codec get() = "${typescript}Codec"
  }

  class Named(val declaration: KSClassDeclaration, override val typescript: String, kotlin: String) : Shape {
    override val codec = "RexcCodecs.enum<$kotlin>()"
  }

  /** An object that stays in Kotlin. */
  class Handle(val declaration: KSClassDeclaration, override val typescript: String, kotlin: String) : Shape {
    override val codec = "handle<$kotlin>(\"$typescript\")"
  }
}

/** What turns the JSON of `value` into the declared TypeScript, if the two differ: only handles do. */
fun Shape.wrapped(value: String): String? = when (this) {
  is Shape.Handle -> "$typescript$($value)"
  is Shape.Nullable -> of.wrapped(value)?.let { "$value === null ? null : $it" }
  is Shape.Many -> of.wrapped("item")?.let { "$value.map((item: any) => $it)" }
  is Shape.Keyed -> of.wrapped("item")?.let {
    "Object.fromEntries(Object.entries($value).map(([key, item]: [string, any]) => [key, $it]))"
  }
  else -> null
}
