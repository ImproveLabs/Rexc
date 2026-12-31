package dev.improve.rexc.testing.generator

import com.google.devtools.ksp.symbol.KSDeclaration

private val hardKeywords = setOf(
  "as", "break", "class", "continue", "do", "else", "false", "for", "fun", "if", "in", "interface", "is", "null", "object",
  "package", "return", "super", "this", "throw", "true", "try", "typealias", "typeof", "val", "var", "when", "while",
)

private val typescriptReserved = setOf(
  "arguments", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else",
  "enum", "eval", "export", "extends", "false", "finally", "for", "function", "if", "implements", "import", "in", "instanceof",
  "interface", "let", "new", "null", "package", "private", "protected", "public", "return", "static", "super", "switch",
  "this", "throw", "true", "try", "typeof", "var", "void", "while", "with", "yield",
  // What the generated functions use.
  "id", "call",
)

private val identifier = Regex("[A-Za-z_][A-Za-z0-9_]*")

fun kotlinName(name: String): String = if (name in hardKeywords || !identifier.matches(name)) "`$name`" else name

/** `name` where Kotlin's strings would take a `$` for a template. */
fun quoted(name: String): String = "\"${name.replace("\\", "\\\\").replace("\"", "\\\"").replace("$", "\\$")}\""

val KSDeclaration.kotlinPath: String
  get() = checkNotNull(qualifiedName).asString().split(".").joinToString(".", transform = ::kotlinName)

/** A nested class is `OuterInner`, and a companion `OuterCompanion`. */
val KSDeclaration.typescriptName: String
  get() = generateSequence(this) { it.parentDeclaration }.toList().asReversed()
    .joinToString("") { it.simpleName.asString().replace(Regex("[^A-Za-z0-9_]"), "_") }

fun typescriptString(text: String): String = "\"${text.replace("\\", "\\\\").replace("\"", "\\\"")}\""

fun typescriptKey(name: String): String = if (identifier.matches(name)) name else typescriptString(name)

fun typescriptParameter(name: String, index: Int): String = when {
  !identifier.matches(name) -> "argument$index"
  name in typescriptReserved -> "${name}_"
  else -> name
}

/** `WindowNumbers.kt` is `WindowNumbers`, and `window-numbers.kt` too. */
fun pascal(file: String): String = file.split(Regex("[^A-Za-z0-9]+")).filter(String::isNotEmpty)
  .joinToString("") { it.replaceFirstChar(Char::uppercaseChar) }.let { if (it.first().isDigit()) "_$it" else it }

/** `WindowNumbers` is `window-numbers`. */
fun kebab(file: String): String = file.replace(Regex("([a-z0-9])([A-Z])"), "$1-$2")
  .replace(Regex("([A-Z])([A-Z][a-z])"), "$1-$2").replace(Regex("[^A-Za-z0-9]+"), "-").trim('-').lowercase()
