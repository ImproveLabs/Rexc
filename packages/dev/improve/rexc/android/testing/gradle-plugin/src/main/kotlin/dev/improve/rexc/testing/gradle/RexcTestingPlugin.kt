package dev.improve.rexc.testing.gradle

import org.gradle.api.Plugin
import org.gradle.api.Project
import org.gradle.api.artifacts.Configuration
import org.gradle.api.file.FileCollection
import org.gradle.api.plugins.JavaPluginExtension
import org.gradle.api.provider.ListProperty
import org.gradle.api.provider.Property
import org.gradle.api.tasks.SourceSetContainer
import org.gradle.api.tasks.testing.Test
import org.gradle.jvm.toolchain.JavaToolchainService
import org.jetbrains.kotlin.gradle.dsl.KotlinJvmProjectExtension
import org.jetbrains.kotlin.gradle.tasks.KotlinCompile

/** `rexcTesting { … }` of a project. */
interface RexcTestingExtension {
  /** The name of the TypeScript beside a Kotlin file. `{name}` is the Kotlin file's, in kebab case. */
  val typescriptFile: Property<String>

  /** For the process of each test, besides those of the project's unit tests. */
  val jvmArguments: ListProperty<String>

  /** The variant of an Android module whose sources and unit tests are used. */
  val variant: Property<String>

  /**
   * More variants to start tests with, such as one that leaves something out. `rexcTestingPrepareRelease` compiles `release` and
   * writes `rexc-testing/release/launch.json`.
   */
  val otherVariants: ListProperty<String>
}

/** What a kind of project has to say. */
internal class Tested(
  /** What the compiler reads of the code and its unit tests, generated folders included. */
  val kotlin: FileCollection,
  val java: FileCollection,
  /** Those of them that are written by hand, and so have the TypeScript. */
  val written: FileCollection,
  /** What both are compiled against. */
  val libraries: FileCollection,
  /** The task that compiles the unit tests, and the one that runs them. */
  val compileTests: String,
  val runTests: String,
  /** What the names of its tasks end with: nothing, or the name of one of `otherVariants`. */
  val suffix: String = "",
)

/**
 * Opens what `@RexcTest` marks to tests in TypeScript (REXC.md, "Tests in TypeScript"). What it generates is compiled with the
 * project's unit tests, which Kotlin lets see what is internal to `main`; `main` itself gets only an annotation that isn't
 * compiled. A test's process starts as the project's own unit tests do.
 */
class RexcTestingPlugin : Plugin<Project> {
  override fun apply(project: Project) {
    val extension = project.extensions.create("rexcTesting", RexcTestingExtension::class.java)
    extension.typescriptFile.convention("{name}-commands.gen.ts")
    extension.variant.convention("debug")
    var found = false
    project.plugins.withId("org.jetbrains.kotlin.jvm") {
      found = true
      dependencies(project)
      val kotlin = project.extensions.getByType(KotlinJvmProjectExtension::class.java)
      val java = project.extensions.getByType(SourceSetContainer::class.java)
      val sets = listOf("main", "test")
      val sources = project.files(sets.map { kotlin.sourceSets.getByName(it).kotlin.sourceDirectories })
      register(
        project, extension,
        Tested(
          kotlin = sources,
          java = project.files(sets.map { java.getByName(it).java.sourceDirectories }),
          written = sources,
          libraries = project.files(sets.map { project.configurations.named(java.getByName(it).compileClasspathConfigurationName) }),
          compileTests = "compileTestKotlin",
          runTests = "test",
        ),
      )
    }
    for (id in listOf("com.android.library", "com.android.application")) {
      project.plugins.withId(id) {
        found = true
        dependencies(project)
        // A class of its own, since the Android plugin's classes are missing from other projects.
        androidVariant(project, extension) { register(project, extension, it) }
      }
    }
    project.afterEvaluate {
      check(found) {
        "dev.improve.rexc.testing needs org.jetbrains.kotlin.jvm, com.android.library or com.android.application in ${project.path}"
      }
    }
  }

  private fun artifact(name: String): String {
    val version = checkNotNull(javaClass.getResource("/dev/improve/rexc/testing/version.txt")).readText()
    return "dev.improve.rexc:$name:$version"
  }

  private fun dependencies(project: Project) {
    project.dependencies.add("compileOnly", artifact("annotations"))
    project.dependencies.add("testCompileOnly", artifact("annotations"))
    project.dependencies.add("testImplementation", artifact("runtime"))
  }

