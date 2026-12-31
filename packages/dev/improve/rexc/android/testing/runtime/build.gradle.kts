plugins {
  `java-library`
}

base.archivesName = "rexc-testing-runtime"

dependencies {
  compileOnly(kotlin("stdlib"))
  // For `@RexcTest(robolectric = true)`: a project that uses it has its own version.
  compileOnly("org.robolectric:robolectric:4.18.1")
  compileOnly("junit:junit:4.13.2")
  // Only its tree of values, which needs no compiler plugin. An old version, so that a project's own one wins.
  api("org.jetbrains.kotlinx:kotlinx-serialization-json:1.7.3")
}
