package dev.improve.rexc.testing.gradle

import org.gradle.api.Plugin
import org.gradle.api.Project
import org.gradle.api.artifacts.Configuration
import org.gradle.api.plugins.JavaPluginExtension
import org.gradle.api.provider.ListProperty
import org.gradle.api.provider.Property
import org.gradle.api.tasks.SourceSetContainer
import org.gradle.jvm.toolchain.JavaToolchainService
import org.jetbrains.kotlin.gradle.dsl.KotlinJvmProjectExtension
import org.jetbrains.kotlin.gradle.tasks.KotlinCompile

/** `rexcTesting { … }` of a project. */
interface RexcTestingExtension {
  /** The name of the TypeScript beside a Kotlin file. `{name}` is the Kotlin file's, in kebab case. */
  val typescriptFile: Property<String>

  /** For the process of each test, such as system properties. */
  val jvmArguments: ListProperty<String>
}

/**
 * Opens what `@RexcTest` marks to tests in TypeScript (REXC.md, "Tests in TypeScript"). What it generates is compiled with the
 * project's tests, which Kotlin lets see what is internal to `main`; `main` itself gets only an annotation that isn't compiled.
 */
class RexcTestingPlugin : Plugin<Project> {
  override fun apply(project: Project) {
    val extension = project.extensions.create("rexcTesting", RexcTestingExtension::class.java)
    extension.typescriptFile.convention("{name}-commands.gen.ts")
    var found = false
    project.plugins.withId("org.jetbrains.kotlin.jvm") {
      found = true
      jvm(project, extension)
    }
    project.afterEvaluate {
      check(found) { "dev.improve.rexc.testing needs the plugin org.jetbrains.kotlin.jvm in ${project.path}: it can't test Android yet" }
    }
  }

  private fun jvm(project: Project, extension: RexcTestingExtension) {
    val version = checkNotNull(javaClass.getResource("/dev/improve/rexc/testing/version.txt")).readText()
    fun artifact(name: String) = "dev.improve.rexc:$name:$version"
    val dependencies = project.dependencies
    dependencies.add("compileOnly", artifact("annotations"))
    dependencies.add("testCompileOnly", artifact("annotations"))
    dependencies.add("testImplementation", artifact("runtime"))
    val generator: Configuration = project.configurations.create("rexcTestingGenerator") {
      it.isCanBeConsumed = false
      it.isCanBeResolved = true
    }
    dependencies.add(generator.name, artifact("generator"))

    val launcher = project.extensions.getByType(JavaToolchainService::class.java)
      .launcherFor(project.extensions.getByType(JavaPluginExtension::class.java).toolchain)
    val kotlin = project.extensions.getByType(KotlinJvmProjectExtension::class.java)
    val java = project.extensions.getByType(SourceSetContainer::class.java)
    val folder = project.layout.buildDirectory.dir("rexc-testing")
    val compile = project.tasks.named("compileTestKotlin", KotlinCompile::class.java)

    val generate = project.tasks.register("rexcTestingGenerate", GenerateTests::class.java) { task ->
      task.description = "Writes what serves the declarations with @RexcTest, and the TypeScript that calls them, into the build folder."
      task.projectName.set(project.name)
      task.projectFolder.set(project.projectDir.absolutePath)
      task.typescriptFile.set(extension.typescriptFile)
      task.languageVersion.set(compile.flatMap { it.compilerOptions.languageVersion }.map { it.version }.orElse(LANGUAGE_VERSION))
      for (name in listOf("main", "test")) {
        task.sources.from(kotlin.sourceSets.getByName(name).kotlin.sourceDirectories)
        task.javaSources.from(java.getByName(name).java.sourceDirectories)
        task.libraries.from(java.getByName(name).let { project.configurations.named(it.compileClasspathConfigurationName) })
      }
      task.generator.from(generator)
      task.launcher.set(launcher)
      task.kotlin.set(folder.map { it.dir("kotlin") })
      task.clients.set(folder.map { it.file("clients.json") })
    }
    // Not into the source set, whose folders `generate` reads.
    compile.configure { it.source(generate.flatMap { task -> task.kotlin }) }

    fun clients(name: String, about: String, onlyCheck: Boolean) = project.tasks.register(name, WriteClients::class.java) { task ->
      task.group = GROUP
      task.description = about
      task.projectName.set(project.name)
      task.projectFolder.set(project.projectDir)
      task.sources.from(kotlin.sourceSets.getByName("main").kotlin.sourceDirectories, kotlin.sourceSets.getByName("test").kotlin.sourceDirectories)
      task.clients.set(generate.flatMap { it.clients })
      task.onlyCheck.set(onlyCheck)
      task.fix.set("${if (project.path == ":") "" else project.path}:rexcTestingTypes")
    }
    clients("rexcTestingTypes", "Writes the TypeScript of the declarations with @RexcTest beside their Kotlin, to be committed.", false)
    val check = clients("rexcTestingCheck", "Fails if the committed TypeScript differs from the declarations with @RexcTest.", true)
    project.tasks.named("check") { it.dependsOn(check) }

    project.tasks.register("rexcTestingPrepare", WriteLaunch::class.java) { task ->
      task.group = GROUP
      task.description = "Compiles the Kotlin that tests in TypeScript call, and says how to start it in rexc-testing/launch.json."
      task.classpath.from(java.getByName("test").runtimeClasspath)
      task.java.set(launcher.map { it.executablePath.asFile.absolutePath })
      task.jvmArguments.set(extension.jvmArguments)
      task.folder.set(project.projectDir.absolutePath)
      task.launch.set(folder.map { it.file("launch.json") })
    }
  }

  private companion object {
    const val GROUP = "verification"
    /** What the generator reads if the project sets none. */
    const val LANGUAGE_VERSION = "2.3"
  }
}
