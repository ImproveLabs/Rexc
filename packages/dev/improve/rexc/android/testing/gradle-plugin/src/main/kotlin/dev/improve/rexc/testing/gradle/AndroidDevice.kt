package dev.improve.rexc.testing.gradle

import com.android.build.api.artifact.SingleArtifact
import com.android.build.api.variant.AndroidComponentsExtension
import com.android.build.api.variant.ApplicationVariant
import com.android.build.api.variant.BuiltArtifactsLoader
import com.android.build.api.variant.HasAndroidTest
import groovy.json.JsonOutput
import org.gradle.api.DefaultTask
import org.gradle.api.GradleException
import org.gradle.api.Project
import org.gradle.api.file.Directory
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.file.RegularFile
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.provider.Property
import org.gradle.api.provider.Provider
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.InputDirectory
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.Internal
import org.gradle.api.tasks.Optional
import org.gradle.api.tasks.OutputFile
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.work.DisableCachingByDefault

/** The APKs of a variant's device tests, and what starts them. */
internal class DeviceTested(
  val sources: Tested,
  /** Of the app under test. A library is in the APK of its tests. */
  val app: Provider<Directory>?,
  val tests: Provider<Directory>,
  val runner: Provider<String>,
  val loader: BuiltArtifactsLoader,
  val adb: Provider<RegularFile>,
)

/** Calls `use` with the device tests of the variant that `rexcTesting { variant }` names, if `deviceTests` is set. */
internal fun androidDevice(project: Project, extension: RexcTestingExtension, use: (DeviceTested) -> Unit) {
  val android = project.extensions.getByType(AndroidComponentsExtension::class.java)
  android.onVariants(android.selector().all()) { variant ->
    if (!extension.deviceTests.get() || variant.name != extension.variant.get()) return@onVariants
    val tests = (variant as? HasAndroidTest)?.androidTest
      ?: error("the variant ${variant.name} of ${project.path} has no device tests, which only android { testBuildType } has: set rexcTesting { variant }")
    use(
      DeviceTested(
        sources = tested(project, android, variant, tests, written = listOf(tests.sources), runTests = null),
        app = (variant as? ApplicationVariant)?.artifacts?.get(SingleArtifact.APK),
        tests = tests.artifacts.get(SingleArtifact.APK),
        runner = tests.instrumentationRunner,
        loader = tests.artifacts.getBuiltArtifactsLoader(),
        adb = android.sdkComponents.adb,
      ),
    )
  }
}

@DisableCachingByDefault(because = "It has paths of this machine")
abstract class WriteDeviceLaunch : DefaultTask() {
  @get:InputFiles @get:Optional @get:PathSensitive(PathSensitivity.ABSOLUTE) abstract val app: DirectoryProperty
  @get:InputDirectory @get:PathSensitive(PathSensitivity.ABSOLUTE) abstract val tests: DirectoryProperty
  @get:Input abstract val runner: Property<String>
  @get:Internal abstract val loader: Property<BuiltArtifactsLoader>
  @get:Internal abstract val adb: RegularFileProperty
  @get:OutputFile abstract val launch: RegularFileProperty

  @TaskAction
  fun write() {
    val apks = listOfNotNull(app.orNull, tests.get()).map { folder ->
      val built = loader.get().load(folder) ?: throw GradleException("$folder has no APK")
      val file = built.elements.singleOrNull()?.outputFile
        ?: throw GradleException("$folder has ${built.elements.size} APKs, of which a device takes one: turn `splits` off for this variant")
      mapOf("package" to built.applicationId, "file" to file)
    }
    val launch = mapOf(
      "adb" to adb.get().asFile.absolutePath,
      "apks" to apks,
      // What the tests run in: the app's process, or that of a library's tests.
      "target" to apks.first()["package"],
      "instrumentation" to "${apks.last()["package"]}/${runner.get()}",
    )
    this.launch.get().asFile.writeText(JsonOutput.prettyPrint(JsonOutput.toJson(launch)))
  }
}
