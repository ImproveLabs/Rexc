/**
 * Rexc's edits to :react, the React Native host: Rexc's Android context and activities (`packages/dev/improve/rexc/android/react`),
 * librexc-core in the AAR and its cpp zip, and Rexc's consumer rules.
 */
import type { AnchoredEdits } from "@-/dev.improve.rexc.configs.patching.anchored-edits";

export const REACT_EDITS: AnchoredEdits = {
  "react/build.gradle.kts": [
    {
      replacements: [
        {
          from: 'val apiCppDir = rootProject.layout.projectDirectory.dir("api/src/main/cpp")\n',
          to:
            'val apiCppDir = rootProject.layout.projectDirectory.dir("api/src/main/cpp")\n' +
            "// Rexc: its own sources for :api and this module are in the Rexc checkout around this copy (`packages/dev/improve/rexc/android`).\n" +
            'val rexcJsiDir = layout.settingsDirectory.dir("rexc-apple/Sources/rexc-jsi")\n' +
            'val rexcApiCppDir = layout.settingsDirectory.dir("packages/dev/improve/rexc/android/api/cpp")\n' +
            'val rexcKotlinDirs = listOf(layout.settingsDirectory.dir("packages/dev/improve/rexc/android/api/kotlin"), layout.settingsDirectory.dir("packages/dev/improve/rexc/android/react/kotlin"))\n' +
            "// Rexc: android.jar omits sun.misc.Unsafe at compile time; ART supplies the 2-arg intrinsics at runtime.\n" +
            'val rexcUnsafeStubDir = layout.settingsDirectory.dir("packages/dev/improve/rexc/android/react/unsafe-stub")\n' +
            'val rexcUnsafeStubOut = layout.buildDirectory.dir("rexc-unsafe-stub")\n' +
            'val compileRexcUnsafeStub by tasks.registering(org.gradle.api.tasks.compile.JavaCompile::class) {\n' +
            "  source(rexcUnsafeStubDir)\n" +
            "  destinationDirectory.set(rexcUnsafeStubOut)\n" +
            "  classpath = files()\n" +
            "  options.release.set(8)\n" +
            "}\n" +
            'val rexcUnsafeStubJar by tasks.registering(org.gradle.api.tasks.bundling.Jar::class) {\n' +
            "  from(compileRexcUnsafeStub)\n" +
            '  archiveFileName.set("rexc-unsafe-stub.jar")\n' +
            '  destinationDirectory.set(layout.buildDirectory.dir("rexc-unsafe-stub-jar"))\n' +
            "}\n",
        },
      ],
    },
    {
      kind: "call_expression",
      startsWith: "dependencies {",
      replacements: [
        {
          from: "  compileOnly(libs.androidx.annotation)\n",
          to:
            "  compileOnly(libs.androidx.annotation)\n" +
            "  compileOnly(files(rexcUnsafeStubJar.map { it.archiveFile }))\n",
        },
      ],
    },
    {
      kind: "call_expression",
      startsWith: "android {",
      replacements: [
        {
          from: "    minSdk = 24\n",
          to: "    minSdk = 29\n",
        },
        {
          from: '    consumerProguardFiles("consumer-rules.pro")\n',
          to: '    consumerProguardFiles("consumer-rules.pro", layout.settingsDirectory.file("packages/dev/improve/rexc/android/react/consumer-rules.pro"))  // Rexc\n',
        },
        {
          from: '          "-DEXPO_API_CPP_DIR=${apiCppDir.asFile.path}",\n',
          to:
            '          "-DEXPO_API_CPP_DIR=${apiCppDir.asFile.path}",\n' +
            '          "-DREXC_JSI_DIR=${rexcJsiDir.asFile.path}",\n' +
            '          "-DREXC_CPP_DIR=${rexcApiCppDir.asFile.path}",\n',
        },
        {
          from: '        targets += "expo-modules-v2"\n',
          to: '        targets += listOf("expo-modules-v2", "rexc-core")\n',
        },
        {
          from: "      kotlin.directories += apiKotlinDir.asFile.path\n",
          to:
            "      kotlin.directories += apiKotlinDir.asFile.path\n" +
            "      kotlin.directories += rexcKotlinDirs.map { it.asFile.path }  // Rexc\n",
        },
        {
          from: '        "**/libfbjni.so",\n' + "      )\n",
          to:
            '        "**/libfbjni.so",\n' +
            "      )\n" +
            "      // Rexc: a published AAR leaves librexc-core out like libexpo-modules-v2: the consumer's\n" +
            "      // expo-modules-core builds both from the cpp zip, and two copies would collide in the APK.\n" +
            '      if (providers.gradleProperty("rexcMavenRepo").isPresent ||\n' +
            '        gradle.startParameter.taskNames.any { it.contains("Central", ignoreCase = true) }\n' +
            "      ) {\n" +
            '        excludes += "**/librexc-core.so"\n' +
            "      }\n",
        },
      ],
    },
    {
      kind: "property_declaration",
      startsWith: "val cppSourcesZip by tasks.registering(Zip::class) {",
      replacements: [
        {
          from: '    include("expo-modules-v2/**", "expo-jsi/**")\n' + "  }\n",
          to:
            '    include("expo-modules-v2/**", "expo-jsi/**")\n' +
            "  }\n" +
            "  // Rexc: beside upstream's, where the zip's CMakeLists.txt looks for them.\n" +
            "  from(rexcApiCppDir) {\n" +
            '    include("rexc/**", "kolibri-patches/**")\n' +
            "  }\n" +
            "  from(rexcJsiDir) {\n" +
            '    into("rexc-jsi")\n' +
            "  }\n",
        },
      ],
    },
  ],
  "react/src/main/cpp/CMakeLists.txt": [
    {
      replacements: [
        {
          from: "add_compile_options($<$<NOT:$<CONFIG:Debug>>:-flto>)\n" + "\n",
          to:
            "add_compile_options($<$<NOT:$<CONFIG:Debug>>:-flto>)\n" +
            "\n" +
            "# JVM unit tests on the host build librexc-core through Rexc's api/cpp/host/CMakeLists.txt (or\n" +
            "# -DREXC_HOST_CORE_ONLY=ON here); this React Native prefab path is for apps with RN only.\n" +
            'option(REXC_HOST_CORE_ONLY "Build only librexc-core from kolibri sources (see REXC.md)" OFF)\n' +
            "if (REXC_HOST_CORE_ONLY)\n" +
            "  if (NOT DEFINED REXC_CPP_DIR)\n" +
            '    if (EXISTS "${CMAKE_CURRENT_LIST_DIR}/rexc/rexc_android.h")\n' +
            '      set(REXC_CPP_DIR "${CMAKE_CURRENT_LIST_DIR}")\n' +
            "    else ()\n" +
            '      set(REXC_CPP_DIR "${CMAKE_CURRENT_LIST_DIR}/../../../../../../packages/dev/improve/rexc/android/api/cpp")\n' +
            "    endif ()\n" +
            "  endif ()\n" +
            '  if (EXISTS "${CMAKE_CURRENT_LIST_DIR}/host/rexc_host_core.cmake")\n' +
            '    set(_REXC_HOST_CORE_CMAKE "${CMAKE_CURRENT_LIST_DIR}/host/rexc_host_core.cmake")\n' +
            "  else ()\n" +
            '    set(_REXC_HOST_CORE_CMAKE "${REXC_CPP_DIR}/host/rexc_host_core.cmake")\n' +
            "  endif ()\n" +
            '  include("${_REXC_HOST_CORE_CMAKE}")\n' +
            "  return()\n" +
            "endif ()\n" +
            "\n",
        },
        {
          from: "        -DFOLLY_HAVE_XSI_STRERROR_R=1\n" + ")\n" + "\n",
          to:
            "        -DFOLLY_HAVE_XSI_STRERROR_R=1\n" +
            ")\n" +
            "\n" +
            "if (NOT DEFINED REXC_JSI_DIR)\n" +
            '  if (EXISTS "${EXPO_API_CPP_DIR}/rexc-jsi")\n' +
            '    set(REXC_JSI_DIR "${EXPO_API_CPP_DIR}/rexc-jsi")\n' +
            "  else ()\n" +
            '    set(REXC_JSI_DIR "${CMAKE_CURRENT_LIST_DIR}/../../../../../../rexc-apple/Sources/rexc-jsi")\n' +
            "  endif ()\n" +
            "endif ()\n" +
            'get_filename_component(REXC_JSI_INCLUDE_DIR "${REXC_JSI_DIR}" DIRECTORY)\n' +
            "\n",
        },
        {
          from: '        "${EXPO_API_CPP_DIR}/expo-modules-v2/*.cpp"\n',
          to:
            '        "${EXPO_API_CPP_DIR}/expo-modules-v2/*.cpp"\n' +
            '        "${REXC_JSI_DIR}/*.cpp"\n',
        },
        {
          from:
            '        "${CMAKE_CURRENT_SOURCE_DIR}/expo-modules-v2-react/*.cpp"\n' + ")\n" + "\n",
          to:
            '        "${CMAKE_CURRENT_SOURCE_DIR}/expo-modules-v2-react/*.cpp"\n' +
            ")\n" +
            "\n" +
            "# --- Rexc: librexc-core, the JSI-free core (kolibri, the one copy in the process, plus the Rexc C ABI) ---\n" +
            "# kolibri-android is a static archive: every .so that linked it would carry its own copy, with its own\n" +
            "# per-thread binary buffer and cached JavaVM. librexc-core takes all of it (whole-archive, symbols kept\n" +
            "# exported) and libexpo-modules-v2 links librexc-core instead, so the two share one copy.\n" +
            "#\n" +
            "# All of it but env.cpp.o, which Rexc replaces (kolibri-patches/kolibri/env.cpp; UPSTREAM.md): kolibri kept each\n" +
            "# thread's JNIEnv forever, and a thread JNA or jni-rs detached and Rexc then called on crashed. The archive is copied\n" +
            "# without that member and the replacement compiled in.\n" +
            'set(REXC_KOLIBRI_ARCHIVE "${CMAKE_CURRENT_BINARY_DIR}/libkolibri-rexc.a")\n' +
            "add_custom_command(\n" +
            '        OUTPUT "${REXC_KOLIBRI_ARCHIVE}"\n' +
            '        COMMAND ${CMAKE_COMMAND} -E copy "$<TARGET_FILE:kolibri-android::kolibri>" "${REXC_KOLIBRI_ARCHIVE}"\n' +
            '        COMMAND "${CMAKE_AR}" d "${REXC_KOLIBRI_ARCHIVE}" env.cpp.o\n' +
            '        DEPENDS "$<TARGET_FILE:kolibri-android::kolibri>"\n' +
            "        VERBATIM\n" +
            ")\n" +
            'add_custom_target(rexc-kolibri-archive DEPENDS "${REXC_KOLIBRI_ARCHIVE}")\n' +
            "# Rexc's C++ is beside upstream's in the published cpp zip, and in its own directory in the Rexc checkout.\n" +
            "if (NOT DEFINED REXC_CPP_DIR)\n" +
            '  if (EXISTS "${EXPO_API_CPP_DIR}/rexc")\n' +
            '    set(REXC_CPP_DIR "${EXPO_API_CPP_DIR}")\n' +
            "  else ()\n" +
            '    set(REXC_CPP_DIR "${CMAKE_CURRENT_LIST_DIR}/../../../../../../packages/dev/improve/rexc/android/api/cpp")\n' +
            "  endif ()\n" +
            "endif ()\n" +
            'file(GLOB REXC_CORE_SOURCES CONFIGURE_DEPENDS "${REXC_CPP_DIR}/rexc/*.cpp")\n' +
            'add_library(rexc-core SHARED ${REXC_CORE_SOURCES} "${REXC_CPP_DIR}/kolibri-patches/kolibri/env.cpp")\n' +
            "add_dependencies(rexc-core rexc-kolibri-archive)\n" +
            "# Exported like the rest of kolibri (the archive is built with default visibility): the JSI bridge calls it here.\n" +
            'set_source_files_properties("${REXC_CPP_DIR}/kolibri-patches/kolibri/env.cpp" PROPERTIES COMPILE_OPTIONS "-fvisibility=default")\n' +
            "target_include_directories(rexc-core PRIVATE ${REXC_CPP_DIR})\n" +
            "target_compile_options(rexc-core PRIVATE\n" +
            "        ${EXPO_MODULES_V2_WARNINGS}\n" +
            "        $<$<NOT:$<CONFIG:Debug>>:-O3 -flto=thin>\n" +
            "        -fno-rtti\n" +
            "        $<$<BOOL:${ANDROID}>:-fno-emulated-tls>\n" +
            ")\n" +
            "target_link_libraries(rexc-core PRIVATE log)\n" +
            "target_include_directories(rexc-core PRIVATE $<TARGET_PROPERTY:kolibri-android::kolibri,INTERFACE_INCLUDE_DIRECTORIES>)\n" +
            "target_compile_definitions(rexc-core PRIVATE $<TARGET_PROPERTY:kolibri-android::kolibri,INTERFACE_COMPILE_DEFINITIONS>)\n" +
            "target_link_options(rexc-core PRIVATE\n" +
            '        "LINKER:--whole-archive" "${REXC_KOLIBRI_ARCHIVE}" "LINKER:--no-whole-archive"\n' +
            "        -Wl,--pack-dyn-relocs=android\n" +
            "        -Wl,-Bsymbolic-functions\n" +
            "        -Wl,--icf=all\n" +
            "        -Wl,--gc-sections\n" +
            "        # Release compiles with -flto=thin above; the link must run the LTO linker too.\n" +
            "        $<$<NOT:$<CONFIG:Debug>>:-flto=thin>\n" +
            ")\n" +
            "\n",
        },
        {
          from: "target_include_directories(expo-modules-v2 PRIVATE\n",
          to:
            "target_include_directories(expo-modules-v2 PRIVATE\n" +
            "        $<TARGET_PROPERTY:kolibri-android::kolibri,INTERFACE_INCLUDE_DIRECTORIES>\n",
        },
        {
          from: "        ${EXPO_API_CPP_DIR}\n",
          to: "        ${EXPO_API_CPP_DIR}\n" + '        "${REXC_JSI_INCLUDE_DIR}"\n',
        },
        {
          from: "        kolibri-android::kolibri\n",
          to: "        rexc-core\n",
        },
      ],
    },
  ],
  "react/src/main/cpp/expo-modules-v2-react/ReactRuntime.cpp": [
    {
      replacements: [
        {
          from: "#include <kolibri/string_utils.h>\n",
          to:
            "#include <kolibri/string_utils.h>\n" +
            "#include <ReactCommon/CallInvokerHolder.h>\n" +
            "#include <expo-modules-v2/jsi/ModulesHostObject.h>\n",
        },
      ],
    },
    {
      kind: "namespace_definition",
      startsWith: "namespace expo::modules::v2::react {",
      replacements: [
        {
          from:
            "  ReactRuntime::ReactRuntime(\n" +
            "    JNIEnv* env,\n" +
            "    jlong runtimePointer,\n" +
            "    jobject registry,\n" +
            "    jobject asyncContext,\n" +
            "    jstring globalName\n",
          to:
            "  ReactRuntime::ReactRuntime(\n" +
            "    JNIEnv* env,\n" +
            "    jlong runtimePointer,\n" +
            "    jobject registry,\n" +
            "    jobject asyncContext,\n" +
            "    jstring globalName,\n" +
            "    jobject invoker\n",
        },
        {
          from: "      ) {}\n",
          to:
            "      ) {\n" +
            "    using namespace facebook;\n" +
            "    using Holder = facebook::react::CallInvokerHolder;\n" +
            "    auto holder = jni::alias_ref<Holder::javaobject>(static_cast<Holder::javaobject>(invoker));\n" +
            "    std::weak_ptr<facebook::react::CallInvoker> weak = holder->cthis()->getCallInvoker();\n" +
            "    modules()->rustModules().attach(runtime(), {\n" +
            "      .post = [weak](std::function<void()> task) {\n" +
            "        if (auto js = weak.lock()) js->invokeAsync(std::move(task));\n" +
            "      },\n" +
            "      .report = [](facebook::jsi::Runtime& rt, const facebook::jsi::JSError& error) {\n" +
            "        try {\n" +
            '          auto utils = rt.global().getPropertyAsObject(rt, "ErrorUtils");\n' +
            '          utils.getPropertyAsFunction(rt, "reportError").callWithThis(rt, utils, error.value());\n' +
            "        } catch (const facebook::jsi::JSError&) {\n" +
            "          // An exception in the app's error handler must not strand the rest of the batch.\n" +
            "        }\n" +
            "      }\n" +
            "    });\n" +
            "  }\n",
        },
        {
          from: "    jstring globalName\n",
          to: "    jstring globalName,\n" + "    jobject invoker\n",
        },
        {
          from: "        new ReactRuntime(env, runtimePointer, registry, asyncContext, globalName)\n",
          to: "        new ReactRuntime(env, runtimePointer, registry, asyncContext, globalName, invoker)\n",
        },
        {
          from: '        "Ljava/lang/String;)J"\n',
          to: '        "Ljava/lang/String;Lcom/facebook/react/turbomodule/core/interfaces/CallInvokerHolder;)J"\n',
        },
      ],
    },
  ],
  "react/src/main/cpp/expo-modules-v2-react/ReactRuntime.h": [
    {
      kind: "class_specifier",
      startsWith: "class ReactRuntime : public ::expo::modules::v2::jsi::JavaScriptRuntime {",
      replacements: [
        {
          from:
            "    ReactRuntime(\n" +
            "      JNIEnv* env,\n" +
            "      jlong runtimePointer,\n" +
            "      jobject registry,\n" +
            "      jobject asyncContext,\n" +
            "      jstring globalName\n",
          to:
            "    ReactRuntime(\n" +
            "      JNIEnv* env,\n" +
            "      jlong runtimePointer,\n" +
            "      jobject registry,\n" +
            "      jobject asyncContext,\n" +
            "      jstring globalName,\n" +
            "      jobject invoker\n",
        },
        {
          from: "      jstring globalName\n",
          to: "      jstring globalName,\n" + "      jobject invoker\n",
        },
      ],
    },
  ],
  "react/src/main/kotlin/io/github/expo/modules/v2/react/ExpoModulesV2React.kt": [
    {
      kind: "object_declaration",
      startsWith: "object ExpoModulesV2React {",
      replacements: [
        {
          from: "  fun ensureLoaded() = ExpoModulesV2.load()\n",
          to:
            "  fun ensureLoaded() {\n" +
            "    ExpoModulesV2.load()\n" +
            "    // Rexc: when Rexc started first (Application.onCreate), kolibri already lives in librexc-core and\n" +
            "    // the call above was a no-op, so the JSI bridge would never load. A React host needs it: load it\n" +
            "    // here, the first time one attaches. A no-op when the line above loaded it.\n" +
            '    System.loadLibrary("expo-modules-v2")\n' +
            "  }\n",
        },
      ],
    },
  ],
  "react/src/main/kotlin/io/github/expo/modules/v2/react/ReactContextExtensions.kt": [
    {
      replacements: [
        {
          from: "import io.github.expo.modules.v2.ExpoObject\n",
          to:
            "import io.github.expo.modules.v2.ExpoObject\n" +
            "import io.github.expo.modules.v2.JavaScriptThrowable\n",
        },
        {
          from:
            "    return (context as? ReactExpoContext)?.reactContext ?: error(\n" +
            '      "${javaClass.name} belongs to a ${context.javaClass.name}, which has no " +\n' +
            '        "ReactApplicationContext",\n' +
            "    )\n",
          to: "    return (context as? ReactExpoContext)?.reactContext ?: throw NoReactContextException(javaClass.name, context.javaClass.name)\n",
        },
        {
          from: "  }\n" + "\n",
          to:
            "  }\n" +
            "\n" +
            "/**\n" +
            " * A member needs React Native's context, and its module or object belongs to another: a Rexc host's modules always do\n" +
            " * (`RexcAndroidContext`, in any process, with or without JavaScript), and a process that starts no React host - a\n" +
            " * service's own process - has no React context at all. Rust and JavaScript see the code `ERR_NO_REACT_CONTEXT`.\n" +
            " */\n" +
            "class NoReactContextException(owner: String, context: String) : JavaScriptThrowable(\n" +
            "  \"$owner needs React Native's context, and belongs to a $context, which is not one (a Rexc host's modules never \" +\n" +
            '    "are, and a process that starts no React host has none). Use androidContext for the app\'s Context, " +\n' +
            '    "reactContextOrNull to work without one, or a plain @ExpoModule for what only a React host may do",\n' +
            ") {\n" +
            '  override val code: String get() = "ERR_NO_REACT_CONTEXT"\n' +
            "}\n" +
            "\n",
        },
        {
          from:
            " * The Android [Context] of the app this module or shared object belongs to: its\n" +
            " * [reactContext], typed as a plain [Context].\n",
          to:
            " * The Android [Context] of the app this module or shared object belongs to, from its\n" +
            " * [AndroidExpoContext]: the React context, or the Application when a host such as Rexc owns the\n" +
            " * module with or without React Native.\n",
        },
        {
          from: "  get() = reactContext\n",
          to:
            "  get() {\n" +
            "    val context = context\n" +
            "    return (context as? AndroidExpoContext)?.androidContext ?: error(\n" +
            '      "${javaClass.name} belongs to a ${context.javaClass.name}, which has no Android Context",\n' +
            "    )\n" +
            "  }\n",
        },
        {
          from: "  get() = reactContextOrNull\n",
          to: "  get() = (contextOrNull as? AndroidExpoContext)?.androidContext\n",
        },
        {
          from: "/** The activity React Native currently runs in, or null when there is none. */\n",
          to: "/** The activity in front, or null when there is none. */\n",
        },
        {
          from: "  get() = reactContextOrNull?.currentActivity\n",
          to: "  get() = (contextOrNull as? AndroidExpoContext)?.currentActivity\n",
        },
      ],
    },
  ],
  "react/src/main/kotlin/io/github/expo/modules/v2/react/ReactExpoContext.kt": [
    {
      replacements: [
        {
          from: "open class ReactExpoContext(val reactContext: ReactApplicationContext) : ExpoContext()\n",
          to:
            "open class ReactExpoContext(val reactContext: ReactApplicationContext) : ExpoContext(), AndroidExpoContext {\n" +
            "  override val androidContext: android.content.Context\n" +
            "    get() = reactContext\n" +
            "\n" +
            "  override val currentActivity: android.app.Activity?\n" +
            "    get() = reactContext.currentActivity\n" +
            "}\n",
        },
      ],
    },
  ],
  "react/src/main/kotlin/io/github/expo/modules/v2/react/ReactRuntime.kt": [
    {
      replacements: [
        {
          from: "import com.facebook.react.bridge.ReactApplicationContext\n",
          to:
            "import com.facebook.react.bridge.ReactApplicationContext\n" +
            "import com.facebook.react.turbomodule.core.interfaces.CallInvokerHolder\n",
        },
        {
          from: "import io.github.expo.kolibri.CalledFromNative\n",
          to:
            "import io.github.expo.kolibri.CalledFromNative\n" +
            "import io.github.expo.modules.v2.ExpoContext\n",
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: '@CalledFromNative(by = "expo-modules-v2-react/ReactRuntime.h")',
      replacements: [
        {
          from: "  context: ReactExpoContext,\n",
          to:
            "  // Any context: a ReactExpoContext of this app, or one a host shares across React hosts (Rexc).\n" +
            "  context: ExpoContext,\n" +
            "  /** The React Native app this runtime belongs to. */\n" +
            "  val reactContext: ReactApplicationContext,\n",
        },
        {
          from: "  NativePointer(nativeCreate(jsRuntimePointer, context.moduleRegistry, asyncContext, globalName)),\n",
          to:
            "  NativePointer(nativeCreate(jsRuntimePointer, context.moduleRegistry, asyncContext, globalName,\n" +
            "    requireNotNull(reactContext.getJSCallInvokerHolder()))),\n",
        },
        {
          from:
            ") {\n" + "  val reactContext: ReactApplicationContext = context.reactContext\n" + "\n",
          to: ") {\n",
        },
        {
          from:
            "      reactContext: ReactApplicationContext,\n" +
            "      globalName: String = DEFAULT_GLOBAL_NAME,\n" +
            "      context: ReactExpoContext? = null,\n",
          to:
            "      reactContext: ReactApplicationContext,\n" +
            "      globalName: String = DEFAULT_GLOBAL_NAME,\n" +
            "      context: ExpoContext? = null,\n",
        },
        {
          from: "      context: ReactExpoContext? = null,\n",
          to: "      context: ExpoContext? = null,\n",
        },
        {
          from: "      require(context == null || context.reactContext === reactContext) {\n",
          to: "      require(context !is ReactExpoContext || context.reactContext === reactContext) {\n",
        },
        {
          from: "        context = context ?: ReactExpoContext(reactContext),\n",
          to:
            "        context = context ?: ReactExpoContext(reactContext),\n" +
            "        reactContext = reactContext,\n",
        },
        {
          from: "      globalName: String,\n",
          to: "      globalName: String,\n" + "      invoker: CallInvokerHolder,\n",
        },
      ],
    },
  ],
};
