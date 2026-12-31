package dev.improve.rexc.testing.generator

import com.google.devtools.ksp.getAllSuperTypes
import com.google.devtools.ksp.getDeclaredFunctions
import com.google.devtools.ksp.getDeclaredProperties
import com.google.devtools.ksp.isConstructor
import com.google.devtools.ksp.symbol.ClassKind
import com.google.devtools.ksp.symbol.KSAnnotated
import com.google.devtools.ksp.symbol.KSClassDeclaration
import com.google.devtools.ksp.symbol.KSDeclaration
import com.google.devtools.ksp.symbol.KSFile
import com.google.devtools.ksp.symbol.KSFunctionDeclaration
import com.google.devtools.ksp.symbol.KSNode
import com.google.devtools.ksp.symbol.KSPropertyDeclaration
import com.google.devtools.ksp.symbol.KSType
import com.google.devtools.ksp.symbol.KSTypeAlias
import com.google.devtools.ksp.symbol.Modifier
import com.google.devtools.ksp.symbol.Origin
import com.google.devtools.ksp.symbol.Variance

const val MARK = "RexcTest"
const val MARK_NAME = "dev.improve.rexc.testing.$MARK"

/** What a declaration can't have, and what to do instead. */
class Refused(message: String, val at: KSNode) : Exception(message)

class Parameter(val name: String, val shape: Shape)

/** One thing that a test calls. */
class Command(
  /** The object or class that has it, by its name in TypeScript, or none for what a file declares. */
  val owner: String?,
  val name: String,
  val parameters: List<Parameter>,
  /** None for `Unit`. */
  val result: Shape?,
  val comment: String?,
  val at: KSNode,
  /** The call in Kotlin, given the arguments. */
  val kotlin: (List<String>) -> String,
) {
  val wire = listOfNotNull(owner, name).joinToString(".")
}

class Handled(val name: String, val kotlin: String, val comment: String?, val constructor: Command?, val members: List<Command>)

class DataClass(val name: String, val kotlin: String, val comment: String?, val fields: List<Parameter>)

/** What the marked declarations of one Kotlin file open, and the types that they reach. */
class Reader(private val file: KSFile, private val refuse: (Refused) -> Unit) {
  val functions = mutableListOf<Command>()
  val objects = linkedMapOf<String, List<Command>>()
  val handles = linkedMapOf<String, Handled>()
  val data = linkedMapOf<String, DataClass>()
  val enums = linkedMapOf<String, List<String>>()

  /** Whose name in TypeScript it is: two declarations can't have one. */
  private val named = hashMapOf<String, String>()
  private val reached = ArrayDeque<KSClassDeclaration>()

  /** Whether they are called on Robolectric's main thread. */
  var onRobolectric = false
    private set

  fun read(marked: List<KSDeclaration>) {
    onRobolectric = marked.any { symbol -> symbol.marks().any { mark -> mark.arguments.any { it.name?.asString() == "robolectric" && it.value == true } } }
    val classes = linkedSetOf<KSClassDeclaration>()
    for (symbol in marked) attempt {
      val owner = symbol.parentDeclaration
      when {
        symbol is KSClassDeclaration -> classes += symbol
        owner is KSClassDeclaration -> {
          if (owner.classKind != ClassKind.OBJECT && !owner.isMarked()) {
            throw Refused("`${owner.simpleName.asString()}` has no @$MARK, so a test can't have an object of it: mark the class too", symbol)
          }
          classes += owner
        }
        owner != null -> throw Refused("a local declaration can't be opened: move it out of its function", symbol)
        symbol is KSFunctionDeclaration -> functions += function(symbol, null, "")
        symbol is KSPropertyDeclaration -> functions += property(symbol, null, "")
      }
    }
    for (declaration in classes) attempt {
      if (declaration.classKind == ClassKind.OBJECT) {
        val name = name(declaration)
        objects[name] = members(declaration, name, "${declaration.kotlinPath}.")
      } else {
        handle(declaration, own = true)
      }
    }
    while (reached.isNotEmpty()) attempt { handle(reached.removeFirst(), own = false) }
    unique()
  }

  private inline fun attempt(block: () -> Unit) = try {
    block()
  } catch (refused: Refused) {
    refuse(refused)
  }

