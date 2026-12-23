/**
 * Rexc's edits to :api, the Kotlin and C++ core: Rexc's module registry hooks, Rust-backed functions, buffers and the rexc-jsi
 * host object, and the build that compiles Rexc's C++ (`packages/dev/improve/rexc/android/api`) with upstream's.
 */
import type { AnchoredEdits } from "@-/dev.improve.rexc.configs.patching.anchored-edits";

export const API_EDITS: AnchoredEdits = {
  "api/build.gradle.kts": [
    {
      replacements: [
        {
          from: 'val cppDir = layout.projectDirectory.dir("src/main/cpp")\n',
          to:
            'val cppDir = layout.projectDirectory.dir("src/main/cpp")\n' +
            "// Rexc: its own sources for this module are in the Rexc checkout around this copy (`packages/dev/improve/rexc/android/api`).\n" +
            'val rexcJsiDir = layout.settingsDirectory.dir("rexc-apple/Sources/rexc-jsi")\n' +
            'val rexcCppDir = layout.settingsDirectory.dir("packages/dev/improve/rexc/android/api/cpp")\n' +
            'val rexcKotlinDir = layout.settingsDirectory.dir("packages/dev/improve/rexc/android/api/kotlin")\n' +
            'val rexcDesktopDir = layout.settingsDirectory.dir("packages/dev/improve/rexc/android/api/desktop")\n',
        },
        {
          from: 'val kolibriCppDir = layout.buildDirectory.dir("kolibri-cpp")\n' + "\n",
          to:
            'val kolibriCppDir = layout.buildDirectory.dir("kolibri-cpp")\n' +
            "\n" +
            "// Rexc: one file of it is replaced (kolibri-patches in Rexc's api/cpp; see the file and UPSTREAM.md): kolibri cached each\n" +
            "// thread's JNIEnv forever, which breaks when JNA or jni-rs detaches a thread kolibri saw attached.\n" +
            'val kolibriPatches = rexcCppDir.dir("kolibri-patches")\n' +
            "\n",
        },
      ],
    },
    {
      kind: "property_declaration",
      startsWith: "val unpackKolibriCpp by tasks.registering(Sync::class) {",
      replacements: [
        {
          from: "  from(provider { zipTree(kolibriCpp.singleFile) })\n",
          to:
            "  from(provider { zipTree(kolibriCpp.singleFile) }) {\n" +
            '    exclude("kolibri/env.cpp")\n' +
            "  }\n" +
            "  from(kolibriPatches)\n",
        },
      ],
    },
    {
      kind: "call_expression",
      startsWith: "sourceSets {",
      replacements: [
        {
          from: '    java.setSrcDirs(listOf("src/main/kotlin", "src/desktop/kotlin"))\n',
          to: '    java.setSrcDirs(listOf("src/main/kotlin", "src/desktop/kotlin", rexcKotlinDir, rexcDesktopDir))\n',
        },
      ],
    },
    {
      kind: "property_declaration",
      startsWith: "val configureNative by tasks.registering(Exec::class) {",
      replacements: [
        {
          from: "  inputs.dir(cppDir)\n",
          to:
            "  inputs.dir(cppDir)\n" + "  inputs.dir(rexcJsiDir)\n" + "  inputs.dir(rexcCppDir)\n",
        },
        {
          from: '    "-DKOLIBRI_DIR=${kolibriCppDir.get().asFile.path}",\n',
          to:
            '    "-DKOLIBRI_DIR=${kolibriCppDir.get().asFile.path}",\n' +
            '    "-DREXC_JSI_DIR=${rexcJsiDir.asFile.path}",\n' +
            '    "-DREXC_CPP_DIR=${rexcCppDir.asFile.path}",\n',
        },
      ],
    },
    {
      kind: "property_declaration",
      startsWith: "val buildNative by tasks.registering(Exec::class) {",
      replacements: [
        {
          from: "  inputs.dir(cppDir)\n",
          to:
            "  inputs.dir(cppDir)\n" + "  inputs.dir(rexcJsiDir)\n" + "  inputs.dir(rexcCppDir)\n",
        },
      ],
    },
    {
      kind: "property_declaration",
      startsWith: "val copyNativeLibs by tasks.registering(Copy::class) {",
      replacements: [
        {
          from: '  from(nativeBuildDir.map { it.file("libexpo-modules-v2$sharedLibrarySuffix") })\n',
          to:
            '  from(nativeBuildDir.map { it.file("libexpo-modules-v2$sharedLibrarySuffix") })\n' +
            "  // Rexc: the JSI-free core the bridge links for kolibri.\n" +
            '  from(nativeBuildDir.map { it.file("librexc-core$sharedLibrarySuffix") })\n',
        },
      ],
    },
  ],
  "api/src/main/cpp/CMakeLists.txt": [
    {
      replacements: [
        {
          from: "add_subdirectory(${KOLIBRI_DIR} kolibri-build)\n" + "\n",
          to:
            "add_subdirectory(${KOLIBRI_DIR} kolibri-build)\n" +
            "\n" +
            "# --- Rexc: librexc-core, the JSI-free core ------------------------------------------------------\n" +
            "# kolibri (the one copy in the process) plus the Rexc C ABI. It links nothing with JavaScript in it,\n" +
            "# so a process that only serves Rust loads this library alone. The JSI bridge below links it for\n" +
            "# kolibri instead of carrying its own copy: one per-thread binary buffer, one cached JavaVM.\n" +
            "# Rexc's C++ (rexc/ and kolibri-patches/): Gradle passes its directory in the Rexc checkout.\n" +
            "if (NOT DEFINED REXC_CPP_DIR)\n" +
            '  set(REXC_CPP_DIR "${CMAKE_CURRENT_LIST_DIR}/../../../../../../packages/dev/improve/rexc/android/api/cpp")\n' +
            "endif ()\n" +
            'file(GLOB_RECURSE REXC_CORE_SOURCES CONFIGURE_DEPENDS "${REXC_CPP_DIR}/rexc/*.cpp")\n' +
            "add_library(rexc-core SHARED ${REXC_CORE_SOURCES})\n" +
            "add_dependencies(rexc-core kolibri)\n" +
            "target_include_directories(rexc-core PUBLIC\n" +
            "        $<TARGET_PROPERTY:kolibri,INTERFACE_INCLUDE_DIRECTORIES>)\n" +
            "target_compile_definitions(rexc-core PUBLIC\n" +
            "        $<TARGET_PROPERTY:kolibri,INTERFACE_COMPILE_DEFINITIONS>)\n" +
            "if (APPLE)\n" +
            '  target_link_options(rexc-core PRIVATE "LINKER:-force_load,$<TARGET_FILE:kolibri>")\n' +
            "else ()\n" +
            '  target_link_options(rexc-core PRIVATE "LINKER:--whole-archive" "$<TARGET_FILE:kolibri>" "LINKER:--no-whole-archive")\n' +
            "endif ()\n" +
            "find_package(Threads REQUIRED)\n" +
            "target_link_libraries(rexc-core PRIVATE Threads::Threads)\n" +
            "target_compile_options(rexc-core PRIVATE -Wall -Wextra -Werror)\n" +
            "\n",
        },
        {
          from: "# picked up without editing this list.\n",
          to:
            "# picked up without editing this list.\n" +
            "if (NOT DEFINED REXC_JSI_DIR)\n" +
            '  set(REXC_JSI_DIR "${CMAKE_CURRENT_LIST_DIR}/../../../../../../rexc-apple/Sources/rexc-jsi")\n' +
            "endif ()\n" +
            'get_filename_component(REXC_JSI_INCLUDE_DIR "${REXC_JSI_DIR}" DIRECTORY)\n' +
            "\n",
        },
        {
          from: '        "${CMAKE_CURRENT_SOURCE_DIR}/expo-modules-v2/*.cpp"\n',
          to:
            '        "${CMAKE_CURRENT_SOURCE_DIR}/expo-modules-v2/*.cpp"\n' +
            '        "${REXC_JSI_DIR}/*.cpp"\n',
        },
        {
          from: "target_include_directories(expo-modules-v2 PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})\n",
          to: 'target_include_directories(expo-modules-v2 PRIVATE ${CMAKE_CURRENT_SOURCE_DIR} "${REXC_JSI_INCLUDE_DIR}")\n',
        },
        {
          from: "# jsi is not listed directly: expo-jsi already links it PUBLIC.\n",
          to:
            "# jsi is not listed directly: expo-jsi already links it PUBLIC.\n" +
            "# Rexc: kolibri comes from librexc-core (re-exported on Apple, where test-support and benchmark link\n" +
            "# this library for it). Linux and Android resolve it through the flat namespace.\n",
        },
        {
          from: "        kolibri\n",
          to: "        rexc-core\n",
        },
        {
          from: "        expo-jsi\n" + ")\n",
          to:
            "        expo-jsi\n" +
            ")\n" +
            "if (APPLE)\n" +
            '  target_link_options(expo-modules-v2 PRIVATE "LINKER:-reexport_library,$<TARGET_FILE:rexc-core>")\n' +
            "endif ()\n",
        },
        {
          from: "set_target_properties(expo-modules-v2 PROPERTIES BUILD_RPATH ${HERMES_ENV_LIBS_DIR})\n",
          to: 'set_target_properties(expo-modules-v2 PROPERTIES BUILD_RPATH "${HERMES_ENV_LIBS_DIR};@loader_path")\n',
        },
      ],
    },
  ],
  "api/src/main/cpp/expo-modules-v2/decoders/ModuleDescriptorDecoder.cpp": [
    {
      kind: "function_definition",
      startsWith: "descriptor::ModuleDescriptorPayload decodeModuleDescriptorPayload(",
      replacements: [
        {
          from: "      .views = std::move(views)\n",
          to:
            "      .views = std::move(views),\n" +
            "      // Rexc: a module's trailer, read by JModuleRegistry after the shared payload.\n" +
            "      .rsEvents = {}\n",
        },
      ],
    },
  ],
  "api/src/main/cpp/expo-modules-v2/descriptor/ExpectedType.cpp": [
    {
      kind: "function_definition",
      startsWith: "std::string ExpectedType::jniDescriptor() const {",
      replacements: [
        {
          from: "        [](const Function&) { return desc<jsi::JavaScriptFunction>(); },\n",
          to:
            "        // An Object: the trampoline takes a JavaScript function, or a ForeignFunction (Rexc: a Rust closure).\n" +
            "        [](const Function&) { return desc<jobject>(); },\n",
        },
      ],
    },
  ],
  "api/src/main/cpp/expo-modules-v2/descriptor/ModuleDescriptorPayload.h": [
    {
      replacements: [
        {
          from: "#pragma once\n" + "\n",
          to: "#pragma once\n" + "\n" + "#include <string>\n",
        },
      ],
    },
    {
      kind: "struct_specifier",
      startsWith: "struct ModuleDescriptorPayload {",
      replacements: [
        {
          from: "    std::vector<ViewSpec> views;\n",
          to:
            "    std::vector<ViewSpec> views;\n" +
            "    /** Rexc: the names of the module's `@RS` events, which JavaScript cannot listen to (modules only). */\n" +
            "    std::vector<std::string> rsEvents;\n",
        },
      ],
    },
  ],
  "api/src/main/cpp/expo-modules-v2/events/EventEmitter.cpp": [
    {
      kind: "function_definition",
      startsWith: "Declared eventOf(",
      replacements: [
        {
          from: "      if (index < 0) {\n",
          to:
            "      if (index < 0) {\n" +
            "        if (emitter.node->isRsEvent(name)) {\n" +
            "          throwJSError(rt, {\n" +
            '            "\'",\n' +
            "            name,\n" +
            '            "\' is @RS: only Rust hears it, so JavaScript cannot listen to it - drop @RS to emit it to "\n' +
            '            "JavaScript too, if its payload can cross",\n' +
            "          });\n" +
            "        }\n",
        },
      ],
    },
  ],
  "api/src/main/cpp/expo-modules-v2/jni/JModuleRegistry.cpp": [
    {
      kind: "function_definition",
      startsWith:
        "std::optional<descriptor::ModuleDescriptorPayload> JModuleRegistry::Accessors::encodeModule(",
      replacements: [
        {
          from: "      decoders::decodeModuleDescriptorPayload(reader, declaringClass);\n",
          to:
            "      decoders::decodeModuleDescriptorPayload(reader, declaringClass);\n" +
            "    // Rexc: the module's `@RS` event names (ModuleDescriptorEncoder.encodeModule).\n" +
            "    const size_t rsEventCount = reader.readCount();\n" +
            "    descriptor.rsEvents.reserve(rsEventCount);\n" +
            "    for (size_t i = 0; i < rsEventCount; i++) {\n" +
            "      descriptor.rsEvents.push_back(reader.readString());\n" +
            "    }\n",
        },
      ],
    },
  ],
  "api/src/main/cpp/expo-modules-v2/jsi/JavaScriptRuntime.cpp": [
    {
      kind: "namespace_definition",
      startsWith: "namespace expo::modules::v2::jsi {",
      replacements: [
        {
          from: "  JavaScriptRuntime::~JavaScriptRuntime() {\n",
          to:
            "  JavaScriptRuntime::~JavaScriptRuntime() {\n" +
            "    if (modules_) {\n" +
            "      modules_->rustModules().close(*runtime_);\n" +
            "    }\n",
        },
      ],
    },
  ],
  "api/src/main/cpp/expo-modules-v2/jsi/ModulesHostObject.cpp": [
    {
      replacements: [
        {
          from: "#include <expo-modules-v2/jsi/ModulesHostObject.h>\n",
          to:
            "#include <expo-modules-v2/jsi/ModulesHostObject.h>\n" +
            "#include <rexc-jsi/Registry.h>\n",
        },
      ],
    },
    {
      kind: "function_definition",
      startsWith: "facebook::jsi::Value ModulesHostObject::get(",
      replacements: [
        {
          from: "    try {\n",
          to:
            "    try {\n" +
            "      if (auto module = rustModules_.get(rt, moduleName)) {\n" +
            "        return facebook::jsi::Value(rt, materialized_.emplace(moduleName, std::move(*module)).first->second);\n" +
            "      }\n",
        },
        {
          from: "        std::move(desc->events)\n",
          to: "        std::move(desc->events),\n" + "        std::move(desc->rsEvents)\n",
        },
      ],
    },
    {
      kind: "function_definition",
      startsWith: "std::vector<facebook::jsi::PropNameID> ModulesHostObject::getPropertyNames(",
      replacements: [
        {
          from: "      }\n" + "    }\n" + "\n",
          to:
            "      }\n" +
            "    }\n" +
            "\n" +
            "    for (std::string& name: ::rexc::js::names()) {\n" +
            "      list(std::move(name));\n" +
            "    }\n",
        },
      ],
    },
  ],
  "api/src/main/cpp/expo-modules-v2/jsi/ModulesHostObject.h": [
    {
      replacements: [
        {
          from: "#include <jsi/jsi.h>\n",
          to: "#include <jsi/jsi.h>\n" + "#include <rexc-jsi/Modules.h>\n",
        },
      ],
    },
    {
      kind: "class_specifier",
      startsWith: "class ModulesHostObject : public facebook::jsi::HostObject {",
      replacements: [
        {
          from: "    ~ModulesHostObject() override;\n",
          to:
            "    ~ModulesHostObject() override;\n" +
            "    ::rexc::js::Modules& rustModules() { return rustModules_; }\n",
        },
        {
          from: "    std::optional<facebook::jsi::Object> hostModules_;\n",
          to:
            "    std::optional<facebook::jsi::Object> hostModules_;\n" +
            "    ::rexc::js::Modules rustModules_;\n",
        },
      ],
    },
  ],
  "api/src/main/cpp/expo-modules-v2/modules/ModuleNativeState.cpp": [
    {
      kind: "function_definition",
      startsWith: "ModuleNativeState::ModuleNativeState(",
      replacements: [
        {
          from: "    std::vector<descriptor::EventSpec> events\n",
          to:
            "    std::vector<descriptor::EventSpec> events,\n" +
            "    std::vector<std::string> rsEvents\n",
        },
        {
          from: "      events_(std::move(events)) {\n",
          to:
            "      events_(std::move(events)),\n" +
            "      rsEvents_(std::move(rsEvents)) {\n" +
            "  }\n" +
            "\n" +
            "  bool ModuleNativeState::isRsEvent(const std::string_view name) const {\n" +
            "    for (const std::string& event : rsEvents_) {\n" +
            "      if (event == name) {\n" +
            "        return true;\n" +
            "      }\n" +
            "    }\n" +
            "    return false;\n",
        },
      ],
    },
  ],
  "api/src/main/cpp/expo-modules-v2/modules/ModuleNativeState.h": [
    {
      replacements: [
        {
          from: "#include <span>\n",
          to: "#include <span>\n" + "#include <string>\n" + "#include <string_view>\n",
        },
      ],
    },
    {
      kind: "class_specifier",
      startsWith: "class ModuleNativeState final : public objects::ObjectNativeState {",
      replacements: [
        {
          from: "      std::vector<descriptor::EventSpec> events\n",
          to:
            "      std::vector<descriptor::EventSpec> events,\n" +
            "      std::vector<std::string> rsEvents = {}\n",
        },
        {
          from:
            "    [[nodiscard]] std::span<const descriptor::EventSpec> events() const override;\n" +
            "\n",
          to:
            "    [[nodiscard]] std::span<const descriptor::EventSpec> events() const override;\n" +
            "\n" +
            "    [[nodiscard]] bool isRsEvent(std::string_view name) const override;\n" +
            "\n",
        },
        {
          from: "    std::vector<descriptor::EventSpec> events_;\n",
          to:
            "    std::vector<descriptor::EventSpec> events_;\n" +
            "    std::vector<std::string> rsEvents_;\n",
        },
      ],
    },
  ],
  "api/src/main/cpp/expo-modules-v2/objects/ObjectNativeState.h": [
    {
      kind: "class_specifier",
      startsWith:
        "class ObjectNativeState : public ::expo::jsi::ChainedNativeStateOf<ObjectNativeState> {",
      replacements: [
        {
          from: "      return -1;\n" + "    }\n" + "\n",
          to:
            "      return -1;\n" +
            "    }\n" +
            "\n" +
            "    /**\n" +
            "     * Rexc: whether [name] is a `@RS` event of this object - declared for Rust, which alone hears it, and left\n" +
            "     * out of [events]. The emitter names it when JavaScript tries to listen.\n" +
            "     */\n" +
            "    [[nodiscard]] virtual bool isRsEvent(std::string_view /* name */) const { return false; }\n" +
            "\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/ExpoContext.kt": [
    {
      kind: "class_declaration",
      startsWith: "open class ExpoContext : AutoCloseable {",
      replacements: [
        {
          from: "  val moduleRegistry: ModuleRegistry = ModuleRegistry(this)\n" + "\n",
          to:
            "  val moduleRegistry: ModuleRegistry = ModuleRegistry(this)\n" +
            "\n" +
            "  /**\n" +
            "   * Whether this context owns modules other contexts also serve (Rexc's process-wide context). Such a\n" +
            "   * module stays bound here when another registry registers it, and only this context destroys it.\n" +
            "   */\n" +
            "  open val sharesModules: Boolean\n" +
            "    get() = false\n" +
            "\n",
        },
        {
          from: "    for (module in moduleRegistry.modules()) {\n",
          to:
            "    for (module in moduleRegistry.modules()) {\n" +
            "      // A module this context only borrowed from a sharing context outlives it.\n" +
            "      if (module.contextOrNull?.let { it !== this && it.sharesModules } == true) continue\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/Module.kt": [
    {
      kind: "class_declaration",
      startsWith: "abstract class Module : ExpoObject() {",
      replacements: [
        {
          from: "  open fun `name$ExpoModulesV2`(): String? = null\n" + "\n",
          to:
            "  open fun `name$ExpoModulesV2`(): String? = null\n" +
            "\n" +
            "  /** Rexc: the module's `@Rexc` member table, stamped by the compiler plugin on a `@RexcModule`. */\n" +
            "  open fun `rexc$ExpoModulesV2`(): String? = null\n" +
            "\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/args/Trampoline.kt": [
    {
      kind: "object_declaration",
      startsWith: "@CalledFromNative",
      replacements: [
        {
          from: "  fun takeOverflowResult(): Any? {\n" + "    return overflowResult\n" + "  }\n",
          to:
            "  fun takeOverflowResult(): Any? {\n" +
            "    // Rexc: taken, so the thread does not keep a large value until its next one.\n" +
            "    return overflowResult.also { overflowResult = null }\n" +
            "  }\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/async/AsyncContext.kt": [
    {
      kind: "class_declaration",
      startsWith: '@CalledFromNative(by = "expo-modules-v2/jni/JAsyncContext.h")',
      replacements: [
        {
          from: "class AsyncContext(val scheduler: JSScheduler = DefaultJSScheduler()) {\n",
          to:
            "// Rexc: open, so a host with no JavaScript runtime (Rust) can receive settles and event deliveries.\n" +
            "open class AsyncContext(val scheduler: JSScheduler = DefaultJSScheduler()) {\n",
        },
        {
          from: "  internal fun resolveOnJSThread(\n",
          to: "  internal open fun resolveOnJSThread(\n",
        },
        {
          from: "      )\n" + "    }\n" + "  }\n" + "\n",
          to:
            "      )\n" +
            "    }\n" +
            "  }\n" +
            "\n" +
            "  internal open fun rejectOnJSThread(id: Long, code: String, message: String, stack: String?, throwable: Throwable?) {\n" +
            "    rejectOnJSThread(id, code, message, stack)\n" +
            "  }\n" +
            "\n",
        },
        {
          from: "  internal fun rejectOnJSThread(id: Long, code: String, message: String, stack: String?) {\n",
          to: "  internal open fun rejectOnJSThread(id: Long, code: String, message: String, stack: String?) {\n",
        },
        {
          from: "    nativeReject(pointer, id, code, message, stack)\n" + "  }\n" + "\n",
          to:
            "    nativeReject(pointer, id, code, message, stack)\n" +
            "  }\n" +
            "\n" +
            "  /** Rexc: hands one emit to this context's host. A JavaScript runtime converts it for its listeners. */\n" +
            "  internal open fun deliverEvent(\n" +
            "    event: io.github.expo.modules.v2.events.Event<*>,\n" +
            "    name: String,\n" +
            "    descriptor: TypeDescriptor,\n" +
            "    useBuffer: Boolean,\n" +
            "    payload: Any?,\n" +
            "  ) = io.github.expo.modules.v2.events.EventSupport.deliver(this, event, name, descriptor, useBuffer, payload)\n" +
            "\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/async/PromiseHandle.kt": [
    {
      kind: "class_declaration",
      startsWith: '@CalledFromNative(by = "expo-modules-v2/jni/JAsyncContext.h")',
      replacements: [
        {
          from: "  private var rejected: Boolean = false\n",
          to:
            "  private var rejected: Boolean = false\n" +
            "  private var errorFields: Throwable? = null\n" +
            "\n" +
            "  /** Rexc: the coroutine [launch] started, so a host that drops the call can cancel it. */\n" +
            "  @Volatile\n" +
            "  internal var job: Job? = null\n",
        },
        {
          from: "        }\n" + "      }\n",
          to: "        }\n" + "      }.also { job = it }\n",
        },
        {
          from:
            "    // Described here, on the settling thread, so the JS thread only crosses the result over.\n" +
            "    val code = if (throwable is CancellationException) {\n" +
            "      CANCELLED_CODE\n" +
            "    } else {\n" +
            "      ThrowableHelper.codeOf(throwable)\n" +
            "    }\n",
          to: "    val code = if (throwable is CancellationException) CANCELLED_CODE else ThrowableHelper.codeOf(throwable)\n",
        },
        {
          from: "    value = arrayOf(code, ThrowableHelper.messageOf(throwable), throwable.stackTraceToString())\n",
          to:
            "    value = arrayOf(code, ThrowableHelper.messageOf(throwable), throwable.stackTraceToString())\n" +
            "    errorFields = throwable.takeIf { it is dev.improve.rexc.RexcErrorFields }\n",
        },
        {
          from: "      context.rejectOnJSThread(id, description[0], description[1], description[2])\n",
          to:
            "      val fields = errorFields\n" +
            "      errorFields = null\n" +
            "      context.rejectOnJSThread(id, description[0], description[1], description[2], fields)\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/binary/ModuleDescriptorEncoder.kt": [
    {
      replacements: [
        {
          from: " * [reportsMemoryPressure: bool]       // shared classes only, see [encodeSharedClass]\n",
          to:
            " * [reportsMemoryPressure: bool]       // shared classes only, see [encodeSharedClass]\n" +
            " * [rsEventCount: i32, names]  // modules only (Rexc), see [encodeModule]\n",
        },
      ],
    },
    {
      kind: "object_declaration",
      startsWith: "internal object ModuleDescriptorEncoder {",
      replacements: [
        {
          from: "    )\n" + "  }\n" + "\n",
          to:
            "    )\n" +
            "  }\n" +
            "\n" +
            "  /**\n" +
            "   * A module's exports, followed by the names of its `@RS` events (Rexc): JavaScript cannot listen to them, and\n" +
            "   * the emitter says why when it tries (`rsEventCount: i32`, then each name as a string).\n" +
            "   */\n" +
            "  fun encodeModule(\n" +
            "    buf: BinaryBuffer,\n" +
            "    functions: List<ModuleFunctionDefinition>,\n" +
            "    properties: List<ModulePropertyDefinition>,\n" +
            "    sharedClasses: List<ModuleSharedClassDefinition>,\n" +
            "    events: List<ModuleEventDefinition>,\n" +
            "    views: List<ModuleView>,\n" +
            "    rsEvents: List<String>,\n" +
            "  ): Int {\n" +
            "    return buf.writeDescriptor(functions, properties, sharedClasses, events, views) {\n" +
            "      putInt(rsEvents.size)\n" +
            "      rsEvents.forEach { putString(it) }\n" +
            "    }\n" +
            "  }\n" +
            "\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/binary/BinaryValueCodec.kt": [
    {
      replacements: [
        {
          from:
            "import io.github.expo.modules.v2.records.readers.BufferRecordReader\n" +
            "import io.github.expo.modules.v2.records.writers.BufferRecordWriter\n",
          to:
            "import io.github.expo.modules.v2.records.readRecord\n" +
            "import io.github.expo.modules.v2.records.writeRecord\n",
        },
        {
          from: "        RecordRegistry.typeFor(schemaId).codec.decode(BufferRecordReader(buf))\n",
          to: "        buf.readRecord { RecordRegistry.typeFor(schemaId).codec.decode(it) }  // Rexc: with the thread's reader\n",
        },
        {
          from:
            "    val writer = BufferRecordWriter(buf)\n" + "    type.anyCodec.encode(value as Record, writer)\n",
          to: "    buf.writeRecord { type.anyCodec.encode(value as Record, it) }  // Rexc: with the thread's writer\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/converters/RecordConverter.kt": [
    {
      replacements: [
        {
          from:
            "import io.github.expo.modules.v2.records.readers.BufferRecordReader\n" +
            "import io.github.expo.modules.v2.records.readers.MapRecordReader\n" +
            "import io.github.expo.modules.v2.records.writers.BufferRecordWriter\n",
          to:
            "import io.github.expo.modules.v2.records.readRecord\n" +
            "import io.github.expo.modules.v2.records.readers.MapRecordReader\n" +
            "import io.github.expo.modules.v2.records.writeRecord\n",
        },
        {
          from: "      recordType.anyCodec.encode(record, BufferRecordWriter(buf))\n",
          to: "      buf.writeRecord { recordType.anyCodec.encode(record, it) }  // Rexc: with the thread's writer, not a new one\n",
        },
        {
          from: "      recordType.anyCodec.decode(BufferRecordReader(buf))\n",
          to: "      buf.readRecord { recordType.anyCodec.decode(it) }  // Rexc: with the thread's reader, not a new one\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/records/readers/BufferRecordReader.kt": [
    {
      replacements: [
        {
          from: "  private val buffer: BinaryBuffer,\n" + ") : RecordReader {\n",
          to:
            "  internal var current: BinaryBuffer?,\n" +
            ") : RecordReader {\n" +
            "  // Rexc: each thread keeps one reader, over the buffer of the record it reads (RecordBuffers).\n" +
            "  private val buffer: BinaryBuffer get() = current!!\n" +
            "\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/records/writers/BufferRecordWriter.kt": [
    {
      replacements: [
        {
          from: "  private val buffer: BinaryBuffer,\n" + ") : RecordWriter {\n",
          to:
            "  internal var current: BinaryBuffer?,\n" +
            ") : RecordWriter {\n" +
            "  // Rexc: each thread keeps one writer, over the buffer of the record it writes (RecordBuffers).\n" +
            "  private val buffer: BinaryBuffer get() = current!!\n" +
            "\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/converters/FunctionConverter.kt": [
    {
      kind: "class_declaration",
      startsWith: "internal class FunctionConverter(",
      replacements: [
        {
          from: "  private val returnsUnit = returns.kind == CppType.UNIT\n" + "\n",
          to:
            "  private val returnsUnit = returns.kind == CppType.UNIT\n" +
            "\n" +
            "  private val signature = FunctionSignature(params, returns, returnsUnit, returnsPromise, isSuspend)\n" +
            "\n",
        },
        {
          from: "    get() = false\n" + "\n",
          to:
            "    get() = false\n" +
            "\n" +
            "  private val primitive = descriptor.primitive\n" +
            "\n" +
            "  private val wrap = descriptor.wrap\n" +
            "\n" +
            "  private val buffered = descriptor.buffered\n" +
            "\n",
        },
        {
          from: "  override fun fromJni(value: Any?): Any? = handleNullable(value) { handle ->\n",
          to:
            "  override fun fromJni(value: Any?): Any? = handleNullable(value) { handle ->\n" +
            "    if (primitive != null) {\n" +
            "      // A primitive `fun interface`: a Rust closure calls with nothing boxed; a JavaScript function boxes, as always.\n" +
            "      return@handleNullable primitive.factory(handle as? SlotFunction ?: BoxedSlotFunction(lambdaOf(handle), primitive))\n" +
            "    }\n" +
            "    if (buffered != null && handle is BufferedFunction) {\n" +
            "      // Stage S7: a sync `fun interface` backed by a Rust closure: unboxed, @CriticalNative, zero FunctionN wrapper.\n" +
            "      // The last argument is unused: every call releases the handles it lent, whatever its arguments are.\n" +
            "      return@handleNullable buffered.invoke(handle, params, returns, false)\n" +
            "    }\n" +
            "    val lambda = lambdaOf(handle)\n" +
            "    wrap?.invoke(lambda) ?: lambda\n" +
            "  }\n" +
            "\n" +
            "  private fun lambdaOf(handle: Any): Function<Any?> {\n" +
            "    if (handle is ForeignFunction) {\n" +
            "      return handle.toLambda(signature)\n" +
            "    }\n",
        },
        {
          from: "    if (isSuspend) {\n",
          to: "    return if (isSuspend) {\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/converters/SharedObjectConverter.kt": [
    {
      replacements: [
        {
          from: "package io.github.expo.modules.v2.converters\n" + "\n",
          to:
            "package io.github.expo.modules.v2.converters\n" +
            "\n" +
            "import dev.improve.rexc.RexcBuffer\n" +
            "import dev.improve.rexc.RexcBufferException\n" +
            "import dev.improve.rexc.RexcRefs\n",
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: "internal class SharedObjectConverter(",
      replacements: [
        {
          from: "  override fun toJni(value: SharedObject?): Any? = value\n" + "\n",
          to:
            "  override fun toJni(value: SharedObject?): Any? = value\n" +
            "\n" +
            "  // Rexc: a RexcBuffer crosses the binary buffer to Rust as an async member's result or in a closure's arguments: its\n" +
            "  // handle, lent until Rust has read it (RexcCalls.resolve, RustFunction), of which Rust takes a reference of its own\n" +
            '  // (DESIGN.md, "Buffers").\n',
        },
        {
          from: "  override fun writeToBuffer(buf: BinaryBuffer, value: SharedObject?) {\n",
          to:
            "  override fun writeToBuffer(buf: BinaryBuffer, value: SharedObject?) {\n" +
            "    if (sharedClass == RexcBuffer::class.java) {\n" +
            "      buf.writePresent(value) { putLong(RexcRefs.lend(it)) }\n" +
            "      return\n" +
            "    }\n",
        },
        {
          from: "  override fun readFromBuffer(buf: BinaryBuffer): SharedObject? {\n",
          to:
            "  override fun readFromBuffer(buf: BinaryBuffer): SharedObject? {\n" +
            "    if (sharedClass == RexcBuffer::class.java) throw RexcBufferException.unsupportedPosition()\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/converters/SharedRefConverter.kt": [
    {
      replacements: [
        {
          from: "package io.github.expo.modules.v2.converters\n" + "\n",
          to:
            "package io.github.expo.modules.v2.converters\n" +
            "\n" +
            "import dev.improve.rexc.RexcRefs\n" +
            "import dev.improve.rexc.RexcSharedRef\n",
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: "internal class SharedRefConverter(",
      replacements: [
        {
          from:
            "      if (!refClass.isInstance(ref.ref)) {\n" +
            "        throw IllegalArgumentException(\n" +
            '          "Expected a SharedRef<${refClass.simpleName}>, got ${ref.javaClass.simpleName} " +\n' +
            '            "carrying a ${ref.ref.javaClass.simpleName}",\n' +
            "        )\n" +
            "      }\n",
          to: "      checkCarries(ref.ref, ref)\n",
        },
        {
          from: "  override fun toJni(value: SharedRef<*>?): Any? = value\n" + "\n",
          to:
            "  override fun toJni(value: SharedRef<*>?): Any? = value\n" +
            "\n" +
            "  // Rexc: JavaScript never takes a shared object through the buffer, but Rust does, for a closure's argument or result\n" +
            "  // and an event's payload: the carried object's handle (DESIGN.md, \"Platform objects\"). Written handles are lent for\n" +
            "  // the call; read ones were given by Rust and are adopted.\n",
        },
        {
          from: '    error("No typed encoding for a shared ref (SharedRef<${refClass.name}>)")\n',
          to: "    buf.writePresent(value) { putLong(RexcRefs.lend(it.ref)) }\n",
        },
        {
          from:
            "  override fun readFromBuffer(buf: BinaryBuffer): SharedRef<*>? {\n" +
            '    error("No typed decoding for a shared ref (SharedRef<${refClass.name}>)")\n',
          to:
            "  override fun readFromBuffer(buf: BinaryBuffer): SharedRef<*>? =\n" +
            "    buf.readPresent {\n" +
            "      val ref = RexcRefs.take(getLong())\n" +
            "      checkCarries(ref, null)\n" +
            "      RexcSharedRef(ref)\n" +
            "    }\n" +
            "\n" +
            "  private fun checkCarries(ref: Any, wrapper: SharedRef<*>?) {\n" +
            "    if (!refClass.isInstance(ref)) {\n" +
            "      throw IllegalArgumentException(\n" +
            '        "Expected a SharedRef<${refClass.simpleName}>, got ${wrapper?.javaClass?.simpleName ?: "one"} " +\n' +
            '          "carrying a ${ref.javaClass.simpleName}",\n' +
            "      )\n" +
            "    }\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/events/Event.kt": [
    {
      kind: "function_declaration",
      startsWith: "fun emit(payload: T) {",
      replacements: [
        {
          from:
            "      context.scheduler.postOrExecuteIfOnJsThread {\n" +
            "        EventSupport.deliver(context, this, name, descriptor, useBuffer, payload)\n" +
            "      }\n",
          to:
            "      if (context.scheduler.isOnJSThread) {\n" +
            "        context.deliverEvent(this, name, descriptor, useBuffer, payload)\n" +
            "      } else {\n" +
            "        context.scheduler.post {\n" +
            "          context.deliverEvent(this, name, descriptor, useBuffer, payload)\n" +
            "        }\n" +
            "      }\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/modules/ModuleBuilder.kt": [
    {
      kind: "class_declaration",
      startsWith: "class ModuleBuilder {",
      replacements: [
        {
          from: "  internal val events = mutableListOf<ModuleEventDefinition>()\n" + "\n",
          to:
            "  internal val events = mutableListOf<ModuleEventDefinition>()\n" +
            "\n" +
            "  /**\n" +
            "   * Rexc: the exports only Rust calls or hears (`@RS`). They are declared like the rest, so Rust binds them, but\n" +
            "   * JavaScript's registry leaves them out.\n" +
            "   */\n" +
            "  internal val rs = HashSet<String>()\n" +
            "\n",
        },
        {
          from:
            "    events.add(ModuleEventDefinition(jsName = jsName, payloadType = resolved(type)))\n" +
            "  }\n" +
            "\n",
          to:
            "    events.add(ModuleEventDefinition(jsName = jsName, payloadType = resolved(type)))\n" +
            "  }\n" +
            "\n" +
            "  /** Rexc: keeps the export already declared as [jsName] from JavaScript; Rust still binds it. */\n" +
            "  fun rs(jsName: String) {\n" +
            "    rs.add(jsName)\n" +
            "  }\n" +
            "\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/modules/ModuleRegistry.kt": [
    {
      replacements: [
        {
          from: "import java.nio.BufferOverflowException\n",
          to:
            "import java.nio.BufferOverflowException\n" +
            "import java.util.concurrent.ConcurrentHashMap\n",
        },
        {
          from: "  private val modules = LinkedHashMap<String, Entry>()\n",
          to:
            "  private val modules = LinkedHashMap<String, Entry>()\n" +
            "\n" +
            "  /** Rexc: what [module] found. Kotlin looks modules up many times a frame, and none is ever removed. */\n" +
            "  private val found = ConcurrentHashMap<Class<*>, Module>()\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith: "internal fun <T : Module> module(type: Class<T>): T? {",
      replacements: [
        {
          from:
            "    val module = synchronized(modules) { modules.values.firstOrNull { type.isInstance(it.module) }?.module }\n" +
            "    return module?.let(type::cast)\n",
          to:
            "    found[type]?.let { return type.cast(it) }\n" +
            "    val module = synchronized(modules) { modules.values.firstOrNull { type.isInstance(it.module) }?.module }\n" +
            "    if (module != null) found[type] = module\n" +
            "    return module?.let(type::cast)\n",
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: "private class Entry(",
      replacements: [
        {
          from: "    lateinit var events: List<ModuleEventDefinition>\n",
          to:
            "    lateinit var events: List<ModuleEventDefinition>\n" +
            "\n" +
            "    /** Rexc: the names of the `@RS` events, which JavaScript is told it cannot listen to. */\n" +
            "    var rsEvents: List<String> = emptyList()\n",
        },
        {
          from: "      }\n" + "    }\n" + "\n",
          to:
            "      }\n" +
            "    }\n" +
            "\n" +
            "    // Rexc: what only Rust calls or hears (`@RS`) is not JavaScript's.\n",
        },
        {
          from: "      properties = definition.properties\n",
          to:
            "      val rs = definition.rs\n" +
            "      properties = definition.properties.filter { it.jsName !in rs }\n",
        },
        {
          from: "      events = definition.events\n" + "      functions = definition.functions\n",
          to:
            "      events = definition.events.filter { it.jsName !in rs }\n" +
            "      rsEvents = definition.events.map { it.jsName }.filter { it in rs }\n" +
            "      functions = definition.functions.filter { it.jsName !in rs }\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith: "private fun add(name: String, module: Module, definition: ModuleBuilder?) {",
      replacements: [
        {
          from: "      module.bindContext(context)\n",
          to:
            "      // A module owned by a sharing context (Rexc) keeps that context: this registry only serves it.\n" +
            "      val owner = module.contextOrNull\n" +
            "      if (owner == null || owner === context || !owner.sharesModules) {\n" +
            "        module.bindContext(context)\n" +
            "      }\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith:
        '@Suppress("unused")\n' +
        '  @CalledFromNative(by = "expo-modules-v2/jni/JModuleRegistry.h")\n' +
        "  private fun encodeModule(name: String): Any? {",
      replacements: [
        {
          from: "      ModuleDescriptorEncoder.encode(\n",
          to: "      ModuleDescriptorEncoder.encodeModule(\n",
        },
        {
          from: "        moduleViews(name, entry.views),\n",
          to: "        moduleViews(name, entry.views),\n" + "        entry.rsEvents,\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/types/TypeDescriptor.kt": [
    {
      replacements: [
        {
          from: "import io.github.expo.modules.v2.converters.DoubleConverter\n",
          to:
            "import io.github.expo.modules.v2.converters.BufferedFunction\n" +
            "import io.github.expo.modules.v2.converters.DoubleConverter\n" +
            "import io.github.expo.modules.v2.converters.PrimitiveLambda\n",
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: "class Function(",
      replacements: [
        {
          from: "    val isNullable: Boolean,\n",
          to:
            "    val isNullable: Boolean,\n" +
            "    /**\n" +
            "     * For a primitive `fun interface` parameter (the compiler plugin's): its shape and the factory of its object,\n" +
            "     * which calls with nothing boxed. Null for a lambda type.\n" +
            "     */\n" +
            "    val primitive: PrimitiveLambda? = null,\n" +
            "    /**\n" +
            "     * For any other `fun interface` parameter (a generated Spec's closure type): makes the interface's object over the\n" +
            "     * lambda its method's types describe. Null for a lambda type.\n" +
            "     */\n" +
            "    val wrap: ((Any) -> Any)? = null,\n" +
            "    /**\n" +
            "     * Stage S7: for a non-primitive sync `fun interface` parameter, makes the interface's object calling\n" +
            "     * [BufferedFunction] directly over the thread's binary buffer with no `Any?` boxing and no `FunctionN` wrapper.\n" +
            "     */\n" +
            "    val buffered: ((BufferedFunction, Array<TypeConverter<Any>>, TypeConverter<Any>, Boolean) -> Any)? = null,\n",
        },
      ],
    },
  ],
  "api/src/main/kotlin/io/github/expo/modules/v2/types/TypeConverterRegistry.kt": [
    {
      replacements: [
        {
          from: "import io.github.expo.modules.v2.SharedObject\n",
          to:
            "import dev.improve.rexc.JsOption\n" +
            "import dev.improve.rexc.JsonValue\n" +
            "import dev.improve.rexc.OrderedMap\n" +
            "import io.github.expo.modules.v2.SharedObject\n",
        },
        {
          from: "import io.github.expo.modules.v2.converters.ListConverterFactory\n",
          to:
            "import io.github.expo.modules.v2.converters.JsOptionConverterFactory\n" +
            "import io.github.expo.modules.v2.converters.ListConverterFactory\n",
        },
        {
          from: "import io.github.expo.modules.v2.converters.MapConverterFactory\n",
          to:
            "import io.github.expo.modules.v2.converters.MapConverterFactory\n" +
            "import io.github.expo.modules.v2.converters.OrderedMapConverterFactory\n",
        },
        {
          from: "import io.github.expo.modules.v2.converters.jsValueConverter\n",
          to:
            "import io.github.expo.modules.v2.converters.jsValueConverter\n" +
            "import io.github.expo.modules.v2.converters.jsonValueConverter\n",
        },
      ],
    },
    {
      kind: "object_declaration",
      startsWith: "object TypeConverterRegistry {",
      replacements: [
        {
          from: "      put(JavaScriptObject::class.java, leaf(jsObjectConverter(false), jsObjectConverter(true)))\n",
          to:
            "      put(JavaScriptObject::class.java, leaf(jsObjectConverter(false), jsObjectConverter(true)))\n" +
            "      put(JsonValue::class.java, leaf(jsonValueConverter(false), jsonValueConverter(true)))\n",
        },
        {
          from: "    List::class.java.isAssignableFrom(jClass) -> ListConverterFactory\n",
          to:
            "    JsOption::class.java.isAssignableFrom(jClass) -> JsOptionConverterFactory\n" +
            "    OrderedMap::class.java.isAssignableFrom(jClass) -> OrderedMapConverterFactory\n" +
            "    List::class.java.isAssignableFrom(jClass) -> ListConverterFactory\n",
        },
      ],
    },
  ],
  "api/src/test/kotlin/io/github/expo/modules/v2/modules/GeneratedModuleTest.kt": [
    {
      kind: "function_declaration",
      includes: "fun `a String rides the buffer in both nullabilities`()",
      replacements: [
        {
          from:
            "        intArrayOf(CppType.STRING.code or buffered),\n" +
            "        intArrayOf(CppType.STRING.code or nullable or buffered),\n",
          to:
            "        intArrayOf(CppType.STRING.code),\n" +
            "        intArrayOf(CppType.STRING.code or nullable),\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      includes: "fun `a property exports its accessors, and a var exports both`()",
      replacements: [
        {
          from:
            "    assertEquals(CppType.STRING.code or buffered, requireNotNull(label.setterType).codes.single())\n" +
            '    assertEquals("getLabel__trampoline\\$ExpoModulesV2", label.getterName)\n' +
            '    assertEquals("setLabel__trampoline\\$ExpoModulesV2", label.setterName)\n',
          to:
            "    assertEquals(CppType.STRING.code, requireNotNull(label.setterType).codes.single())\n" +
            '    assertEquals("getLabel", label.getterName)\n' +
            '    assertEquals("setLabel", label.setterName)\n',
        },
      ],
    },
  ],
};
