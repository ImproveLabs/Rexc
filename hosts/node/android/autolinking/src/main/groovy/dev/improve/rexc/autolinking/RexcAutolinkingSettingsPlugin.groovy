package dev.improve.rexc.autolinking

import groovy.json.JsonSlurper
import org.gradle.api.GradleException
import org.gradle.api.Plugin
import org.gradle.api.initialization.Settings
import org.gradle.api.initialization.resolve.RepositoriesMode

class RexcAutolinkingSettingsPlugin implements Plugin<Settings> {
  private static final String DEFAULT_MAVEN_VERSION = "0.3.2-rexc.5"

  @Override
  void apply(Settings settings) {
    File projectRoot = findProjectRoot(settings)
    String nodeExec = resolveNode(projectRoot)
    String cliPath = resolveCli(settings, projectRoot, nodeExec)

    def execResult = settings.providers.exec { spec ->
      spec.workingDir(projectRoot)
      spec.commandLine(nodeExec, cliPath, "autolinking", "resolve", "--platform", "android", "--project", projectRoot.absolutePath, "--json")
    }
    String stdout = execResult.standardOutput.asText.get()
    Map resolution = new JsonSlurper().parseText(stdout) as Map

    List<String> moduleDirs = []
    for (Map mod : (resolution.modules as List<Map>)) {
      Map android = mod.android as Map
      if (android == null) continue
      File dir = new File(android.project as String).canonicalFile
      moduleDirs.add(dir.absolutePath)
      String gradlePath = android.gradlePath as String
      // Let the rest of settings.gradle (including Expo) include the project first.
      settings.gradle.settingsEvaluated {
        if (settings.findProject(dir) == null) {
          if (settings.findProject(gradlePath) != null) {
            throw new GradleException("Rexc: ${gradlePath} is already assigned to another project")
          }
          settings.include(gradlePath)
          settings.project(gradlePath).projectDir = dir
        }
      }
    }

    File linkDir = new File(resolution.rexc.android.link as String).canonicalFile
    if (settings.findProject(linkDir) == null && settings.findProject(":rexc-link") == null) {
      settings.include(":rexc-link")
      settings.project(":rexc-link").projectDir = linkDir
    }

    File mavenDir = new File(resolution.rexc.android.maven as String)
    String runtimeVersion = findPublishedVersion(new File(mavenDir, "dev/improve/rexc/expo-modules-v2-react")) ?: DEFAULT_MAVEN_VERSION
    configureRepositories(settings, mavenDir, runtimeVersion)

    String appProjectPath = settings.providers.gradleProperty("rexc.android.appProject").getOrElse(":app")
    settings.gradle.beforeProject { project ->
      if (project == project.rootProject) {
        project.ext.rexcRuntime = "dev.improve.rexc:expo-modules-v2-react:${runtimeVersion}".toString()
      }
      if (project.path == ":rexc-link") {
        project.ext.rexcModuleDirs = moduleDirs
      }
      if (project.path == appProjectPath) {
        project.extensions.extraProperties.set("rexcAutolinkingResolution", resolution)
        project.extensions.extraProperties.set("rexcAutolinkingModuleDirs", moduleDirs)
        project.extensions.extraProperties.set("rexcAutolinkingNodeExecutable", nodeExec)
        project.pluginManager.withPlugin("com.android.application") {
          project.pluginManager.apply("dev.improve.rexc.autolinking.app")
        }
      }
    }
  }

  private static File findProjectRoot(Settings settings) {
    String explicit = settings.providers.gradleProperty("rexc.projectRoot").orNull
    if (explicit != null) {
      return new File(explicit).canonicalFile
    }
    for (File dir = settings.rootDir.canonicalFile; dir != null; dir = dir.parentFile) {
      if (new File(dir, "package.json").isFile()) {
        return dir
      }
    }
    throw new GradleException("Rexc autolinking: no package.json above ${settings.rootDir}")
  }