  private fun unique() {
    val commands = functions + objects.values.flatten() + handles.values.flatMap { it.members }
    for (same in commands.groupBy { it.wire }.values.filter { it.size > 1 }) {
      refuse(
        Refused("`${same[0].wire}` is opened ${same.size} times: mark one of the overloads, or give the others a name in a helper", same[1].at),
      )
    }
    val classes = objects.keys + handles.values.filter { it.constructor != null }.map { it.name }
    for (name in functions.map { it.name }.toSet().intersect(classes)) {
      refuse(Refused("a function and a class are both opened as `$name`: open one of them in a helper of another name", file))
    }
  }

  private fun name(declaration: KSClassDeclaration): String {
    val name = declaration.typescriptName
    val kotlin = declaration.kotlinPath
    val other = named.getOrPut(name) { kotlin }
    if (other != kotlin || name in reserved(file)) {
      val taken = if (other != kotlin) "`$other`" else "the generated TypeScript"
      throw Refused("`$kotlin` and $taken have one name in TypeScript, `$name`: rename one, or use another type in a helper", declaration)
    }
    return name
  }

  private fun visible(declaration: KSDeclaration, at: KSNode) {
    for (part in generateSequence(declaration) { it.parentDeclaration }) {
      val name = part.simpleName.asString()
      if (Modifier.PRIVATE in part.modifiers || Modifier.PROTECTED in part.modifiers) {
        throw Refused("`$name` is ${if (Modifier.PRIVATE in part.modifiers) "private" else "protected"}, and Kotlin opens only what is internal or public to tests: make it internal", at)
      }
      if (Modifier.INTERNAL in part.modifiers && part.origin == Origin.KOTLIN_LIB) {
        throw Refused("`$name` is internal to another module: open it there", at)
      }
    }
  }

  private fun KSDeclaration.isHidden() = Modifier.PRIVATE in modifiers || Modifier.PROTECTED in modifiers

  private fun handle(declaration: KSClassDeclaration, own: Boolean) {
    val name = name(declaration)
    if (handles[name] != null) return
    visible(declaration, declaration)
    val kind = declaration.classKind
    if (kind != ClassKind.CLASS && kind != ClassKind.INTERFACE) {
      throw Refused("a test can hold only an object of a class or an interface: remove @$MARK from `$name`", declaration)
    }
    if (declaration.typeParameters.isNotEmpty()) throw generic(name, declaration)
    if (Modifier.INNER in declaration.modifiers) {
      throw Refused("`$name` is an inner class, which needs an object of the outer one: return it from a function with @$MARK", declaration)
    }
    val kotlin = declaration.kotlinPath
    // Before its members are read, which may have the class itself in their types.
    handles[name] = Handled(name, kotlin, null, null, emptyList())
    val members = members(declaration, name, "arguments.read(\"this\", handle<$kotlin>(\"$name\")).")
    val constructor = if (own) constructor(declaration, name) else null
    handles[name] = Handled(name, kotlin, comment(declaration), constructor, members)
  }

  private fun constructor(declaration: KSClassDeclaration, name: String): Command? {
    val marked = declaration.getDeclaredFunctions().filter { it.isConstructor() && it.isMarked() }.toList()
    if (marked.size > 1) throw Refused("two constructors of `$name` have @$MARK: call one of them in a helper", marked[1])
    val chosen = marked.singleOrNull()
      ?: declaration.primaryConstructor.takeIf { !declaration.selects() && !it.isNullOrHidden() }
      ?: return null
    if (Modifier.ABSTRACT in declaration.modifiers || Modifier.SEALED in declaration.modifiers || declaration.classKind == ClassKind.INTERFACE) {
      if (marked.isEmpty()) return null
      throw Refused("`$name` is abstract: mark the constructor of a class that isn't", chosen)
    }
    visible(chosen, chosen)
    val handle = Shape.Handle(declaration, name, declaration.kotlinPath)
    val hint = "mark the members that a test needs and return `$name` from a helper"
    return Command(null, name, parameters(chosen, hint), handle, comment(declaration), chosen) { "${declaration.kotlinPath}(${it.joinToString()})" }
  }

  private fun KSFunctionDeclaration?.isNullOrHidden() = this == null || isHidden()

  /** Whether the class names what it opens. Otherwise it opens all. */
  private fun KSClassDeclaration.selects() = declarations.any { it !is KSClassDeclaration && it.isMarked() }

