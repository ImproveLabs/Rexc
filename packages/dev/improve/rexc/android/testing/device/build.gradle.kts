plugins {
  `java-library`
}

base.archivesName = "rexc-testing-device"

dependencies {
  api(project(":runtime"))
  compileOnly(kotlin("stdlib"))
  // Android's oldest classes have what this needs, and come without an SDK.
  compileOnly("com.google.android:android:4.1.1.4") { isTransitive = false }
  // Of the project's own androidx.test.runner.
  compileOnly("junit:junit:4.13.2")
}
