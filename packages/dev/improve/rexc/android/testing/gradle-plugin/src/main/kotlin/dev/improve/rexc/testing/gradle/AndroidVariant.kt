package dev.improve.rexc.testing.gradle

import com.android.build.api.variant.AndroidComponentsExtension
import com.android.build.api.variant.Component
import com.android.build.api.variant.HasUnitTest
import com.android.build.api.variant.SourceDirectories
import com.android.build.api.variant.Sources
import com.android.build.api.variant.Variant
import org.gradle.api.Project
import org.gradle.api.artifacts.Configuration
import org.gradle.api.artifacts.type.ArtifactTypeDefinition
import org.gradle.api.file.FileCollection

/** Calls `use` with the variant that `rexcTesting { variant }` names. */
internal fun androidVariant(project: Project, extension: RexcTestingExtension, use: (Tested) -> Unit) {
  val android = project.extensions.getByType(AndroidComponentsExtension::class.java)
  val names = mutableListOf<String>()
  var found = false
  android.onVariants(android.selector().all()) { variant ->
    names += variant.name
    if (variant.name != extension.variant.get()) return@onVariants
    found = true
    val tests = (variant as? HasUnitTest)?.unitTest
      ?: error("the variant ${variant.name} of ${project.path} has no unit tests, into which what @RexcTest opens is compiled: turn them on, or set rexcTesting { variant }")
    val run = "test${tests.name.replaceFirstChar(Char::uppercaseChar)}"
    use(tested(project, android, variant, tests, written = listOf(variant.sources, tests.sources), runTests = run))
  }
  project.afterEvaluate {
    check(found) { "${project.path} has no variant ${extension.variant.get()}: set rexcTesting { variant } to one of ${names.joinToString()}" }
  }
}

/** The code of a variant with that of its unit or device tests. The TypeScript of `written` is theirs. */
internal fun tested(
  project: Project,
  android: AndroidComponentsExtension<*, *, *>,
  variant: Variant,
  tests: Component,
  written: List<Sources>,
  runTests: String?,
): Tested {
  val sources = listOf(variant.sources, tests.sources)
  // The old Kotlin plugin also compiles the Kotlin in Java's folders. Android's own doesn't.
  val mixed = project.plugins.hasPlugin("org.jetbrains.kotlin.android")
  fun kotlin(of: List<Sources>) = (of.map { it.kotlin } + if (mixed) of.map { it.java } else emptyList()).filterNotNull()
  fun all(directories: List<SourceDirectories.Flat>) = project.files(directories.map { it.all })
  return Tested(
    kotlin = all(kotlin(sources)),
    java = all(sources.mapNotNull { it.java }),
    written = project.files(kotlin(written).map { it.static }),
    libraries = project.files(classes(variant.compileConfiguration), classes(tests.compileConfiguration), android.sdkComponents.bootClasspath),
    compileTests = "compile${tests.name.replaceFirstChar(Char::uppercaseChar)}Kotlin",
    runTests = runTests,
  )
}

/** The classes of the libraries, which come as AARs. */
private fun classes(configuration: Configuration): FileCollection = configuration.incoming.artifactView { view ->
  view.attributes { it.attribute(ArtifactTypeDefinition.ARTIFACT_TYPE_ATTRIBUTE, "android-classes-jar") }
}.files
