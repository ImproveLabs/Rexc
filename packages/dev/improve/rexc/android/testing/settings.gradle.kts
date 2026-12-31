// Tests of Kotlin in TypeScript (REXC.md, "Tests in TypeScript"). A build of its own, which needs nothing of Expo's: a project
// includes it (`includeBuild`), or takes its artifacts from a Maven repository.
pluginManagement {
  repositories {
    gradlePluginPortal()
    mavenCentral()
  }
}
dependencyResolutionManagement {
  repositories {
    google()
    mavenCentral()
  }
}

rootProject.name = "rexc-testing"
include("annotations", "runtime", "device", "generator", "gradle-plugin")
