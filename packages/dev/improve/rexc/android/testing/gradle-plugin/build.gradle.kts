plugins {
  `java-gradle-plugin`
}

base.archivesName = "rexc-testing-gradle-plugin"

dependencies {
  compileOnly(kotlin("stdlib"))
  compileOnly(kotlin("gradle-plugin", "2.3.21"))
  // Of its public API only what later versions have too.
  compileOnly("com.android.tools.build:gradle-api:9.2.1")
}

gradlePlugin {
  plugins.create("rexcTesting") {
    id = "dev.improve.rexc.testing"
    implementationClass = "dev.improve.rexc.testing.gradle.RexcTestingPlugin"
  }
}

// The version of the artifacts that the plugin adds to a project: its own.
val versionFile = tasks.register("versionFile") {
  val version = project.version.toString()
  val folder = layout.buildDirectory.dir("generated/version")
  inputs.property("version", version)
  outputs.dir(folder)
  doLast { folder.get().file("dev/improve/rexc/testing/version.txt").asFile.apply { parentFile.mkdirs() }.writeText(version) }
}
sourceSets.main { resources.srcDir(versionFile) }
