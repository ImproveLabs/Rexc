// Rexc: the spike's tests. Modules written once against Expo's API, called from Rust through
// librexc-core with no JavaScript in the process, and from JavaScript (Hermes) on the same instances.
plugins {
  alias(libs.plugins.kotlin.jvm)
}

sourceSets {
  // The rexc.test Specs, types and closure types rexc-codegen generates from rexc-android-mocks' declarations.
  main { java.setSrcDirs(listOf("src/main/kotlin", "generated/android/kotlin", layout.settingsDirectory.dir("crates/rexc-android-mocks/generated/android/kotlin/rexc/test"))) }
  test { java.setSrcDirs(listOf("src/test/kotlin", "src/sharedTest/kotlin")) }
}

dependencies {
  implementation(project(":api"))
  // Modules in another Gradle project, started from their generated list (RegistrationTest checks it against discovery).
  implementation(project(":rexc-test-extra"))
  testImplementation(project(":test-support"))
  testImplementation(libs.kotlin.test.junit5)
}

val rustDir = layout.settingsDirectory.dir("crates")
val rustTarget = rustDir.dir("rexc-android-testkit/target")
val sharedLibrarySuffix = if (System.getProperty("os.name").startsWith("Mac")) ".dylib" else ".so"
val testkit = rustTarget.file("release/librexc_android_testkit$sharedLibrarySuffix")

// The Rust side: the rexc crate (Android backend) and the test kit cdylib the JVM tests load.
val cargoBuild by tasks.registering(Exec::class) {
  workingDir = rustDir.dir("rexc-android-testkit").asFile
  commandLine("cargo", "build", "--release", "--offline")
  environment("CARGO_TARGET_DIR", rustTarget.asFile.path)
  inputs.dir(rustDir.dir("rexc/src"))
  inputs.dir(rustDir.dir("rexc-macros/src"))
  inputs.dir(rustDir.dir("rexc-decl/src"))
  inputs.dir(rustDir.dir("rexc-android-testkit"))
  inputs.dir(rustDir.dir("rexc-buffer"))
  inputs.dir(rustDir.dir("rexc-shared-types/src"))
  outputs.file(testkit)
}

val cargoTest by tasks.registering(Exec::class) {
  // The rexc crate's own tests, on its Android backend (`jvm`: the Android backend on this host).
  workingDir = rustDir.dir("rexc").asFile
  commandLine("cargo", "test", "--release", "--offline", "--features", "jvm")
  environment("CARGO_TARGET_DIR", rustTarget.asFile.path)
}

val nativeLibsDirs = listOf(
  project(":api").layout.buildDirectory.dir("native-libs"),
  project(":api").layout.buildDirectory.dir("hermes-env-libs"),
  project(":test-support").layout.buildDirectory.dir("native-libs"),
)
val nativeLibsPath = nativeLibsDirs.joinToString(File.pathSeparator) { it.get().asFile.path }

tasks.named<Test>("test") {
  useJUnitPlatform()
  dependsOn(":api:unpackHermesEnvLibs", ":api:copyNativeLibs", ":test-support:copyNativeLibs", cargoBuild, cargoTest)
  systemProperty("java.library.path", nativeLibsPath)
  systemProperty("rexc.testkit", testkit.asFile.path)
  systemProperty("rexc.root", layout.settingsDirectory.asFile.path)
  // One JVM per test class: what a process loads (JSI or not) is part of what is tested.
  forkEvery = 1
  // LeakTest counts JNI global references. HotSpot's compiler makes some of its own, at any moment: one to a
  // preallocated instance of each common exception whose throw it optimizes. Without that optimization it makes none.
  jvmArgs("-XX:-OmitStackTraceInFastThrow")
  maxHeapSize = "512m"
  testLogging { events("passed", "failed"); showStandardStreams = true; exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL }
  inputs.files(nativeLibsDirs).withPropertyName("nativeLibs").withPathSensitivity(PathSensitivity.RELATIVE)
  inputs.file(testkit).withPropertyName("testkit")
  outputs.upToDateWhen { false }
}

configurations
  .matching { it.name.startsWith("kotlinCompilerPluginClasspath") }
  .configureEach { dependencies.add(project.dependencies.create(project(":compiler-plugin"))) }

tasks.withType<org.jetbrains.kotlin.gradle.tasks.KotlinCompile>().configureEach {
  incremental = false
  compilerOptions.javaParameters.set(true)
  compilerOptions.freeCompilerArgs.addAll("-P", "plugin:io.github.expo.modules.v2.compiler:packageName=rexc-test")
}

// The compiler plugin's own report (Expo's feat/typegen POC).
tasks.named<org.jetbrains.kotlin.gradle.tasks.KotlinCompile>("compileKotlin") {
  compilerOptions.freeCompilerArgs.addAll(
    "-P", "plugin:io.github.expo.modules.v2.compiler:typegenOutput=${layout.buildDirectory.file("typegen/exports.json").get().asFile.path}",
  )
}
