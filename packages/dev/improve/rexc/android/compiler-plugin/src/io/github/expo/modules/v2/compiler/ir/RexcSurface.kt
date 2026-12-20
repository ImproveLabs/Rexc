package io.github.expo.modules.v2.compiler.ir

import io.github.expo.modules.v2.compiler.Identifiers
import org.jetbrains.kotlin.descriptors.ClassKind
import org.jetbrains.kotlin.ir.declarations.IrAnnotationContainer
import org.jetbrains.kotlin.ir.declarations.IrClass
import org.jetbrains.kotlin.ir.declarations.IrEnumEntry
import org.jetbrains.kotlin.ir.declarations.IrParameterKind
import org.jetbrains.kotlin.ir.declarations.IrProperty
import org.jetbrains.kotlin.ir.declarations.IrValueParameter
import org.jetbrains.kotlin.ir.expressions.IrConst
import org.jetbrains.kotlin.ir.expressions.IrEnumConstructorCall
import org.jetbrains.kotlin.ir.expressions.IrGetValue
import org.jetbrains.kotlin.ir.types.IrSimpleType
import org.jetbrains.kotlin.ir.types.IrType
import org.jetbrains.kotlin.ir.types.IrTypeProjection
import org.jetbrains.kotlin.ir.types.classFqName
import org.jetbrains.kotlin.ir.types.classOrNull
import org.jetbrains.kotlin.ir.types.isMarkedNullable
import org.jetbrains.kotlin.ir.types.makeNotNull
import org.jetbrains.kotlin.ir.util.getAnnotation
import org.jetbrains.kotlin.ir.util.hasAnnotation
import org.jetbrains.kotlin.ir.util.kotlinFqName
import org.jetbrains.kotlin.ir.util.primaryConstructor
import org.jetbrains.kotlin.ir.util.properties

/**
 * Rexc: the Rust surface of a compilation's `@RexcModule` classes - what their generated Specs declare - worked
 * out once, at compile time.
 *
 * For each member it settles the JNI [shape][RexcMemberEntry.shape] (from the same transport plans the
 * trampolines are generated from, checked against the shape the Spec pins), the canonical
 * [signature][RexcMemberEntry.signature] with every record, enum and union spelled out, and takes the
 * [fingerprint][RexcMemberEntry.fingerprint] the Spec pins. The entries are the table each module's generated
 * `rexc$ExpoModulesV2()` returns, which the runtime reads instead of annotations or reflection, and against which it
 * checks the Rust bindings at bind time.
 */
