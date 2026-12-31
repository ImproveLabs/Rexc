plugins {
  id("com.android.library")
  id("dev.improve.rexc.testing")
}

android {
  namespace = "example.store"
  compileSdk = 36
  defaultConfig {
    minSdk = 24
    testApplicationId = "dev.improve.rexc.example.store.test"
    testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
  }
  compileOptions {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
  }
}

dependencies {
  androidTestImplementation("androidx.test:runner:1.6.2")
}

rexcTesting { deviceTests = true }
