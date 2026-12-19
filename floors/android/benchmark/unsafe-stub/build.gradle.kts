plugins {
    id("java-library")
}

tasks.withType<JavaCompile>().configureEach {
    options.release.set(8)
}
