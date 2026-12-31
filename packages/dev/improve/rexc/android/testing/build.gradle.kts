import org.jetbrains.kotlin.gradle.dsl.KotlinJvmProjectExtension
import org.jetbrains.kotlin.gradle.dsl.KotlinVersion

plugins {
  kotlin("jvm") version "2.3.21" apply false
}

subprojects {
  group = "dev.improve.rexc"
  version = "0.1.0"
  apply(plugin = "org.jetbrains.kotlin.jvm")
  extensions.configure<KotlinJvmProjectExtension> { jvmToolchain(17) }
}

// What a project's own compiler reads.
for (name in listOf("annotations", "runtime", "device")) {
  project(":$name").extensions.configure<KotlinJvmProjectExtension> {
    compilerOptions {
      languageVersion.set(KotlinVersion.KOTLIN_2_1)
      apiVersion.set(KotlinVersion.KOTLIN_2_1)
    }
  }
}
