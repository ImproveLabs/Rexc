pluginManagement {
  includeBuild("../../../../packages/dev/improve/rexc/android/testing")
  repositories {
    gradlePluginPortal()
    mavenCentral()
  }
}
dependencyResolutionManagement {
  repositories { mavenCentral() }
}

rootProject.name = "kotlin-tests-fixture"
// For the artifacts too, which the plugin adds.
includeBuild("../../../../packages/dev/improve/rexc/android/testing")
