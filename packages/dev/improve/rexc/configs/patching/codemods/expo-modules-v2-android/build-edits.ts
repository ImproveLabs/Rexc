/**
 * Rexc's edits to the root build (Rexc's group and Maven repository), the version catalog (Rexc's version and its test libraries),
 * and :test-support's native build, which links rexc-jsi.
 */
import type { AnchoredEdits } from "@-/dev.improve.rexc.configs.patching.anchored-edits";

export const BUILD_EDITS: AnchoredEdits = {
  "build.gradle.kts": [
    {
      kind: "call_expression",
      startsWith: "plugins {",
      replacements: [
        {
          from: "  alias(libs.plugins.android.library) apply false\n",
          to:
            "  alias(libs.plugins.android.library) apply false\n" +
            "  alias(libs.plugins.android.application) apply false\n",
        },
      ],
    },
    {
      kind: "call_expression",
      startsWith: "allprojects {",
      replacements: [
        {
          from: '  group = "io.github.expo"\n',
          to:
            "  // Rexc publishes its fork of expo-modules-v2 under its own group, with upstream's artifact ids and a\n" +
            "  // `<upstream>-rexc.<n>` version (UPSTREAM.md). Upstream's Kotlin packages keep their names; Rexc's own code is\n" +
            "  // in `dev.improve.rexc`.\n" +
            '  group = "dev.improve.rexc"\n',
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith: "fun Project.configureCentralPublishing() {",
      replacements: [
        {
          from: '  plugins.withId("com.vanniktech.maven.publish") {\n',
          to:
            '  plugins.withId("com.vanniktech.maven.publish") {\n' +
            "    // Rexc: a file repository a consuming app resolves the fork from (`-PrexcMavenRepo=<dir>`).\n" +
            '    providers.gradleProperty("rexcMavenRepo").orNull?.let { dir ->\n' +
            "      extensions.configure<org.gradle.api.publish.PublishingExtension> {\n" +
            '        repositories { maven { name = "rexcLocal"; url = uri(dir) } }\n' +
            "      }\n" +
            "    }\n" +
            "    // Rexc: the Gradle plugin marker uses upstream's `io.github.expo.modules.v2` group, which we do\n" +
            "    // not own on Maven Central. Consumers resolve `dev.improve.rexc:expo-modules-v2-gradle-plugin` directly.\n" +
            "    tasks.withType<org.gradle.api.publish.maven.tasks.PublishToMavenRepository>().configureEach {\n" +
            '      onlyIf("Rexc does not publish io.github.expo plugin markers to Maven Central") {\n' +
            '        val isCentral = repository.name.equals("centralBundle", ignoreCase = true) ||\n' +
            '          repository.name.equals("mavenCentral", ignoreCase = true)\n' +
            '        !(isCentral && publication.groupId.startsWith("io.github.expo"))\n' +
            "      }\n" +
            "    }\n",
        },
        {
          from:
            '        url = "https://github.com/expo/expo-modules-v2-android"\n' +
            "        licenses {\n",
          to:
            '        url = "https://github.com/ImproveLabs/Rexc"\n' +
            "        licenses {\n",
        },
        {
          from:
            "        developers {\n" +
            "          developer {\n" +
            '            id = "expo"\n' +
            '            name = "Expo"\n' +
            '            url = "https://github.com/expo"\n' +
            "          }\n" +
            "        }\n" +
            "        scm {\n" +
            '          url = "https://github.com/expo/expo-modules-v2-android"\n' +
            '          connection = "scm:git:git://github.com/expo/expo-modules-v2-android.git"\n' +
            '          developerConnection = "scm:git:ssh://github.com/expo/expo-modules-v2-android.git"\n' +
            "        }\n",
          to:
            "        developers {\n" +
            "          developer {\n" +
            '            id = "improvelabs"\n' +
            '            name = "Improve Labs"\n' +
            '            url = "https://github.com/ImproveLabs"\n' +
            "          }\n" +
            "          developer {\n" +
            '            id = "expo"\n' +
            '            name = "Expo"\n' +
            '            url = "https://github.com/expo"\n' +
            "          }\n" +
            "        }\n" +
            "        scm {\n" +
            '          url = "https://github.com/ImproveLabs/Rexc"\n' +
            '          connection = "scm:git:git://github.com/ImproveLabs/Rexc.git"\n' +
            '          developerConnection = "scm:git:ssh://git@github.com/ImproveLabs/Rexc.git"\n' +
            "        }\n",
        },
      ],
    },
  ],
  "gradle/libs.versions.toml": [
    {
      kind: "table",
      startsWith: "[versions]",
      replacements: [
        {
          from: 'expo-modules-v2 = "0.3.2"\n',
          to: 'expo-modules-v2 = "0.3.2-rexc.2"\n',
        },
        {
          from: 'compiler-plugin = "0.3.2"\n',
          to: 'compiler-plugin = "0.3.2-rexc.2"\n',
        },
        {
          from: 'junit = "4.13.2"\n',
          to:
            'junit = "4.13.2"\n' +
            "# https://developer.android.com/jetpack/androidx/releases/test\n" +
            'androidx-test-runner = "1.6.2"\n' +
            'androidx-test-junit = "1.2.1"\n',
        },
      ],
    },
    {
      kind: "table",
      startsWith: "[libraries]",
      replacements: [
        {
          from: 'junit = { module = "junit:junit", version.ref = "junit" }\n',
          to:
            'junit = { module = "junit:junit", version.ref = "junit" }\n' +
            'androidx-test-runner = { module = "androidx.test:runner", version.ref = "androidx-test-runner" }\n' +
            'androidx-test-junit = { module = "androidx.test.ext:junit", version.ref = "androidx-test-junit" }\n' +
            'kotlin-test-junit = { group = "org.jetbrains.kotlin", name = "kotlin-test-junit", version.ref = "kotlin" }\n',
        },
      ],
    },
    {
      kind: "table",
      startsWith: "[plugins]",
      replacements: [
        {
          from: 'android-library = { id = "com.android.library", version.ref = "agp" }\n',
          to:
            'android-library = { id = "com.android.library", version.ref = "agp" }\n' +
            'android-application = { id = "com.android.application", version.ref = "agp" }\n',
        },
      ],
    },
  ],
  "test-support/build.gradle.kts": [
    {
      replacements: [
        {
          from: 'val apiNativeLibsDir = project(":api").layout.buildDirectory.dir("native-libs")\n',
          to:
            'val apiNativeLibsDir = project(":api").layout.buildDirectory.dir("native-libs")\n' +
            'val rexcJsiDir = layout.settingsDirectory.dir("rexc-apple/Sources/rexc-jsi")  // Rexc\n',
        },
      ],
    },
    {
      kind: "property_declaration",
      startsWith: "val configureNative by tasks.registering(Exec::class) {",
      replacements: [
        {
          from: '    "-DEXPO_API_LIBS_DIR=${apiNativeLibsDir.get().asFile.path}",\n',
          to:
            '    "-DEXPO_API_LIBS_DIR=${apiNativeLibsDir.get().asFile.path}",\n' +
            '    "-DREXC_JSI_DIR=${rexcJsiDir.asFile.path}",\n',
        },
      ],
    },
  ],
  "test-support/src/main/cpp/CMakeLists.txt": [
    {
      replacements: [
        {
          from:
            '  set(EXPO_API_LIBS_DIR "${CMAKE_CURRENT_LIST_DIR}/../../../../api/build/native-libs")\n' +
            "endif ()\n",
          to:
            '  set(EXPO_API_LIBS_DIR "${CMAKE_CURRENT_LIST_DIR}/../../../../api/build/native-libs")\n' +
            "endif ()\n" +
            "if (NOT DEFINED REXC_JSI_DIR)\n" +
            '  if (EXISTS "${EXPO_API_CPP_DIR}/rexc-jsi")\n' +
            '    set(REXC_JSI_DIR "${EXPO_API_CPP_DIR}/rexc-jsi")\n' +
            "  else ()\n" +
            '    set(REXC_JSI_DIR "${CMAKE_CURRENT_LIST_DIR}/../../../../../../rexc-apple/Sources/rexc-jsi")\n' +
            "  endif ()\n" +
            "endif ()\n" +
            'get_filename_component(REXC_JSI_INCLUDE_DIR "${REXC_JSI_DIR}" DIRECTORY)\n',
        },
        {
          from: "        ${EXPO_API_CPP_DIR}/expo-jsi\n",
          to: "        ${EXPO_API_CPP_DIR}/expo-jsi\n" + '        "${REXC_JSI_INCLUDE_DIR}"\n',
        },
      ],
    },
  ],
};
