package dev.improve.rexc.testing.gradle

import com.android.build.api.variant.AndroidComponentsExtension
import com.android.build.api.variant.HasUnitTest
import com.android.build.api.variant.SourceDirectories
import org.gradle.api.Project
import org.gradle.api.artifacts.Configuration
import org.gradle.api.artifacts.type.ArtifactTypeDefinition
import org.gradle.api.file.FileCollection

/** Calls `use` with the variants that `rexcTesting` names. */
internal fun androidVariant(project: Project, extension: RexcTestingExtension, use: (Tested) -> Unit) {
  val android = project.extensions.getByType(AndroidComponentsExtension::class.java)
  val names = mutableListOf<String>()
  android.onVariants(android.selector().all()) { variant ->
    names += variant.name
    val isOther = variant.name != extension.variant.get()
    if (isOther && variant.name !in extension.otherVariants.get()) return@onVariants
    val tests = (variant as? HasUnitTest)?.unitTest
      ?: error("the variant ${variant.name} of ${project.path} has no unit tests, into which what @RexcTest opens is compiled: turn them on, or set rexcTesting { variant }")
    val sources = listOf(variant.sources, tests.sources)
    fun all(directories: List<SourceDirectories.Flat?>) = project.files(directories.filterNotNull().map { it.all })
    fun written(directories: List<SourceDirectories.Flat?>) = project.files(directories.filterNotNull().map { it.static })
    // The old Kotlin plugin also compiles the Kotlin in Java's folders. Android's own doesn't.
    val mixed = project.plugins.hasPlugin("org.jetbrains.kotlin.android")
    val kotlin = sources.map { it.kotlin } + if (mixed) sources.map { it.java } else emptyList()
    val test = tests.name.replaceFirstChar(Char::uppercaseChar)
    use(
      Tested(
        kotlin = all(kotlin),
        java = all(sources.map { it.java }),
        written = written(kotlin),
        libraries = project.files(classes(variant.compileConfiguration), classes(tests.compileConfiguration), android.sdkComponents.bootClasspath),
        compileTests = "compile${test}Kotlin",
        runTests = "test$test",
        suffix = if (isOther) variant.name else "",
      ),
    )
  }
  project.afterEvaluate {
    // What failed says more than that there are no variants then.
    if (project.state.failure != null) return@afterEvaluate
    check(extension.variant.get() in names) { "${project.path} has no variant ${extension.variant.get()}: set rexcTesting { variant } to one of ${names.joinToString()}" }
    val missing = extension.otherVariants.get() - names
    check(missing.isEmpty()) { "${project.path} has no variant ${missing.joinToString()}: rexcTesting { otherVariants } can have ${names.joinToString()}" }
  }
}

/** The classes of the libraries, which come as AARs. */
private fun classes(configuration: Configuration): FileCollection = configuration.incoming.artifactView { view ->
  view.attributes { it.attribute(ArtifactTypeDefinition.ARTIFACT_TYPE_ATTRIBUTE, "android-classes-jar") }
}.files