internal class RexcSurface(
  /** Reports a binding the plugin cannot make as written: a Spec member without its pins, or pinned to another shape. */
  private val report: (String) -> Unit,
) {
  /**
   * The entries of [moduleClass]'s Rust-callable members and events (those its generated Spec declares). Each carries the fingerprint the Spec pins; its shape is derived here, from the same
   * plans the trampolines are generated from, and must equal the pinned one (`REXC_SPEC_TRANSPORT`).
   */
  fun describe(moduleClass: IrClass, jsName: String, exported: List<Exported>): List<RexcMemberEntry> {
    val entries = mutableListOf<RexcMemberEntry>()

    for (export in exported) {
      when (export) {
        is ExportedFunction -> {
          val spec = export.spec ?: continue
          entries += functionEntry(export, pin(spec, "${jsName}.${export.jsName}"), "${jsName}.${export.jsName}")
        }

        is ExportedProperty -> {
          val spec = export.spec ?: continue
          val where = "${jsName}.${export.jsName}"
          val getter = pinned(
            "getter", export.jsName,
            "()" + resultCode(export.getterPlan),
            "()->" + canonical(export.getterPlan.type),
            pin(spec.getter, "the getter of $where"),
            where,
          )
          entries += getter
          val setterPlan = export.setterPlan?.takeIf { export.property.isVar }
          val setter = setterPlan?.let { plan ->
            pinned(
              "setter", export.jsName, "(" + argumentCode(plan) + ")V", "(" + canonical(plan.type) + ")->Unit",
              pin(spec.setter, "the setter of $where"),
              where,
            )
          }
          setter?.let { entries += it }
        }

        is ExportedEvent -> {
          if (!export.rexc) continue
          entries += RexcMemberEntry(
            "event", export.jsName, "", canonical(export.payload.type),
            pin(export.property, "${jsName}.${export.jsName}").fingerprint,
          )
        }
      }
    }

    return entries
  }

  // --- Shapes ------------------------------------------------------------------------------------

  /** What a Spec member pins: `@RexcPin(fingerprint, shape)` on the member, or on the accessor of a property. */
  private class Pin(val fingerprint: String, val shape: String)

  private fun pin(declaration: IrAnnotationContainer?, where: String): Pin {
    val annotation = declaration?.getAnnotation(Identifiers.FqNames.REXC_PIN_ANNOTATION)
    val fingerprint = annotation.stringArgument(Identifiers.Names.ARG_FINGERPRINT)
    if (fingerprint == null || !FINGERPRINT.matches(fingerprint)) {
      report(
        "REXC_SPEC_UNPINNED: $where has no @RexcPin with a fingerprint of 16 lowercase hexadecimal digits. Its Spec " +
          "was edited by hand or is not one rexc-codegen generated: regenerate it",
      )
      return Pin("0000000000000000", "")
    }
    return Pin(fingerprint, annotation.stringArgument(Identifiers.Names.ARG_SHAPE).orEmpty())
  }

  /** An entry whose derived [shape] must be the one [pin] gives: a difference fails the build. */
  private fun pinned(kind: String, jsName: String, shape: String, signature: String, pin: Pin, where: String): RexcMemberEntry {
    if (pin.shape != shape) {
      report(
        "REXC_SPEC_TRANSPORT: the $kind $where is pinned to the JNI shape '${pin.shape}', but its Kotlin types " +
          "($signature) cross as '$shape'. A generated Spec cannot disagree with itself: it was edited by hand, " +
          "or rexc-codegen and the compiler plugin apply different transport rules (a bug in Rexc)",
      )
    }
    return RexcMemberEntry(kind, jsName, shape, signature, pin.fingerprint)
  }

  private fun functionEntry(export: ExportedFunction, pin: Pin, where: String): RexcMemberEntry {
    val shape = StringBuilder()
    if (export.isAsync) shape.append('a')
    shape.append('(')
    export.arguments.forEach { shape.append(argumentCode(it)) }
    shape.append(')')
    shape.append(
      when {
        export.isAsync -> if (export.result.type.isUnitType()) 'V' else 'b'
        else -> resultCode(export.result)
      },
    )
    val signature = (if (export.isAsync) "async " else "") +
      export.arguments.joinToString(",", "(", ")") { canonical(it.type) } + "->" + canonical(export.result.type)
    return pinned("function", export.jsName, shape.toString(), signature, pin, where)
  }

  private fun argumentCode(plan: ValuePlan): String = when {
    plan.buffered -> "b"
    isRexcBuffer(plan) -> "X"
    isSharedRef(plan) -> "P"
    // A closure parameter: Rust passes a closure, Kotlin gets the lambda type or the generated fun interface.
    plan.kind == ValueKind.FUNCTION -> "f"
    isByteArray(plan) -> "B"
    arrayCode(plan) != null -> arrayCode(plan)!!.toString()
    else -> jniCode(plan.jniType).toString()
  }

  // Other non-null primitive arrays, as arguments: their JNI slot carries the JVM array (one copy, no
  // buffer limit). One letter each, so a shape stays one character per slot.
  private fun arrayCode(plan: ValuePlan): Char? =
    if (plan.kind != ValueKind.PRIMITIVE_ARRAY || plan.type.isMarkedNullable()) null
    else ARRAY_CODES[plan.type.classFqName?.asString()]

  private fun resultCode(plan: ValuePlan): String = when {
    plan.buffered -> "b"
    isRexcBuffer(plan) -> "X"
    isSharedRef(plan) -> "P"
    isByteArray(plan) -> "B"
    else -> jniCode(plan.jniType).toString()
  }

  // A platform object (`SharedRef<T>`, nullable or not) rides its JNI slot (`P`): Rust holds a global reference to the
  // object it carries (DESIGN.md, "Platform objects").
  private fun isSharedRef(plan: ValuePlan): Boolean = plan.type.classFqName?.asString() == SHARED_REF

  // A non-null Rexc buffer rides its JNI slot as itself (`X`): Rust holds a global reference to it and
  // its memory, shared, not copied (DESIGN.md, "Buffers").
  private fun isRexcBuffer(plan: ValuePlan): Boolean =
    !plan.type.isMarkedNullable() && plan.type.classFqName?.asString() == REXC_BUFFER

  // A non-null ByteArray rides its JNI slot as a byte[] (one copy, no 256 KiB buffer limit).
  private fun isByteArray(plan: ValuePlan): Boolean =
    plan.kind == ValueKind.PRIMITIVE_ARRAY && !plan.type.isMarkedNullable() &&
      plan.type.classFqName?.asString() == "kotlin.ByteArray"

  private fun jniCode(type: IrType): Char {
    if (type.isMarkedNullable()) return if (type.classFqName?.asString() == "kotlin.String") 'S' else 'L'
    return when (type.classFqName?.asString()) {
      "kotlin.Boolean" -> 'Z'
      "kotlin.Int" -> 'I'
      "kotlin.Long" -> 'J'
      "kotlin.Float" -> 'F'
      "kotlin.Double" -> 'D'
      "kotlin.Unit" -> 'V'
      "kotlin.String" -> 'S'
      else -> 'L'
    }
  }

  // --- Canonical signatures ------------------------------------------------------------------------

  /**
   * The canonical text of [type]: what a member's fingerprint hashes. Field names and order, enum
   * raw values and union variants are all in it, so a change that keeps the JNI shape but moves
   * bytes on the buffer still changes the fingerprint.
   */
  private fun canonical(type: IrType, seen: MutableSet<IrClass> = HashSet()): String {
    val nullable = type.isMarkedNullable()
    val bare = type.makeNotNull()
    val fqName = bare.classFqName?.asString()
    val owner = bare.classOrNull?.owner
    val text = when {
      fqName in SIMPLE_NAMES -> SIMPLE_NAMES.getValue(fqName!!)
      fqName in LIST_NAMES -> "List<" + canonical(argument(bare, 0), seen) + ">"
      fqName in SET_NAMES -> "Set<" + canonical(argument(bare, 0), seen) + ">"
      fqName in MAP_NAMES -> "Map<" + canonical(argument(bare, 0), seen) + "," + canonical(argument(bare, 1), seen) + ">"
      fqName == "dev.improve.rexc.JsOption" -> "jsOption<" + canonical(argument(bare, 0), seen) + ">"
      fqName == "dev.improve.rexc.OrderedMap" -> "{ordered:" + canonical(argument(bare, 0), seen) + "}"
      fqName == "dev.improve.rexc.JsonValue" -> "json"
      fqName == "kotlin.Array" -> "Array<" + canonical(argument(bare, 0), seen) + ">"
      fqName == Identifiers.FqNames.PROMISE.asString() -> "Promise<" + canonical(argument(bare, 0), seen) + ">"
      // The carried class by its full name: changing it changes the fingerprint, so a stale binding fails at bind.
      fqName == SHARED_REF -> "SharedRef<" + carriedClass(bare) + ">"
      // A primitive `fun interface` reads as the lambda type of its method: Rust takes the same closure for both.
      fqName != null && FunctionTypes.isFunctionLike(bare) -> {
        val (parameters, result) = FunctionTypes.parametersAndResult(bare)!!
        (if (FunctionTypes.isSuspendLike(bare)) "suspend " else "") +
          parameters.joinToString(",", "fn(", ")") { canonical(it, seen) } + "->" + canonical(result, seen)
      }
      owner == null -> fqName ?: "?"
      // A type inside itself (a union case or record field that holds its own type) by name only.
      owner in seen -> owner.name.asString()
      else -> {
        // On the path while its parts are written, and off it after: only this call removes it, so a
        // nested reference to it (seen, by name) leaves the outer one on the path.
        seen.add(owner)
        try {
          when {
            owner.hasAnnotation(Identifiers.FqNames.RECORD_ANNOTATION) ->
              owner.name.asString() + recordFields(owner).joinToString(",", "{", "}") { field ->
                field.name + (if (field.optional) "=" else ":") + canonical(field.type, seen)
              }
            owner.kind == ClassKind.ENUM_CLASS ->
              owner.name.asString() + enumCases(owner).second.joinToString("|", "{", "}") { it.second }
            owner.isUnionDeclaration() ->
              owner.name.asString() + unionVariants(owner).joinToString("|", "(", ")") { variant ->
                variant.tag + ":" + (variant.valueType?.let { canonical(it, seen) } ?: "tag")
              }
            else -> owner.name.asString()
          }
        } finally {
          seen.remove(owner)
        }
      }
    }
    return if (nullable) "$text?" else text
  }

  private fun argument(type: IrType, index: Int): IrType =
    ((type as? IrSimpleType)?.arguments?.getOrNull(index) as? IrTypeProjection)?.type
      ?: error("Rexc: ${type.classFqName} has no type argument $index")

  /** The class a `SharedRef<T>` carries: `T`'s full name. */
  private fun carriedClass(type: IrType): String = argument(type, 0).classFqName?.asString() ?: "?"

  // --- Records and enums, read as the codecs read them ---------------------------------------------

  private class Field(val name: String, val type: IrType, val optional: Boolean)

  /** The primary constructor's properties, in order: the record codec's field order. */
  private fun recordFields(record: IrClass): List<Field> {
    val constructor = record.primaryConstructor ?: return emptyList()
    val properties = record.properties.associateBy { it.name }
    return constructor.parameters
      .filter { it.kind == IrParameterKind.Regular && it.name in properties }
      .map { Field(it.name.asString(), it.type, it.defaultValue != null) }
  }

  /**
   * The raw type and (entry, raw value) pairs of an enum, by the rule `EnumConverter` applies at run
   * time: an entry crosses as its name, or as the value of the enum's one `String` or `Int` property.
   * Raw values are read from the entries' constructor arguments, which only an enum compiled in this
   * compilation has in its IR; an enum from a library falls back to its entry names.
   */
  private fun enumCases(enumClass: IrClass): Pair<String, List<Pair<String, String>>> {
    val entries = enumClass.declarations.filterIsInstance<IrEnumEntry>()
    val field = enumClass.declarations.filterIsInstance<IrProperty>().singleOrNull { it.backingField?.isStatic == false }
    val fieldType = field?.backingField?.type?.classFqName?.asString()
    val rawType = if (fieldType == "kotlin.Int") "Int" else "String"
    return rawType to entries.map { entry ->
      val raw = field?.let { entryValue(enumClass, entry, it) }?.value?.toString() ?: entry.name.asString()
      entry.name.asString() to raw
    }
  }

  private fun entryValue(enumClass: IrClass, entry: IrEnumEntry, property: IrProperty): IrConst? {
    val call = entry.initializerExpression?.expression as? IrEnumConstructorCall ?: return null
    if (call.symbol.owner.parent != enumClass) return null
    val parameter = (property.backingField?.initializer?.expression as? IrGetValue)?.symbol?.owner as? IrValueParameter
      ?: return null
    return (call.arguments.getOrNull(parameter.indexInParameters) ?: parameter.defaultValue?.expression) as? IrConst
  }

  private fun IrType.isUnitType() = classFqName?.asString() == "kotlin.Unit"

  private companion object {
    val FINGERPRINT = Regex("[0-9a-f]{16}")

    /// Shape codes of primitive-array arguments other than ByteArray (`B`), and their JNI descriptors.
    const val REXC_BUFFER = "dev.improve.rexc.RexcBuffer"
    const val SHARED_REF = "io.github.expo.modules.v2.SharedRef"
    val ARRAY_CODES = mapOf(
      "kotlin.IntArray" to 'N', "kotlin.LongArray" to 'G', "kotlin.FloatArray" to 'R', "kotlin.DoubleArray" to 'U',
      "kotlin.BooleanArray" to 'O',
    )
    val PRIMITIVE_ARRAYS = mapOf(
      "kotlin.ByteArray" to "Byte", "kotlin.IntArray" to "Int", "kotlin.LongArray" to "Long",
      "kotlin.FloatArray" to "Float", "kotlin.DoubleArray" to "Double", "kotlin.BooleanArray" to "Boolean",
      "kotlin.ShortArray" to "Short", "kotlin.CharArray" to "Char",
    )
    val SIMPLE_NAMES = mapOf(
      "kotlin.Boolean" to "Boolean", "kotlin.Byte" to "Byte", "kotlin.Short" to "Short", "kotlin.Char" to "Char",
      "kotlin.Int" to "Int", "kotlin.Long" to "Long", "kotlin.Float" to "Float", "kotlin.Double" to "Double",
      "kotlin.String" to "String", "kotlin.Unit" to "Unit", "kotlin.Any" to "Any",
    ) + PRIMITIVE_ARRAYS.mapValues { (fqName, _) -> fqName.removePrefix("kotlin.") }
    val LIST_NAMES = setOf("kotlin.collections.List", "kotlin.collections.MutableList", "kotlin.collections.Collection", "kotlin.collections.Iterable")
    val SET_NAMES = setOf("kotlin.collections.Set", "kotlin.collections.MutableSet")
    val MAP_NAMES = setOf("kotlin.collections.Map", "kotlin.collections.MutableMap")
  }
}

