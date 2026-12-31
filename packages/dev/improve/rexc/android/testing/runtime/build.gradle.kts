plugins {
  `java-library`
}

base.archivesName = "rexc-testing-runtime"

dependencies {
  compileOnly(kotlin("stdlib"))
  // Only its tree of values, which needs no compiler plugin. An old version, so that a project's own one wins.
  api("org.jetbrains.kotlinx:kotlinx-serialization-json:1.7.3")
}
