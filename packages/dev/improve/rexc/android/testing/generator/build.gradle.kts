base.archivesName = "rexc-testing-generator"

// Reads Kotlin with KSP's own resolution, as a program: it doesn't run in the project's compiler, whose version may differ.
val ksp = "2.3.16"

dependencies {
  implementation(kotlin("stdlib"))
  implementation("com.google.devtools.ksp:symbol-processing-api:$ksp")
  implementation("com.google.devtools.ksp:symbol-processing-common-deps:$ksp")
  implementation("com.google.devtools.ksp:symbol-processing-aa-embeddable:$ksp")
  implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.7.3")
}