  private fun register(project: Project, extension: RexcTestingExtension, tested: Tested) {
    val generator: Configuration = project.configurations.findByName("rexcTestingGenerator")
      ?: project.configurations.create("rexcTestingGenerator") {
        it.isCanBeConsumed = false
        it.isCanBeResolved = true
        project.dependencies.add(it.name, artifact("generator"))
      }
    val tasks = project.tasks
    val launcher = project.extensions.getByType(JavaToolchainService::class.java)
      .launcherFor(project.extensions.getByType(JavaPluginExtension::class.java).toolchain)
    val suffix = tested.suffix.replaceFirstChar(Char::uppercaseChar)
    val folder = project.layout.buildDirectory.dir(listOf("rexc-testing", tested.suffix).filter(String::isNotEmpty).joinToString("/"))

    val generate = tasks.register("rexcTestingGenerate$suffix", GenerateTests::class.java) { task ->
      task.description = "Writes what serves the declarations with @RexcTest, and the TypeScript that calls them, into the build folder."
      task.projectName.set(project.name)
      task.projectFolder.set(project.projectDir.absolutePath)
      task.typescriptFile.set(extension.typescriptFile)
      task.languageVersion.set(
        project.provider {
          val compile = tasks.named(tested.compileTests, KotlinCompile::class.java).get()
          compile.compilerOptions.languageVersion.orNull?.version ?: LANGUAGE_VERSION
        },
      )
      task.sources.from(tested.kotlin)
      task.javaSources.from(tested.java)
      task.libraries.from(tested.libraries)
      task.generator.from(generator)
      task.launcher.set(launcher)
      task.kotlin.set(folder.map { it.dir("kotlin") })
      task.clients.set(folder.map { it.file("clients.json") })
    }
    // Not into the source set, whose folders `generate` reads.
    tasks.withType(KotlinCompile::class.java).matching { it.name == tested.compileTests }.configureEach {
      it.source(generate.flatMap { task -> task.kotlin })
    }

    // What is generated isn't a test of theirs, and a project may have no other.
    tasks.withType(Test::class.java).matching { it.name == tested.runTests }.configureEach { it.failOnNoDiscoveredTests.convention(false) }

    fun clients(name: String, about: String, onlyCheck: Boolean) = tasks.register(name, WriteClients::class.java) { task ->
      task.group = GROUP
      task.description = about
      task.projectName.set(project.name)
      task.projectFolder.set(project.projectDir)
      task.sources.from(tested.written)
      task.clients.set(generate.flatMap { it.clients })
      task.onlyCheck.set(onlyCheck)
      task.fix.set("${if (project.path == ":") "" else project.path}:rexcTestingTypes")
    }
    // The TypeScript is that of one variant.
    if (suffix.isEmpty()) {
      clients("rexcTestingTypes", "Writes the TypeScript of the declarations with @RexcTest beside their Kotlin, to be committed.", false)
      val check = clients("rexcTestingCheck", "Fails if the committed TypeScript differs from the declarations with @RexcTest.", true)
      tasks.named("check") { it.dependsOn(check) }
    }

    // As a provider of its own: one of the task's would run the unit tests first.
    fun <T : Any> ofTests(read: (Test) -> T?) = project.provider { read(tasks.named(tested.runTests, Test::class.java).get()) }
    tasks.register("rexcTestingPrepare$suffix", WriteLaunch::class.java) { task ->
      task.group = GROUP
      task.description = "Compiles the Kotlin that tests in TypeScript call, and says how to start it in rexc-testing/launch.json."
      // What the project has its unit tests wait for, such as a native library.
      task.dependsOn(ofTests { it.taskDependencies })
      task.classpath.from(ofTests { it.classpath })
      task.java.set(ofTests { it.javaLauncher.orNull }.orElse(launcher).map { it.executablePath.asFile.absolutePath })
      task.jvmArguments.set(ofTests { it.allJvmArgs }.zip(extension.jvmArguments) { tests, own -> tests + own })
      task.environment.set(ofTests { test -> test.environment.mapValues { "${it.value}" }.filter { (name, value) -> System.getenv(name) != value } })
      task.folder.set(ofTests { it.workingDir.absolutePath })
      task.launch.set(folder.map { it.file("launch.json") })
    }
  }

  private companion object {
    const val GROUP = "verification"
    /** What the generator reads if the project sets none. */
    const val LANGUAGE_VERSION = "2.3"
  }
}
