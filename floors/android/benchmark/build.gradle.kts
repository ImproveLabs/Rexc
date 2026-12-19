plugins {
    id("com.android.library") version "8.7.3"
    id("org.jetbrains.kotlin.android") version "2.1.20"
    id("androidx.benchmark") version "1.4.1"
}

val syncSharedKotlin = tasks.register<Sync>("syncSharedKotlin") {
    from("../kotlin") {
        include("Model.kt", "N.kt")
    }
    into(layout.buildDirectory.dir("generated/shared-kotlin"))
}

android {
    namespace = "floors.bench"
    compileSdk = 35
    ndkVersion = "27.1.12297006"

    defaultConfig {
        minSdk = 34
        testInstrumentationRunner = "androidx.benchmark.junit4.AndroidBenchmarkRunner"
        testInstrumentationRunnerArguments["androidx.benchmark.suppressErrors"] =
            "EMULATOR,UNLOCKED,LOW-BATTERY,UNSUSTAINED-ACTIVITY-MODE"
        testInstrumentationRunnerArguments["androidx.benchmark.output.enable"] = "true"

        ndk {
            abiFilters += listOf("x86_64", "arm64-v8a")
        }
        externalNativeBuild {
            cmake {
                arguments += listOf("-DANDROID_STL=none")
            }
        }
    }

    testBuildType = "release"

    buildTypes {
        release {
            isDefault = true
            isMinifyEnabled = false
        }
    }

    externalNativeBuild {
        cmake {
            path = file("src/main/cpp/CMakeLists.txt")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    sourceSets {
        getByName("main") {
            java.srcDirs("../java")
            kotlin.srcDirs(layout.buildDirectory.dir("generated/shared-kotlin"))
        }
    }
}

tasks.matching { it.name.startsWith("compile") && it.name.contains("Kotlin") }.configureEach {
    dependsOn(syncSharedKotlin)
}

dependencies {
    compileOnly(project(":unsafe-stub"))
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.1")

    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.benchmark:benchmark-junit4:1.4.1")
}
