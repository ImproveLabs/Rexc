package dev.improve.rexc.testing.generator

import com.google.devtools.ksp.impl.KotlinSymbolProcessing
import com.google.devtools.ksp.processing.KSPJvmConfig
import com.google.devtools.ksp.processing.KSPLogger
import com.google.devtools.ksp.symbol.FileLocation
import com.google.devtools.ksp.symbol.KSNode
import java.io.File
import kotlin.system.exitProcess
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** Prints errors as the Kotlin compiler does, so that an editor or a terminal links them. */
private class Printer : KSPLogger {
  var failed = false

  private fun print(kind: String, message: String, symbol: KSNode?) {
    val place = (symbol?.location as? FileLocation)?.let { "file://${it.filePath}:${it.lineNumber} " }.orEmpty()
    System.err.println("$kind: $place$message")
  }

  override fun logging(message: String, symbol: KSNode?) = Unit
  override fun info(message: String, symbol: KSNode?) = Unit
  override fun warn(message: String, symbol: KSNode?) = print("w", message, symbol)
  override fun error(message: String, symbol: KSNode?) {
    failed = true
    print("e", message, symbol)
  }
  override fun exception(e: Throwable) {
    failed = true
    e.printStackTrace()
  }
}

/**
 * `<request.json>`, which has the project's sources and classpath. Writes the Kotlin of the test compilation into `kotlin`, and
 * `clients`: a JSON object of the TypeScript clients by their path from the project's folder.
 */
fun main(arguments: Array<String>) {
  val request = Json.parseToJsonElement(File(arguments.single()).readText()).jsonObject
  fun text(name: String) = request.getValue(name).jsonPrimitive.content
  fun files(name: String) = (request.getValue(name) as JsonArray).jsonArray.map { File(it.jsonPrimitive.content) }
  val work = File(text("work"))
  val clients = sortedMapOf<String, String>()
  val printer = Printer()
  val project = File(text("project"))
  val kotlin = File(text("kotlin"))
  val config = KSPJvmConfig.Builder().apply {
    moduleName = text("name")
    sourceRoots = files("sources")
    javaSourceRoots = files("javaSources")
    libraries = files("libraries")
    jdkHome = File(text("jdk"))
    jvmTarget = "17"
    languageVersion = text("languageVersion")
    apiVersion = languageVersion
    projectBaseDir = project
    outputBaseDir = work
    cachesDir = work.resolve("caches")
    classOutputDir = work.resolve("classes")
    javaOutputDir = work.resolve("java")
    kotlinOutputDir = work.resolve("kotlin")
    resourceOutputDir = work.resolve("resources")
  }.build()
  // For a device: the folders of its tests. The clients of the others are those of the unit tests.
  val device = request["device"]?.let { _ -> files("device") }
  val provider = TestsProvider(project, text("name"), text("typescriptFile"), device) { file ->
    if (file.hasClient) clients[file.typescriptPath] = file.typescript
    val target = kotlin.resolve(file.kotlinPath)
    target.parentFile.mkdirs()
    target.writeText(file.kotlin)
  }
  val code = KotlinSymbolProcessing(config, listOf(provider), printer).execute()
  if (!printer.failed && code == KotlinSymbolProcessing.ExitCode.OK) {
    File(text("clients")).writeText(JsonObject(clients.mapValues { JsonPrimitive(it.value) }).toString())
  }
  // KSP leaves threads that would keep the process.
  exitProcess(if (printer.failed || code != KotlinSymbolProcessing.ExitCode.OK) 1 else 0)
}
