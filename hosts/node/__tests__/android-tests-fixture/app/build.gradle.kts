plugins {
  id("com.android.application")
  id("dev.improve.rexc.testing")
}

android {
  namespace = "example.app"
  compileSdk = 36
  defaultConfig { minSdk = 24 }
  flavorDimensions += "price"
  productFlavors { for (price in listOf("free", "paid")) create(price) { dimension = "price" } }
  compileOptions {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
  }
}

dependencies { implementation(project(":")) }

rexcTesting {
  variant = "paidDebug"
  otherVariants = listOf("freeDebug")
}
