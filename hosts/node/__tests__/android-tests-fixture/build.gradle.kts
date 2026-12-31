plugins {
  id("com.android.library") version "9.2.1"
  id("com.android.application") version "9.2.1" apply false
  // Android's plugin compiles Kotlin with the version of this one, which is applied only with `-PoldKotlin`.
  kotlin("android") version "2.3.21" apply false
  id("dev.improve.rexc.testing")
}

// With android.builtInKotlin=false and android.newDsl=false, for projects that still apply Kotlin's own plugin.
if (providers.gradleProperty("oldKotlin").isPresent) apply(plugin = "org.jetbrains.kotlin.android")

android {
  namespace = "example"
  compileSdk = 36
  defaultConfig { minSdk = 24 }
  compileOptions {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
  }
  testOptions.unitTests {
    isIncludeAndroidResources = true
    isReturnDefaultValues = true
    all {
      it.systemProperty("example.edition", "fixture")
      // Where Robolectric puts Android's own classes, instead of ~/.m2.
      it.systemProperty("maven.repo.local", layout.projectDirectory.dir(".gradle/robolectric").asFile.path)
    }
  }
  // For the test of the check: `-Pextra=stale`.
  providers.gradleProperty("extra").orNull?.let { extra ->
    sourceSets { named("test") { kotlin.directories += "src/$extra/kotlin" } }
  }
}

abstract class WriteEdition : DefaultTask() {
  @get:Input abstract val variant: Property<String>
  @get:OutputDirectory abstract val folder: DirectoryProperty

  @TaskAction
  fun write() = folder.file("Edition.kt").get().asFile.writeText("package example\n\ninternal object Edition { const val LEVEL = ${variant.get().length} }\n")
}

androidComponents.onVariants { variant ->
  val edition = tasks.register<WriteEdition>("write${variant.name}Edition") { this.variant = variant.name }
  variant.sources.kotlin!!.addGeneratedSourceDirectory(edition, WriteEdition::folder)
}

dependencies {
  testImplementation("junit:junit:4.13.2")
  testImplementation("org.robolectric:robolectric:4.18.1")
  testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
}

rexcTesting { providers.gradleProperty("variant").orNull?.let { variant = it } }
