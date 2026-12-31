plugins {
  kotlin("jvm") version "2.3.21"
  id("dev.improve.rexc.testing")
}

kotlin { jvmToolchain(17) }

dependencies {
  testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.10.2")
}

rexcTesting { jvmArguments.add("-Dexample.edition=fixture") }

// For the tests of what is refused and of the check: `-Pextra=refused` or `-Pextra=stale`.
providers.gradleProperty("extra").orNull?.let { extra -> kotlin.sourceSets.test { kotlin.srcDir("src/$extra/kotlin") } }
