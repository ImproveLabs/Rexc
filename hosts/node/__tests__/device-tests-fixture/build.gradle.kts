plugins {
  id("com.android.application") version "9.2.1"
  id("com.android.library") version "9.2.1" apply false
  // Android's plugin compiles Kotlin with the version of this one.
  kotlin("android") version "2.3.21" apply false
  id("dev.improve.rexc.testing")
}

android {
  namespace = "example.board"
  compileSdk = 36
  defaultConfig {
    applicationId = "dev.improve.rexc.example.board"
    minSdk = 24
    targetSdk = 36
    testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    // For the test of an APK that differs from the installed one.
    versionCode = (providers.gradleProperty("code").orNull ?: "1").toInt()
  }
  compileOptions {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
  }
  // For the test of what can't run on a device: `-Pextra=refused`.
  providers.gradleProperty("extra").orNull?.let { extra ->
    sourceSets { named("androidTest") { kotlin.directories += "src/$extra/kotlin" } }
  }
}

dependencies {
  androidTestImplementation("androidx.test:runner:1.6.2")
}

rexcTesting { deviceTests = true }
