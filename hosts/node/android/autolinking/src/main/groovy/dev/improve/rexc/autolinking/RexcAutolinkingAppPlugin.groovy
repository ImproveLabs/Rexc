package dev.improve.rexc.autolinking

import org.gradle.api.Plugin
import org.gradle.api.Project

class RexcAutolinkingAppPlugin implements Plugin<Project> {
  @Override
  void apply(Project project) {
    Map resolution = project.extensions.extraProperties.get("rexcAutolinkingResolution") as Map
    List<String> moduleDirs = project.extensions.extraProperties.get("rexcAutolinkingModuleDirs") as List<String>
    String nodeExec = project.extensions.extraProperties.get("rexcAutolinkingNodeExecutable") as String

    project.dependencies.add("implementation", project.project(":rexc-link"))
    for (String dirPath : moduleDirs) {
      File targetDir = new File(dirPath).canonicalFile
      Project modProject = project.rootProject.allprojects.find { it.projectDir.canonicalFile == targetDir }
      if (modProject != null) {
        project.dependencies.add("implementation", modProject)
      }
    }

    Map link = resolution.link as Map
    project.android.defaultConfig.manifestPlaceholders.putAll([
      rexcLinkLibrary: (link.shippedLibrary ?: link.library).toString(),
      rexcLinkAutoStart: link.autoStart.toString(),
      rexcLinkRegistersJavaScript: link.registersJavaScript.toString(),
    ])

    def androidComponents = project.extensions.findByName("androidComponents")
    if (androidComponents == null) return

    def abisProvider = project.providers.gradleProperty("rexc.android.abis")
      .orElse(project.providers.gradleProperty("reactNativeArchitectures"))
      .orElse("arm64-v8a")
    androidComponents.finalizeDsl { dsl ->
      def filters = dsl.defaultConfig.ndk.abiFilters
      def abis = abisProvider.get().split(",").collect { it.trim() }
      if (filters.isEmpty()) filters.addAll(abis)
      if (!abis.containsAll(filters)) {
        throw new org.gradle.api.GradleException("Set rexc.android.abis to include the app's ABI filters: ${filters.join(',')}")
      }
    }
    def testModulesProvider = project.providers.gradleProperty("rexc.android.testModules").orElse("")
    def ndkDirectoryProvider = androidComponents.sdkComponents.ndkDirectory
    List<String> crateDirs = (resolution.crates as List<String>) ?: []

    androidComponents.onVariants(androidComponents.selector().all()) { variant ->
      String variantName = variant.name.toString()
      String cap = variantName.substring(0, 1).toUpperCase() + variantName.substring(1)
      def buildType = project.android.buildTypes.findByName(variant.buildType)
      String profile = (buildType != null && !buildType.debuggable) ? "release" : "debug"
      int minSdk = variant.minSdk.apiLevel as int

      def buildTask = project.tasks.register("buildRexcRust${cap}", RexcBuildRustTask) { task ->
        configureRustTask(task, project, resolution, nodeExec, crateDirs, abisProvider, ndkDirectoryProvider, minSdk, profile, "", "generated/rexc/jniLibs/${variantName}")
      }
      variant.sources.jniLibs.addGeneratedSourceDirectory(buildTask, { it.outputDirectory })

      if (variant.androidTest != null) {
        String testModulesRaw = testModulesProvider.get().trim()
        if (!testModulesRaw.isEmpty()) {
          List<String> testPackages = testModulesRaw.split(",").collect { it.trim() }.findAll { !it.isEmpty() }
          testPackages.eachWithIndex { String pkgName, int idx ->
            def testTask = project.tasks.register("buildRexcRust${cap}Test${idx}", RexcBuildRustTask) { task ->
              configureRustTask(task, project, resolution, nodeExec, crateDirs, abisProvider, ndkDirectoryProvider, minSdk, profile, pkgName, "generated/rexc/androidTestJniLibs/${variantName}/${idx}")
            }
            variant.androidTest.sources.jniLibs.addGeneratedSourceDirectory(testTask, { it.outputDirectory })
          }
        }
      }
    }
  }

  private static void configureRustTask(
    RexcBuildRustTask task,
    Project project,
    Map resolution,
    String nodeExec,
    List<String> crateDirs,
    def abisProvider,
    def ndkDirectoryProvider,
    int minSdk,
    String profile,
    String testModule,
    String outSubdir
  ) {
    task.nodeExecutable.set(nodeExec)
    task.cliPath.set(resolution.rexc.cli as String)
    task.projectRoot.set(resolution.projectRoot as String)
    task.abis.set(abisProvider)
    task.ndkDirectory.set(ndkDirectoryProvider)
    task.minSdk.set(minSdk)
    task.profile.set(profile)
    task.testModule.set(testModule)
    task.outputDirectory.set(project.layout.buildDirectory.dir(outSubdir))
    // Only Cargo can track the entire graph, including build scripts and transitive path dependencies.
    // It reuses unchanged artifacts and Rexc leaves identical JNI outputs untouched.
    task.outputs.upToDateWhen { false }
    for (String crateDir : crateDirs) {
      task.crateSources.from(project.fileTree(crateDir) { tree ->
        // A Flatcap crate keeps its sources at its root (`+.rs`), not in `src/`.
        tree.include("src/**", "*.rs", "Cargo.toml", "Cargo.lock", "generated/rexc.json", "*rexc.json")
      })
    }
  }
}