  /** Node, or Bun where the app's package.json has "rexc": { "runtime": "bun" }. */
  private static String resolveNode(File projectRoot) {
    String envNode = System.getenv("REXC_NODE")
    if (envNode != null && !envNode.isEmpty()) return envNode
    def config = (new JsonSlurper().parse(new File(projectRoot, "package.json")) as Map).rexc
    if (config instanceof Map && config.runtime == "bun") return findBun()
    for (String candidate : ["/opt/homebrew/bin/node", "/usr/local/bin/node", "/usr/bin/node"]) {
      if (new File(candidate).canExecute()) return candidate
    }
    return "node"
  }

  /** A whole path where there is one: Android Studio starts Gradle with a PATH of its own. */
  private static String findBun() {
    List<String> dirs = (System.getenv("PATH") ?: "").tokenize(File.pathSeparator)
    dirs += ["${System.getProperty("user.home")}/.bun/bin".toString(), "/opt/homebrew/bin", "/usr/local/bin"]
    File bun = dirs.collectMany { [new File(it, "bun"), new File(it, "bun.exe")] }.find { it.isFile() && it.canExecute() }
    return bun?.path ?: "bun"
  }

  private static String resolveCli(Settings settings, File projectRoot, String nodeExec) {
    String explicit = settings.providers.gradleProperty("rexc.cli").orNull
    if (explicit != null) return explicit
    File directPkg = new File(projectRoot, "node_modules/@improvelabs/rexc/package.json")
    if (directPkg.isFile()) {
      def pkg = new groovy.json.JsonSlurper().parse(directPkg)
      String binRel = (pkg?.bin instanceof Map && pkg.bin.rexc) ? pkg.bin.rexc : "bin/rexc.js"
      return new File(directPkg.parentFile, binRel).absolutePath
    }
    def result = settings.providers.exec { spec ->
      spec.workingDir(projectRoot)
      spec.commandLine(
        nodeExec,
        "--print",
        "const path=require('path'); const pkgPath=require.resolve('@improvelabs/rexc/package.json'); const pkg=require(pkgPath); path.join(path.dirname(pkgPath), (pkg.bin && pkg.bin.rexc) || 'bin/rexc.js')",
      )
    }
    return result.standardOutput.asText.get().trim()
  }

  private static void configureRepositories(Settings settings, File mavenDir, String runtimeVersion) {
    boolean hasLocalRepo = mavenDir.isDirectory()
    URI mavenUri = mavenDir.toURI()
    def mode = settings.dependencyResolutionManagement.repositoriesMode.get()
    if (hasLocalRepo) {
      settings.dependencyResolutionManagement.repositories.maven { repo ->
        repo.url = mavenUri
      }
      if (mode != RepositoriesMode.FAIL_ON_PROJECT_REPOS) {
        settings.gradle.afterProject { project ->
          if (!project.repositories.isEmpty()) {
            project.repositories.maven { repo ->
              repo.url = mavenUri
            }
          }
        }
      }
    }

    String gradlePluginVersion = findPublishedVersion(new File(mavenDir, "dev/improve/rexc/expo-modules-v2-gradle-plugin")) ?: runtimeVersion
    settings.gradle.rootProject { rootProject ->
      if (hasLocalRepo) {
        rootProject.buildscript.repositories.maven { repo ->
          repo.url = mavenUri
        }
      } else {
        rootProject.buildscript.repositories.mavenCentral()
      }
      rootProject.buildscript.dependencies.add("classpath", "dev.improve.rexc:expo-modules-v2-gradle-plugin:${gradlePluginVersion}")
    }
  }

  private static String findPublishedVersion(File artifactDir) {
    if (!artifactDir.isDirectory()) return null
    File[] dirs = artifactDir.listFiles({ File f -> f.isDirectory() } as FileFilter)
    if (dirs == null || dirs.length == 0) return null
    return dirs.collect { it.name }.sort().last()
  }
}
