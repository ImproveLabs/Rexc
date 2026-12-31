package dev.improve.rexc.testing.generator

/** The two sides of one Kotlin file: what serves its marked declarations, and the client that calls them. */
class Writer(private val file: Reader, private val name: String, packageName: String, private val header: String, private val onDevice: Boolean) {
  val serves = "${name}RexcTests"
  private val packagePath = packageName.split(".").filter(String::isNotEmpty).joinToString(".", transform = ::kotlinName)
  private val main = listOf(packageName, serves).filter(String::isNotEmpty).joinToString(".")
  private val constructors = file.handles.values.mapNotNull { it.constructor }
  private val commands = file.functions + file.objects.values.flatten() + constructors + file.handles.values.flatMap { it.members }

  fun kotlin(): String = buildString {
    appendLine("// $header")
    appendLine("@file:Suppress(\"warnings\")")
    if (packagePath.isNotEmpty()) appendLine("\npackage $packagePath")
    appendLine("\nimport dev.improve.rexc.testing.RexcCodec")
    appendLine("import dev.improve.rexc.testing.RexcCodecs")
    appendLine("import dev.improve.rexc.testing.RexcFields")
    appendLine("import dev.improve.rexc.testing.RexcTestCommands")
    val server = if (onDevice) "RexcDeviceTests" else if (file.onRobolectric) "serveRobolectric" else "serveJvm"
    appendLine("import dev.improve.rexc.testing.$server")
    appendLine("import kotlinx.serialization.json.JsonElement")
    appendLine("import kotlinx.serialization.json.JsonNull")
    appendLine("import kotlinx.serialization.json.JsonObject")
    appendLine("\ninternal class $serves : RexcTestCommands()${if (onDevice) ", RexcDeviceTests" else ""} {")
    appendLine("  override suspend fun run(command: String, arguments: RexcFields): JsonElement = when (command) {")
    for (command in commands) {
      val call = command.kotlin(command.parameters.map { "arguments.read(${quoted(it.name)}, ${it.shape.codec})" })
      val done = command.result?.let { "answer(${it.codec}, $call)" } ?: "{ $call; JsonNull }"
      appendLine("    ${quoted(command.wire)} -> $done")
    }
    for (handle in file.handles.values) appendLine("    ${quoted("~${handle.name}")} -> dispose(arguments)")
    appendLine("    else -> unknown(command)")
    appendLine("  }")
    for (type in file.data.values) appendCodec(type)
    if (onDevice) {
      val registry = "get() = androidx.test.platform.app.InstrumentationRegistry"
      appendLine("\n  override val instrumentation: android.app.Instrumentation $registry.getInstrumentation()")
      appendLine("  override val arguments: android.os.Bundle $registry.getArguments()")
    } else {
      appendLine("\n  companion object {")
      val start = if (file.onRobolectric) "serveRobolectric($serves::class.java)" else "serveJvm { $serves() }"
      appendLine("    @JvmStatic fun main(arguments: Array<String>) = $start")
      appendLine("  }")
    }
    appendLine("}")
  }

  private fun StringBuilder.appendCodec(type: DataClass) {
    appendLine("\n  private object ${type.name}Codec : RexcCodec<${type.kotlin}>() {")
    appendLine("    override fun read(json: JsonElement, at: String): ${type.kotlin} {")
    appendLine("      val fields = RexcFields(json, at)")
    val read = type.fields.joinToString { "fields.read(${quoted(it.name)}, ${it.shape.codec})" }
    appendLine("      return ${type.kotlin}($read)")
    appendLine("    }")
    appendLine("\n    override fun write(value: ${type.kotlin}, at: String): JsonElement = JsonObject(mapOf(")
    for (field in type.fields) {
      val at = "\"\$at.\" + ${quoted(field.name)}"
      appendLine("      ${quoted(field.name)} to ${field.shape.codec}.write(value.${kotlinName(field.name)}, $at),")
    }
    appendLine("    ))")
    appendLine("  }")
  }