/**
 * One Rust-callable member or event as the plugin stamps it: one line of `rexc$ExpoModulesV2()`'s table. The
 * [fingerprint] is the one the Spec pins; the [signature] is the plugin's own canonical text, kept for drift
 * messages.
 */
internal class RexcMemberEntry(
  val kind: String,
  val jsName: String,
  val shape: String,
  val signature: String,
  val fingerprint: String,
) {

  /** The JVM descriptor of the method Rust calls, or empty when the shape is not one Rust can call. */
  val descriptor: String = jniDescriptor(shape)

  fun line(): String = listOf(kind, jsName, shape, descriptor, fingerprint, signature).joinToString("\t")
}

/**
 * The JVM descriptor a shape stands for, by the trampoline layout (`TrampolinePoet`): the slot
 * arguments in order, then `payloadLength: Int` when any argument is buffered, then the
 * `PromiseHandle` of an async call; a buffered result returns the bytes it wrote, an async call
 * returns nothing. A shape with an opaque `L` has no descriptor: Rust cannot call it.
 */
internal fun jniDescriptor(shape: String): String {
  if (shape.isEmpty() || 'L' in shape) return ""
  val async = shape.startsWith('a')
  val args = shape.substringAfter('(').substringBefore(')')
  val result = shape.substringAfter(')')
  val out = StringBuilder("(")
  for (code in args) {
    when (code) {
      'S' -> out.append("Ljava/lang/String;")
      'f' -> out.append("Ljava/lang/Object;")
      'B' -> out.append("[B")
      'N' -> out.append("[I")
      'G' -> out.append("[J")
      'R' -> out.append("[F")
      'U' -> out.append("[D")
      'O' -> out.append("[Z")
      'X' -> out.append("Ldev/improve/rexc/RexcBuffer;")
      'P' -> out.append(SHARED_REF_DESCRIPTOR)
      'b' -> Unit
      else -> out.append(code)
    }
  }
  if ('b' in args) out.append('I')
  if (async) out.append('L').append(Identifiers.Classes.PromiseHandle.asString()).append(';')
  out.append(')')
  out.append(
    when {
      async -> "V"
      result == "b" -> "I"
      result == "S" -> "Ljava/lang/String;"
      result == "B" -> "[B"
      result == "X" -> "Ldev/improve/rexc/RexcBuffer;"
      result == "P" -> SHARED_REF_DESCRIPTOR
      else -> result
    },
  )
  return out.toString()
}

/** The JVM type of a platform-object slot (`P`): the erased `SharedRef`, whatever it carries. */
private const val SHARED_REF_DESCRIPTOR = "Lio/github/expo/modules/v2/SharedRef;"