  private fun members(declaration: KSClassDeclaration, owner: String, receiver: String): List<Command> {
    val selects = declaration.selects()
    val closes = declaration.getAllSuperTypes().any { it.declaration.simpleName.asString() in setOf("AutoCloseable", "Closeable") }
    fun chosen(member: KSDeclaration) = if (selects) member.isMarked() else !member.isHidden()
    val functions = declaration.getDeclaredFunctions().filter { !it.isConstructor() && chosen(it) }.filterNot {
      val name = it.simpleName.asString()
      // Kotlin's own, and what the end of the handle calls.
      !it.isMarked() && (name in setOf("equals", "hashCode", "toString") || (name == "close" && closes && it.parameters.isEmpty()))
    }
    val commands = mutableListOf<Command>()
    for (member in functions) attempt { commands += function(member, owner, receiver) }
    for (member in declaration.getDeclaredProperties().filter(::chosen)) attempt { commands += property(member, owner, receiver) }
    return commands
  }

  private fun function(declaration: KSFunctionDeclaration, owner: String?, receiver: String): Command {
    val name = declaration.simpleName.asString()
    visible(declaration, declaration)
    if (declaration.typeParameters.isNotEmpty()) throw generic(name, declaration)
    if (declaration.extensionReceiver != null) {
      throw Refused("`$name` is an extension: give what it extends as a parameter of a helper with @$MARK", declaration)
    }
    val path = if (owner == null) topLevel(declaration) else kotlinName(name)
    val returned = checkNotNull(declaration.returnType)
    val result = returned.resolve().let { if (it.isUnit()) null else shape(it, "what `$name` returns", returned) }
    val parameters = parameters(declaration, "use another type in a helper with @$MARK")
    return Command(owner, name, parameters, result, comment(declaration), declaration) { "$receiver$path(${it.joinToString()})" }
  }

  private fun property(declaration: KSPropertyDeclaration, owner: String?, receiver: String): List<Command> {
    val name = declaration.simpleName.asString()
    visible(declaration, declaration)
    if (declaration.extensionReceiver != null) {
      throw Refused("`$name` is an extension: read it in a helper with @$MARK", declaration)
    }
    val path = if (owner == null) topLevel(declaration) else kotlinName(name)
    val shape = shape(declaration.type.resolve(), "`$name`", declaration)
    val read = Command(owner, name, emptyList(), shape, comment(declaration), declaration) { "$receiver$path" }
    val setter = declaration.setter
    if (!declaration.isMutable || setter == null || Modifier.PRIVATE in setter.modifiers || Modifier.PROTECTED in setter.modifiers) {
      return listOf(read)
    }
    val set = "set${name.replaceFirstChar(Char::uppercaseChar)}"
    return listOf(read, Command(owner, set, listOf(Parameter("value", shape)), null, "Sets `$name`.", declaration) { "$receiver$path = ${it.single()}" })
  }

  private fun topLevel(declaration: KSDeclaration) = declaration.kotlinPath

  private fun parameters(declaration: KSFunctionDeclaration, hint: String) = declaration.parameters.map { parameter ->
    val name = checkNotNull(parameter.name).asString()
    if (parameter.isVararg) throw Refused("`$name` is a vararg: take a list in a helper with @$MARK", parameter)
    Parameter(name, shape(parameter.type.resolve(), "`$name`", parameter, hint))
  }

  private fun generic(name: String, at: KSNode) =
    Refused("`$name` has type parameters, for which a test has no types: call it with real ones in a helper with @$MARK", at)

  private fun KSType.isUnit() = !isMarkedNullable && declaration.qualifiedName?.asString() == "kotlin.Unit"

