pluginManagement {
  includeBuild("../../../../packages/dev/improve/rexc/android/testing")
  repositories {
    google()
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

rootProject.name = "device-tests-fixture"
// For the artifacts too, which the plugin adds.
includeBuild("../../../../packages/dev/improve/rexc/android/testing")

include("library")