  fun typescript(): String = buildString {
    appendLine("// $header")
    appendLine("\n/** Carries a command and its arguments to Kotlin, and its answer back. */")
    appendLine("export type RexcCall = (command: string, args: { [name: string]: unknown }) => Promise<unknown>;")
    for ((name, entries) in file.enums) {
      appendLine("\nexport type $name = ${entries.joinToString(" | ") { "\"$it\"" }.ifEmpty { "never" }};")
    }
    for (type in file.data.values) {
      appendLine()
      appendComment(type.comment, "")
      appendLine("export type ${type.name} = {")
      for (field in type.fields) appendLine("  ${typescriptKey(field.name)}: ${field.shape.typescript};")
      appendLine("};")
    }
    for (handle in file.handles.values) {
      appendLine()
      appendComment(listOfNotNull(handle.comment, "An object that stays in Kotlin until it is disposed.").joinToString("\n\n"), "")
      appendLine("export interface ${handle.name} extends AsyncDisposable {")
      for (member in handle.members) appendSignature(member, "  ")
      appendLine("  /** What names it in the arguments of a call. */")
      appendLine("  toJSON: () => `${handle.name}#\${string}`;")
      appendLine("}")
    }
    appendLine("\nexport interface ${name}Commands {")
    for (command in file.functions + constructors) appendSignature(command, "  ")
    for ((owner, members) in file.objects) {
      appendLine("  $owner: {")
      for (member in members) appendSignature(member, "    ")
      appendLine("  };")
    }
    appendLine("}")

    appendLine("\n/** The Kotlin of `$name.kt` over `call`, which has it run a command and rejects with what that throws. */")
    appendLine("export function create$name(call: RexcCall): ${name}Commands {")
    if (commands.isNotEmpty()) {
      appendLine("  const \$run = <T>(command: string, args: { [name: string]: unknown }) => call(command, args) as Promise<T>;")
    }
    for (handle in file.handles.values) {
      appendLine("  const ${handle.name}\$ = (id: any): ${handle.name} => ({")
      for (member in handle.members) appendCall(member, "    ", self = true)
      appendLine("    toJSON: () => id,")
      appendLine("    [Symbol.asyncDispose]: async () => void (await call(\"~${handle.name}\", { this: id })),")
      appendLine("  });")
    }
    appendLine("  return {")
    for (command in file.functions + constructors) appendCall(command, "    ", self = false)
    for ((owner, members) in file.objects) {
      appendLine("    $owner: {")
      for (member in members) appendCall(member, "      ", self = false)
      appendLine("    },")
    }
    appendLine("  };")
    appendLine("}")
    appendLine("\n/** The class whose `main` serves them, in the project's tests. */")
    appendLine("export const serves$name = \"$main\";")
  }

  private fun StringBuilder.appendComment(comment: String?, indent: String) {
    if (comment == null) return
    val lines = comment.replace("*/", "*\\/").lines().map(String::trim)
    if (lines.size == 1) {
      appendLine("$indent/** ${lines[0]} */")
      return
    }
    appendLine("$indent/**")
    for (line in lines) appendLine("$indent * $line".trimEnd())
    appendLine("$indent */")
  }

  private fun StringBuilder.appendSignature(command: Command, indent: String) {
    appendComment(command.comment, indent)
    val parameters = command.parameters.mapIndexed { index, it -> "${typescriptParameter(it.name, index)}: ${it.shape.typescript}" }
    appendLine("$indent${typescriptKey(command.name)}: (${parameters.joinToString()}) => Promise<${command.result?.typescript ?: "void"}>;")
  }

  private fun StringBuilder.appendCall(command: Command, indent: String, self: Boolean) {
    val names = command.parameters.mapIndexed { index, it -> typescriptParameter(it.name, index) }
    val fields = command.parameters.zip(names) { it, name -> if (it.name == name) name else "${typescriptKey(it.name)}: $name" }
    val all = (if (self) listOf("this: id") else emptyList()) + fields
    val arguments = if (all.isEmpty()) "{}" else "{ ${all.joinToString()} }"
    val wrapped = command.result?.wrapped("answer")
    val type = if (wrapped == null) "" else "<any>"
    val call = "\$run$type(${typescriptString(command.wire)}, $arguments)"
    appendLine("$indent${typescriptKey(command.name)}: (${names.joinToString()}) => $call${wrapped?.let { ".then((answer) => $it)" }.orEmpty()},")
  }
}