  private fun shape(
    type: KSType,
    what: String,
    at: KSNode,
    hint: String = "use another type in a helper with @$MARK",
    inData: Boolean = false,
  ): Shape {
    val declaration = type.declaration
    if (type.isError) throw Refused("the type of $what isn't found: `$type`", at)
    if (declaration is KSTypeAlias) {
      if (declaration.typeParameters.isNotEmpty()) throw Refused("$what is a generic type alias: write out its type", at)
      val target = declaration.type.resolve()
      return shape(if (type.isMarkedNullable) target.makeNullable() else target, what, at, hint, inData)
    }
    if (type.isMarkedNullable) return Shape.Nullable(shape(type.makeNotNullable(), what, at, hint, inData))
    val name = declaration.qualifiedName?.asString()
    scalars[name]?.let { return it }
    fun argument(index: Int): Shape {
      val argument = type.arguments[index]
      if (argument.variance == Variance.STAR) throw Refused("$what is a `$type`, whose values have no type: $hint", at)
      return shape(checkNotNull(argument.type).resolve(), what, at, hint, inData)
    }
    when (name) {
      "kotlin.collections.List" -> return Shape.Many("list", argument(0))
      "kotlin.collections.Set" -> return Shape.Many("set", argument(0))
      "kotlin.collections.Map" -> {
        val key = argument(0)
        if (key !== scalars["kotlin.String"] && key !is Shape.Named) {
          throw Refused("$what is a map whose keys aren't strings or an enum, as JavaScript's are: use a list of pairs in a data class", at)
        }
        return Shape.Keyed(key, argument(1))
      }
    }
    if (declaration !is KSClassDeclaration) throw Refused("$what is a `$type`, which JSON can't carry: $hint", at)
    if (declaration.isMarked()) {
      if (inData) throw Refused("$what is a `$type`, which stays in Kotlin, so no data class carries it: return it from a function of its own", at)
      visible(declaration, at)
      reached += declaration
      return Shape.Handle(declaration, name(declaration), declaration.kotlinPath)
    }
    if (declaration.classKind == ClassKind.ENUM_CLASS) {
      visible(declaration, at)
      val named = name(declaration)
      enums.getOrPut(named) {
        declaration.declarations.filterIsInstance<KSClassDeclaration>().filter { it.classKind == ClassKind.ENUM_ENTRY }
          .map { it.simpleName.asString() }.toList()
      }
      return Shape.Named(declaration, named, declaration.kotlinPath)
    }
    if (Modifier.DATA in declaration.modifiers && declaration.classKind == ClassKind.CLASS) {
      visible(declaration, at)
      if (declaration.typeParameters.isNotEmpty()) throw Refused("$what is a `$type`, and a generic data class isn't supported: $hint", at)
      val named = name(declaration)
      if (named !in data) fields(declaration, named, what, at)
      return Shape.Fields(declaration, named)
    }
    val fix = if (declaration.origin == Origin.KOTLIN) "mark its class with @$MARK for a handle, or $hint" else hint
    throw Refused("$what is a `$type`, which is no plain value, list, set, map, enum or data class: $fix", at)
  }

  private fun fields(declaration: KSClassDeclaration, name: String, what: String, at: KSNode) {
    val constructor = checkNotNull(declaration.primaryConstructor)
    // First, since a field may have the class itself in its type.
    data[name] = DataClass(name, declaration.kotlinPath, null, emptyList())
    visible(constructor, if (declaration.origin == Origin.KOTLIN) constructor else at)
    val properties = declaration.getDeclaredProperties().associateBy { it.simpleName.asString() }
    val fields = constructor.parameters.map { parameter ->
      val field = checkNotNull(parameter.name).asString()
      val place = if (declaration.origin == Origin.KOTLIN) parameter else at
      if (properties[field]?.isHidden() == true) {
        throw Refused("`$name.$field` is private, so $what can't be written as JSON: make it internal", place)
      }
      Parameter(field, shape(parameter.type.resolve(), "`$name.$field`", place, inData = true))
    }
    data[name] = DataClass(name, declaration.kotlinPath, comment(declaration), fields)
  }
}

fun reserved(file: KSFile) = setOf("Promise", "AsyncDisposable", "RexcCall", "${pascal(file.fileName.removeSuffix(".kt"))}Commands")

private fun KSAnnotated.isMarked() = marks().any()

private fun KSAnnotated.marks() = annotations.filter {
  it.shortName.asString() == MARK && it.annotationType.resolve().declaration.qualifiedName?.asString() == MARK_NAME
}

private fun comment(declaration: KSDeclaration) = declaration.docString?.trim()?.takeIf(String::isNotEmpty)

private val scalars: Map<String?, Shape> = buildMap {
  for (type in listOf("Byte", "Short", "Int", "Long", "UByte", "UShort", "UInt", "ULong", "Float", "Double")) {
    put("kotlin.$type", Shape.Scalar("RexcCodecs.${codec(type)}", "number"))
  }
  for (type in listOf("Byte", "Short", "Int", "Long", "Float", "Double")) {
    put("kotlin.${type}Array", Shape.Scalar("RexcCodecs.${codec(type)}Array", "number[]"))
  }
  put("kotlin.Boolean", Shape.Scalar("RexcCodecs.boolean", "boolean"))
  put("kotlin.BooleanArray", Shape.Scalar("RexcCodecs.booleanArray", "boolean[]"))
  put("kotlin.String", Shape.Scalar("RexcCodecs.string", "string"))
  put("kotlin.Char", Shape.Scalar("RexcCodecs.char", "string"))
}

private fun codec(type: String) = type.replaceFirstChar(Char::lowercaseChar)
