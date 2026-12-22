/**
 * Rexc's edits to :compiler-plugin: Rexc's Spec members, `@RS` functions, union and buffer rules and typegen, with Rexc's own
 * sources, test fixtures and test data (`packages/dev/improve/rexc/android/compiler-plugin`) added to the module.
 */
import type { AnchoredEdits } from "@-/dev.improve.rexc.configs.patching.anchored-edits";

export const COMPILER_PLUGIN_EDITS: AnchoredEdits = {
  "compiler-plugin/box-support/io/github/expo/modules/v2/boxsupport/Exports.kt": [
    {
      replacements: [
        {
          from:
            "  check(module.javaClass.simpleName, builder, ExportsSpec().apply(expected))\n" +
            "}\n" +
            "\n",
          to:
            "  check(module.javaClass.simpleName, builder, ExportsSpec().apply(expected))\n" +
            "}\n" +
            "\n" +
            "/** The descriptors of the arguments [module]'s generated definition declares for its function [jsName]. */\n" +
            "fun argumentDescriptors(module: Module, jsName: String): List<TypeDescriptor> {\n" +
            "  val builder = ModuleBuilder().also { module.`define$ExpoModulesV2`(it) }\n" +
            "  return builder.functions.single { it.jsName == jsName }.argTypes.map { it.descriptor }\n" +
            "}\n" +
            "\n",
        },
        {
          from: 'private const val CONSTRUCTOR = "__construct$GENERATED_SUFFIX"\n',
          to:
            'private const val CONSTRUCTOR = "__construct$GENERATED_SUFFIX"\n' +
            "\n" +
            "/** Rexc: the exports of [module] that only Rust calls or hears (`@RS`), which JavaScript's registry leaves out. */\n" +
            "fun rsExports(module: Module): Set<String> =\n" +
            "  ModuleBuilder().also { module.`define$ExpoModulesV2`(it) }.rs.toSet()\n",
        },
      ],
    },
  ],
  "compiler-plugin/build.gradle.kts": [
    {
      replacements: [
        {
          from: 'val testDataDir: Directory = layout.projectDirectory.dir("testData")\n',
          to:
            'val testDataDir: Directory = layout.projectDirectory.dir("testData")\n' +
            "// Rexc: its sources, test fixtures and test data for this module are in the Rexc checkout around this copy (`packages/dev/improve/rexc/android/compiler-plugin`).\n" +
            'val rexcDir: Directory = layout.settingsDirectory.dir("packages/dev/improve/rexc/android/compiler-plugin")\n' +
            'val rexcTestDataDir: Directory = rexcDir.dir("testData")\n' +
            "// Typegen's tests read the same on every Kotlin release, so they keep one directory, outside the tiers.\n" +
            'val typegenTestDataDir: Directory = rexcDir.dir("typegenTestData")\n',
        },
      ],
    },
    {
      kind: "call_expression",
      startsWith: "sourceSets {",
      replacements: [
        {
          from: '    java.setSrcDirs(listOf("src"))\n',
          to: '    java.setSrcDirs(listOf("src", rexcDir.dir("src")))\n',
        },
        {
          from: '    java.setSrcDirs(listOf("test-fixtures"))\n',
          to: '    java.setSrcDirs(listOf("test-fixtures", rexcDir.dir("test-fixtures")))\n',
        },
        {
          from: "    resources.setSrcDirs(listOf(testDataDir))\n",
          to: "    resources.setSrcDirs(listOf(testDataDir, rexcTestDataDir))\n",
        },
      ],
    },
    {
      kind: "property_declaration",
      startsWith: "val generateTests by tasks.registering(JavaExec::class) {",
      replacements: [
        {
          from: "    .withPathSensitivity(PathSensitivity.RELATIVE)\n",
          to:
            "    .withPathSensitivity(PathSensitivity.RELATIVE)\n" +
            "  inputs.dir(typegenTestDataDir)\n" +
            '    .withPropertyName("typegenTestData")\n' +
            "    .withPathSensitivity(PathSensitivity.RELATIVE)\n" +
            "  inputs.dir(rexcTestDataDir)\n" +
            '    .withPropertyName("rexcTestData")\n' +
            "    .withPathSensitivity(PathSensitivity.RELATIVE)\n",
        },
        {
          from: "      testDataDir.asFile.absolutePath,\n",
          to:
            "      testDataDir.asFile.absolutePath,\n" +
            "      typegenTestDataDir.asFile.absolutePath,\n" +
            "      rexcTestDataDir.asFile.absolutePath,\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ExpoModulesV2CommandLineProcessor.kt": [
    {
      kind: "object_declaration",
      startsWith: "object ExpoModulesV2ConfigurationKeys {",
      replacements: [
        {
          from: '  val PACKAGE_NAME = CompilerConfigurationKey<String>("Expo Modules v2 package name")\n',
          to:
            '  val PACKAGE_NAME = CompilerConfigurationKey<String>("Expo Modules v2 package name")\n' +
            "  /**\n" +
            "   * Where to write the compilation's JavaScript surface for typegen, or absent to write none. See\n" +
            "   * `typegen/ExportedSurface.kt` for what the file holds.\n" +
            "   */\n" +
            '  val TYPEGEN_OUTPUT: CompilerConfigurationKey<String> = CompilerConfigurationKey.create("typegen output")\n',
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: '@Suppress("unused")',
      replacements: [
        {
          from: "    get() = listOf(PACKAGE_NAME_OPTION)\n",
          to: "    get() = listOf(PACKAGE_NAME_OPTION, TYPEGEN_OUTPUT_OPTION)\n",
        },
        {
          from: "      }\n" + "\n",
          to:
            "      }\n" +
            "\n" +
            "      TYPEGEN_OUTPUT_OPTION.optionName -> configuration.put(ExpoModulesV2ConfigurationKeys.TYPEGEN_OUTPUT, value)\n",
        },
        {
          from: "      allowMultipleOccurrences = false,\n" + "    )\n",
          to:
            "      allowMultipleOccurrences = false,\n" +
            "    )\n" +
            "\n" +
            "    val TYPEGEN_OUTPUT_OPTION = CliOption(\n" +
            '      optionName = "typegenOutput",\n' +
            '      valueDescription = "<path>",\n' +
            '      description = "Write the JavaScript surface of the compilation to this file, for typegen",\n' +
            "      required = false,\n" +
            "      allowMultipleOccurrences = false,\n" +
            "    )\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ExpoModulesV2ComponentRegistrar.kt": [
    {
      replacements: [
        {
          from: "import org.jetbrains.kotlin.config.CompilerConfiguration\n",
          to:
            "import org.jetbrains.kotlin.config.CompilerConfiguration\n" +
            "import org.jetbrains.kotlin.config.messageCollector\n",
        },
        {
          from: "import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrarAdapter\n",
          to:
            "import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrarAdapter\n" +
            "import java.io.File\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith:
        "override fun ExtensionStorage.registerExtensions(configuration: CompilerConfiguration) {",
      replacements: [
        {
          from: "    IrGenerationExtension.registerExtension(ExpoModulesV2IrGenerationExtension(hints, packageName, messages))\n",
          to:
            "    val typegenOutput = configuration.get(ExpoModulesV2ConfigurationKeys.TYPEGEN_OUTPUT)?.let(::File)\n" +
            "    IrGenerationExtension.registerExtension(ExpoModulesV2IrGenerationExtension(hints, packageName, messages, typegenOutput))\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/Identifiers.kt": [
    {
      kind: "object_declaration",
      startsWith: "private object Packages {",
      replacements: [
        {
          from: '    val API = FqName("io.github.expo.modules.v2")\n',
          to:
            '    val API = FqName("io.github.expo.modules.v2")\n' +
            "    /** Rexc: `@RexcModule` and `@Rexc`, read as `@ExpoModule` and `@JS` plus a Rust surface. */\n" +
            '    val REXC = FqName("dev.improve.rexc")\n',
        },
      ],
    },
    {
      kind: "object_declaration",
      startsWith: "object Classes {",
      replacements: [
        {
          from: '    val ExpoModuleAnnotation = classId(Packages.API, "ExpoModule")\n',
          to:
            '    val ExpoModuleAnnotation = classId(Packages.API, "ExpoModule")\n' +
            '    val RexcModuleAnnotation = classId(Packages.REXC, "RexcModule")\n' +
            '    val RexcAnnotation = classId(Packages.REXC, "Rexc")\n' +
            '    val RexcSpecAnnotation = classId(Packages.REXC, "RexcSpec")\n' +
            '    val RexcPinAnnotation = classId(Packages.REXC, "RexcPin")\n' +
            '    val RexcUnionAnnotation = classId(Packages.REXC, "RexcUnion")\n' +
            '    val RSAnnotation = classId(Packages.REXC, "RS")\n',
        },
        {
          from: '    val ExpoViewAnnotation = classId(Packages.API, "ExpoView")\n' + "\n",
          to:
            '    val ExpoViewAnnotation = classId(Packages.API, "ExpoView")\n' +
            "\n" +
            "    /** The marker of an enum that crosses to JavaScript. */\n" +
            '    val EnumerableInterface = classId(Packages.API, "Enumerable")\n' +
            "\n",
        },
      ],
    },
    {
      kind: "object_declaration",
      startsWith: "object FqNames {",
      replacements: [
        {
          from: "    val EXPO_MODULE_ANNOTATION: FqName = Classes.ExpoModuleAnnotation.asSingleFqName()\n",
          to:
            "    val EXPO_MODULE_ANNOTATION: FqName = Classes.ExpoModuleAnnotation.asSingleFqName()\n" +
            "    val REXC_MODULE_ANNOTATION: FqName = Classes.RexcModuleAnnotation.asSingleFqName()\n" +
            "    val REXC_ANNOTATION: FqName = Classes.RexcAnnotation.asSingleFqName()\n" +
            "    val REXC_SPEC_ANNOTATION: FqName = Classes.RexcSpecAnnotation.asSingleFqName()\n" +
            "    val REXC_PIN_ANNOTATION: FqName = Classes.RexcPinAnnotation.asSingleFqName()\n" +
            "    val REXC_UNION_ANNOTATION: FqName = Classes.RexcUnionAnnotation.asSingleFqName()\n" +
            "    val RS_ANNOTATION: FqName = Classes.RSAnnotation.asSingleFqName()\n",
        },
        {
          from: "    val TAG_ANNOTATION: FqName = Classes.TagAnnotation.asSingleFqName()\n",
          to:
            "    val TAG_ANNOTATION: FqName = Classes.TagAnnotation.asSingleFqName()\n" +
            "    val ENUMERABLE: FqName = Classes.EnumerableInterface.asSingleFqName()\n",
        },
      ],
    },
    {
      kind: "object_declaration",
      startsWith: "object Names {",
      replacements: [
        {
          from: "    val NAME_FUNCTION = Name.identifier(Literals.NAME_FUNCTION)\n",
          to:
            "    val NAME_FUNCTION = Name.identifier(Literals.NAME_FUNCTION)\n" +
            "    val REXC_FUNCTION = Name.identifier(Literals.REXC_FUNCTION)\n",
        },
        {
          from: '    val ARG_VIEWS = Name.identifier("views")\n',
          to:
            '    val ARG_VIEWS = Name.identifier("views")\n' +
            '    val ARG_RS = Name.identifier("rs")\n' +
            '    val ARG_JS = Name.identifier("js")\n' +
            '    val ARG_FINGERPRINT = Name.identifier("fingerprint")\n' +
            '    val ARG_SHAPE = Name.identifier("shape")\n',
        },
      ],
    },
    {
      kind: "object_declaration",
      startsWith: "object Literals {",
      replacements: [
        {
          from: '    const val NAME_FUNCTION = "name\\$ExpoModulesV2"\n',
          to:
            '    const val NAME_FUNCTION = "name\\$ExpoModulesV2"\n' +
            '    const val REXC_FUNCTION = "rexc\\$ExpoModulesV2"\n',
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/fir/ExpoModulePredicates.kt": [
    {
      kind: "property_declaration",
      startsWith: "val predicate: LookupPredicate = LookupPredicate.create {",
      replacements: [
        {
          from: "    annotated(Identifiers.FqNames.EXPO_MODULE_ANNOTATION)\n",
          to: "    annotated(Identifiers.FqNames.EXPO_MODULE_ANNOTATION, Identifiers.FqNames.REXC_MODULE_ANNOTATION)\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/fir/ExpoModulesV2FirRegistrar.kt": [
    {
      kind: "function_declaration",
      startsWith: "override fun ExtensionRegistrarContext.configurePlugin() {",
      replacements: [
        {
          from: "    +::BufferModeCheckers\n",
          to:
            "    +::BufferModeCheckers\n" + "    +::RexcCheckers\n" + "    +::RexcUnionCheckers\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/fir/FunctionTypeShapes.kt": [
    {
      replacements: [
        {
          from: "import io.github.expo.modules.v2.compiler.Identifiers\n",
          to:
            "import io.github.expo.modules.v2.compiler.Identifiers\n" +
            "import org.jetbrains.kotlin.descriptors.ClassKind\n" +
            "import org.jetbrains.kotlin.descriptors.Modality\n",
        },
        {
          from: "import org.jetbrains.kotlin.fir.FirSession\n",
          to:
            "import org.jetbrains.kotlin.fir.FirSession\n" +
            "import org.jetbrains.kotlin.fir.resolve.toRegularClassSymbol\n" +
            "import org.jetbrains.kotlin.fir.symbols.impl.FirNamedFunctionSymbol\n",
        },
        {
          from:
            "import org.jetbrains.kotlin.fir.types.coneType\n" +
            "import org.jetbrains.kotlin.fir.types.isMarkedNullable\n",
          to: "import org.jetbrains.kotlin.fir.types.coneType\n",
        },
        {
          from: "import org.jetbrains.kotlin.fir.types.isExtensionFunctionType\n",
          to:
            "import org.jetbrains.kotlin.fir.types.isExtensionFunctionType\n" +
            "import org.jetbrains.kotlin.fir.types.isMarkedNullable\n",
        },
        {
          from: "  return null\n" + "}\n" + "\n",
          to:
            "  return null\n" +
            "}\n" +
            "\n" +
            "/**\n" +
            " * What is wrong with a `fun interface` parameter, if anything. One crosses as the lambda type of its method (REXC.md\n" +
            " * 5.5: a generated Spec's closure types are these), `suspend` or not; one whose method takes and returns only non-null\n" +
            " * `Int`, `Long`, `Float`, `Double` and `Boolean` (or returns `Unit`) calls with nothing boxed (the IR's\n" +
            " * `primitiveSam`).\n" +
            " */\n" +
            "private fun funInterfaceShape(type: ConeKotlinType, session: FirSession): String? {\n" +
            "  val symbol = type.toRegularClassSymbol(session) ?: return null\n" +
            "  if (symbol.classKind != ClassKind.INTERFACE || !symbol.resolvedStatus.isFun) return null\n" +
            "  val method = symbol.declarationSymbols.filterIsInstance<FirNamedFunctionSymbol>().singleOrNull { it.resolvedStatus.modality == Modality.ABSTRACT }\n" +
            "    ?: return null\n" +
            "  val types = method.valueParameterSymbols.map { it.resolvedReturnType } + method.resolvedReturnType\n" +
            "  return when {\n" +
            "    symbol.typeParameterSymbols.isNotEmpty() || method.typeParameterSymbols.isNotEmpty() ->\n" +
            '      "take a generic fun interface - a closure names its types"\n' +
            '    method.receiverParameterSymbol != null -> "take a fun interface whose method has a receiver - a closure passes its arguments by position"\n' +
            "    method.valueParameterSymbols.size > Identifiers.MAX_ARGUMENTS ->\n" +
            '      "take a fun interface whose method has more than ${Identifiers.MAX_ARGUMENTS} parameters - pass a @Record " +\n' +
            '        "that holds them instead"\n' +
            '    types.any { it.containsLambdaType() } -> "take a fun interface that takes or returns a function type"\n' +
            "    method.valueParameterSymbols.any { it.resolvedReturnType.classId == Identifiers.Classes.Promise } ->\n" +
            '      "take a fun interface with a `Promise` parameter - JavaScript cannot receive one"\n' +
            "    else -> null\n" +
            "  }\n" +
            "}\n" +
            "\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith:
        "internal fun functionTypeShape(declaration: FirFunction, session: FirSession): String? {",
      replacements: [
        {
          from: "    val type = parameter.returnTypeRef.coneType\n",
          to:
            "    val type = parameter.returnTypeRef.coneType\n" +
            "    funInterfaceShape(type, session)?.let { return it }\n",
        },
        {
          from: '        "take a function type with more than ${Identifiers.MAX_ARGUMENTS} parameters"\n',
          to:
            '        "take a function type with more than ${Identifiers.MAX_ARGUMENTS} parameters - pass a @Record that " +\n' +
            '          "holds them instead"\n',
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/fir/JSCheckers.kt": [
    {
      replacements: [
        {
          from: "  getAnnotationByClassId(Identifiers.Classes.JSAnnotation, session)\n",
          to:
            "  getAnnotationByClassId(Identifiers.Classes.JSAnnotation, session)\n" +
            "    ?: getAnnotationByClassId(Identifiers.Classes.RexcAnnotation, session)\n",
        },
        {
          from: "  getAnnotationByClassId(Identifiers.Classes.ExpoModuleAnnotation, session)\n",
          to:
            "  getAnnotationByClassId(Identifiers.Classes.ExpoModuleAnnotation, session)\n" +
            "    ?: getAnnotationByClassId(Identifiers.Classes.RexcModuleAnnotation, session)\n" +
            "\n" +
            "/** Rexc: `@RexcSpec`, which marks a generated Spec, the one place Rust-callable members are declared. */\n" +
            "internal fun FirBasedSymbol<*>.rexcSpecAnnotation(session: FirSession): FirAnnotation? =\n" +
            "  getAnnotationByClassId(Identifiers.Classes.RexcSpecAnnotation, session)\n",
        },
      ],
    },
    {
      kind: "property_declaration",
      startsWith: "val shape = when {",
      replacements: [
        {
          from: '            "${parameters.size})"\n',
          to: '            "${parameters.size}) - pass a @Record that holds them instead"\n',
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith:
        "internal fun FirDeclaration.exportContainer(session: FirSession): FirRegularClassSymbol? {",
      replacements: [
        {
          from: "    it.expoModuleAnnotation(session) != null || it.sharedObjectAnnotation(session) != null\n",
          to:
            "    it.expoModuleAnnotation(session) != null || it.sharedObjectAnnotation(session) != null ||\n" +
            "      it.rexcSpecAnnotation(session) != null\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/fir/JSPredicates.kt": [
    {
      kind: "property_declaration",
      startsWith: "val predicate: DeclarationPredicate = DeclarationPredicate.create {",
      replacements: [
        {
          from: "    annotated(Identifiers.FqNames.JS_ANNOTATION)\n",
          to: "    annotated(Identifiers.FqNames.JS_ANNOTATION, Identifiers.FqNames.REXC_ANNOTATION)\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/fir/UnionCheckers.kt": [
    {
      kind: "object_declaration",
      startsWith: "private object UnionClassChecker : ExpoDeclarationChecker<FirRegularClass>() {",
      replacements: [
        {
          from:
            "        reporter.reportOn(declaration.source, UnionDiagnostics.UNION_WITHOUT_VARIANTS, context)\n" +
            "        return\n" +
            "      }\n" +
            "\n",
          to:
            "        reporter.reportOn(declaration.source, UnionDiagnostics.UNION_WITHOUT_VARIANTS, context)\n" +
            "        return\n" +
            "      }\n" +
            "\n" +
            "      // Rexc: Rust names the case of a `@RexcUnion` by index, so no case hides behind another.\n" +
            "      if (declaration.symbol.isRexcUnion(session)) {\n" +
            "        return\n" +
            "      }\n" +
            "\n",
        },
      ],
    },
    {
      kind: "object_declaration",
      startsWith:
        "private object UnionVariantChecker : ExpoDeclarationChecker<FirRegularClass>() {",
      replacements: [
        {
          from: "      declaration.symbol.unionSupertype(session) ?: return\n",
          to: "      val union = declaration.symbol.unionSupertype(session) ?: return\n",
        },
        {
          from: "      if (shape.nullableValue) {\n",
          to:
            "      // Rexc: a `@RexcUnion` case may carry a nullable value: Rust names the case, so null picks no other.\n" +
            "      if (shape.nullableValue && !union.isRexcUnion(session)) {\n",
        },
        {
          from:
            "        reporter.reportOn(declaration.source, UnionDiagnostics.UNION_VARIANT_WITH_NULLABLE_VALUE, context)\n" +
            "      }\n",
          to:
            "        reporter.reportOn(declaration.source, UnionDiagnostics.UNION_VARIANT_WITH_NULLABLE_VALUE, context)\n" +
            "      }\n" +
            "      // Rexc: a `@RexcUnion` case may hold another union (an `@Union` or a `@RexcUnion`): Rust names both cases.\n" +
            "      if (shape.nestedUnion && !union.isRexcUnion(session)) {\n" +
            "        reporter.reportOn(\n" +
            "          declaration.source,\n" +
            "          UnionDiagnostics.UNION_UNSUPPORTED_VARIANT,\n" +
            '          "a class holding another @Union - make its variants variants of this union, or make this union a " +\n' +
            '            "@RexcUnion, which Kotlin and Rust pass and JavaScript doesn\'t",\n' +
            "          context,\n" +
            "        )\n" +
            "      }\n",
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: "private class VariantShape(",
      replacements: [
        {
          from: "  val nullableValue: Boolean = false,\n",
          to:
            "  val nullableValue: Boolean = false,\n" +
            "  /** Holds another union, which JavaScript can't pick inside this one: only a `@RexcUnion` may. */\n" +
            "  val nestedUnion: Boolean = false,\n",
        },
        {
          from: "  val isValid: Boolean get() = unsupported == null && !nullableValue && kind != null\n",
          to: "  val isValid: Boolean get() = unsupported == null && !nullableValue && !nestedUnion && kind != null\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith:
        "private fun variantShapeOf(symbol: FirRegularClassSymbol, session: FirSession): VariantShape {",
      replacements: [
        {
          from:
            "    return VariantShape(\n" +
            "      symbol,\n" +
            '      unsupported = "a class holding another @Union - make its variants variants of this union",\n' +
            "    )\n",
          to: "    return VariantShape(symbol, nestedUnion = true)\n",
        },
        {
          from: "    valueClassId = valueType.classId,\n",
          to:
            "    valueClassId = valueType.classId,\n" +
            "    // A case wrapping a record takes the objects that record takes, as the record itself does: native\n" +
            "    // code checks the same required fields before it offers an object to the case.\n" +
            "    requiredFields = if (kind == JsKind.OBJECT && valueClass != null && valueClass.isRecord(session)) {\n" +
            "      requiredFieldsOf(valueClass)\n" +
            "    } else {\n" +
            "      emptySet()\n" +
            "    },\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/fir/UnionPredicates.kt": [
    {
      replacements: [
        {
          from: "import org.jetbrains.kotlin.fir.extensions.predicateBasedProvider\n",
          to:
            "import org.jetbrains.kotlin.fir.extensions.predicateBasedProvider\n" +
            "import org.jetbrains.kotlin.fir.declarations.getAnnotationByClassId\n",
        },
        {
          from: "  session.predicateBasedProvider.matches(session.unionPredicates.predicate, this)\n",
          to:
            "  session.predicateBasedProvider.matches(session.unionPredicates.predicate, this)\n" +
            "\n" +
            "/** Rexc: whether [this] is a `@RexcUnion`, a union Rust passes by index and JavaScript never decodes. */\n" +
            "fun FirClassSymbol<*>.isRexcUnion(session: FirSession): Boolean =\n" +
            "  getAnnotationByClassId(Identifiers.Classes.RexcUnionAnnotation, session) != null\n",
        },
      ],
    },
    {
      kind: "property_declaration",
      startsWith: "val predicate: DeclarationPredicate = DeclarationPredicate.create {",
      replacements: [
        {
          from: "    annotated(Identifiers.FqNames.UNION_ANNOTATION)\n",
          to:
            "    // Rexc: a `@RexcUnion` is a union too, with the same codec and without JavaScript's rules.\n" +
            "    annotated(Identifiers.FqNames.UNION_ANNOTATION, Identifiers.FqNames.REXC_UNION_ANNOTATION)\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/DescriptorFields.kt": [
    {
      replacements: [
        {
          from: "import org.jetbrains.kotlin.ir.util.render\n",
          to:
            "import org.jetbrains.kotlin.ir.util.render\n" +
            "import org.jetbrains.kotlin.ir.util.patchDeclarationParents\n",
        },
      ],
    },
    {
      kind: "property_declaration",
      startsWith: "val field = context",
      replacements: [
        {
          from: "        initializer = context.irFactory.createSyntheticExpressionBody(descriptor)\n",
          to:
            "        initializer = context.irFactory.createSyntheticExpressionBody(descriptor)\n" +
            "        // A primitive `fun interface`'s descriptor holds lambdas (TypeDescriptorPoet.primitiveLambda): this field owns them.\n" +
            "        initializer?.patchDeclarationParents(this)\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/ExpoModuleIrTransformer.kt": [
    {
      kind: "class_declaration",
      startsWith: "internal class ExpoModuleIrTransformer(",
      replacements: [
        {
          from: "  poet: TypeDescriptorPoet,\n",
          to: "  poet: TypeDescriptorPoet,\n" + "  private val rexc: RexcSurface,\n",
        },
        {
          from: "    declaration.acceptChildrenVoid(this)\n" + "\n",
          to:
            "    declaration.acceptChildrenVoid(this)\n" +
            "\n" +
            "    // Rexc: a generated Spec owns its events. They are bound here, in the Spec's own initializers, so the\n" +
            "    // implementing class only emits them; everything else of the Spec is bound on the implementing class.\n" +
            "    if (declaration.hasAnnotation(Identifiers.FqNames.REXC_SPEC_ANNOTATION)) {\n" +
            "      events.bind(declaration, members.specEvents(declaration))\n" +
            "      return\n" +
            "    }\n" +
            "\n",
        },
        {
          from: "    val annotation = declaration.getAnnotation(Identifiers.FqNames.EXPO_MODULE_ANNOTATION)\n",
          to:
            "    val annotation = declaration.getAnnotation(Identifiers.FqNames.EXPO_MODULE_ANNOTATION)\n" +
            "      ?: declaration.getAnnotation(Identifiers.FqNames.REXC_MODULE_ANNOTATION)\n",
        },
        {
          from:
            "    events.bind(declaration, exported.filterIsInstance<ExportedEvent>())\n" +
            "    val jsName = jsNameOf(declaration, annotation)\n",
          to:
            "    events.bind(declaration, exported.filterIsInstance<ExportedEvent>().filter { it.property.parent == declaration })\n" +
            "    val jsName = declaration.moduleJsName()\n",
        },
        {
          from: "      }\n" + "    }\n" + "\n",
          to:
            "      }\n" +
            "    }\n" +
            "\n" +
            "    // Rexc: the member table of what the Spec declares, read by the runtime in place of annotations and reflection.\n" +
            "    if (declaration.hasAnnotation(Identifiers.FqNames.REXC_MODULE_ANNOTATION)) {\n" +
            "      val entries = rexc.describe(declaration, jsName, exported)\n" +
            "      symbols.functions.rexcMembers?.let { rexcMembers ->\n" +
            "        definition.fillName(\n" +
            "          function = inheritedOverride(declaration, Identifiers.Names.REXC_FUNCTION, rexcMembers),\n" +
            "          owner = declaration,\n" +
            '          jsName = entries.joinToString("\\n") { it.line() },\n' +
            "        )\n" +
            "      }\n" +
            "    }\n" +
            "\n",
        },
        {
          from:
            "  }\n" +
            "\n" +
            "  private fun jsNameOf(moduleClass: IrClass, annotation: IrConstructorCall): String =\n" +
            "    annotation.stringArgument(Identifiers.Names.ARG_NAME)\n" +
            "      ?.takeIf { it.isNotEmpty() }\n" +
            "      ?: moduleClass.name.asString()\n" +
            "\n",
          to: "  }\n" + "\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/ExpoModulesV2IrGenerationExtension.kt":
    [
      {
        replacements: [
          {
            from: "package io.github.expo.modules.v2.compiler.ir\n" + "\n",
            to:
              "package io.github.expo.modules.v2.compiler.ir\n" +
              "\n" +
              "import io.github.expo.modules.v2.compiler.typegen.Typegen\n",
          },
          {
            from: "import org.jetbrains.kotlin.backend.common.extensions.IrPluginContext\n",
            to:
              "import org.jetbrains.kotlin.backend.common.extensions.IrPluginContext\n" +
              "import org.jetbrains.kotlin.cli.common.messages.CompilerMessageSeverity\n",
          },
          {
            from: "import org.jetbrains.kotlin.ir.visitors.transformChildrenVoid\n",
            to:
              "import org.jetbrains.kotlin.ir.visitors.transformChildrenVoid\n" +
              "import java.io.File\n",
          },
        ],
      },
      {
        kind: "class_declaration",
        startsWith: "class ExpoModulesV2IrGenerationExtension(",
        replacements: [
          {
            from: "  private val messages: MessageCollector = MessageCollector.NONE,\n",
            to:
              "  private val messages: MessageCollector = MessageCollector.NONE,\n" +
              "  /** Where to write the surface for typegen, or null to write none. */\n" +
              "  private val typegenOutput: File? = null,\n",
          },
          {
            from: "    val symbols = SymbolFinder(pluginContext)\n",
            to:
              "    val symbols = SymbolFinder(pluginContext)\n" +
              "\n" +
              "    // First, while the IR is still what the user wrote: the transformers below add to it.\n" +
              "    typegenOutput?.let { Typegen.write(moduleFragment, pluginContext, symbols, it, messages) }\n" +
              "\n",
          },
          {
            from: "    val poet = TypeDescriptorPoet(pluginContext, symbols, moduleFragment)\n",
            to:
              "    val poet = TypeDescriptorPoet(pluginContext, symbols, moduleFragment)\n" +
              "    val rexc = RexcSurface { message -> messages.report(CompilerMessageSeverity.ERROR, message) }\n",
          },
          {
            from: "      ExpoModuleIrTransformer(symbols, pluginContext, poet),\n",
            to: "      ExpoModuleIrTransformer(symbols, pluginContext, poet, rexc),\n",
          },
        ],
      },
    ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/ExportedMembers.kt": [
    {
      replacements: [
        {
          from: "import org.jetbrains.kotlin.ir.declarations.IrDeclarationOrigin\n",
          to:
            "import org.jetbrains.kotlin.ir.declarations.IrDeclarationOrigin\n" +
            "import org.jetbrains.kotlin.ir.declarations.IrOverridableDeclaration\n",
        },
        {
          from: "import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction\n",
          to:
            "import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction\n" +
            "import org.jetbrains.kotlin.ir.expressions.IrConst\n",
        },
        {
          from: "  val needsTrampoline: Boolean\n",
          to:
            "  val needsTrampoline: Boolean\n" +
            "\n" +
            "  /** Rexc: `@RS` (or an `rs` Spec) - declared for Rust, left out of JavaScript's registry and types. */\n" +
            "  val isRs: Boolean\n" +
            "\n" +
            "  /** Rexc: declared by the module's generated Spec, so Rust binds it too. */\n" +
            "  val rexc: Boolean\n",
        },
        {
          from: "  }\n" + "}\n",
          to:
            "  }\n" +
            "}\n" +
            "\n" +
            "/** Rexc: the generated Spec (`@RexcSpec`) this class extends, or null. */\n" +
            "internal fun IrClass.rexcSpec(): IrClass? =\n" +
            "  superTypes.firstNotNullOfOrNull { type ->\n" +
            "    type.classOrNull?.owner?.takeIf { it.hasAnnotation(Identifiers.FqNames.REXC_SPEC_ANNOTATION) }\n" +
            "  }\n" +
            "\n" +
            "/** Rexc: whether this Spec is `@RexcSpec(rs = true)`: JavaScript sees none of the module's members. */\n" +
            "internal fun IrClass.isRsSpec(): Boolean =\n" +
            "  (getAnnotation(Identifiers.FqNames.REXC_SPEC_ANNOTATION)?.argumentByName(Identifiers.Names.ARG_RS) as? IrConst)\n" +
            "    ?.value == true\n" +
            "\n" +
            "/**\n" +
            " * The name a module is registered and reached by: its Spec's for a Rexc module, else `@ExpoModule(name)`, else the\n" +
            " * class's own name.\n" +
            " */\n" +
            "internal fun IrClass.moduleJsName(): String =\n" +
            "  rexcSpec()?.getAnnotation(Identifiers.FqNames.REXC_SPEC_ANNOTATION).stringArgument(Identifiers.Names.ARG_NAME)\n" +
            "    ?: getAnnotation(Identifiers.FqNames.EXPO_MODULE_ANNOTATION).stringArgument(Identifiers.Names.ARG_NAME)?.takeIf { it.isNotEmpty() }\n" +
            "    ?: name.asString()\n",
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: "internal class ExportedFunction(",
      replacements: [
        {
          from: "  override val jsName: String,\n",
          to:
            "  override val jsName: String,\n" +
            "  /** What the bridge calls: the member itself, or for a Spec member the implementing class's override. */\n",
        },
        {
          from: "  val returnsPromise: Boolean,\n",
          to:
            "  val returnsPromise: Boolean,\n" +
            "  /** Rexc: the Spec member [function] implements, which carries the declaration's annotations; null for `@JS`. */\n" +
            "  val spec: IrSimpleFunction? = null,\n" +
            "  override val isRs: Boolean = false,\n",
        },
        {
          from: "  var trampolineName: String? = null\n" + "\n",
          to:
            "  var trampolineName: String? = null\n" +
            "\n" +
            "  override val rexc: Boolean\n" +
            "    get() = spec != null\n" +
            "\n",
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: "internal class ExportedProperty(",
      replacements: [
        {
          from: "  override val jsName: String,\n",
          to:
            "  override val jsName: String,\n" +
            "  /** What the bridge calls: the property itself, or for a Spec member the implementing class's override. */\n",
        },
        {
          from: "  val isConstant: Boolean = false,\n",
          to:
            "  val isConstant: Boolean = false,\n" +
            "  /** Rexc: the Spec property [property] implements; null for `@JS`. */\n" +
            "  val spec: IrProperty? = null,\n" +
            "  override val isRs: Boolean = false,\n",
        },
        {
          from: "  var trampolineBase: String? = null\n" + "\n",
          to:
            "  var trampolineBase: String? = null\n" +
            "\n" +
            "  override val rexc: Boolean\n" +
            "    get() = spec != null\n" +
            "\n",
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: "internal class ExportedEvent(",
      replacements: [
        {
          from: "  override val jsName: String,\n",
          to:
            "  override val jsName: String,\n" +
            "  /** The `@Event` property: for a Rexc module, the Spec's, which binds it. */\n",
        },
        {
          from: "  val payload: ValuePlan,\n",
          to:
            "  val payload: ValuePlan,\n" +
            "  override val rexc: Boolean = false,\n" +
            "  override val isRs: Boolean = false,\n",
        },
        {
          from: ") : Exported {\n",
          to: ") : Exported {\n" + "\n",
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: "internal class ExportedMembers(private val policy: TransportPolicy) {",
      replacements: [
        {
          from: "  fun of(exportedClass: IrClass): List<Exported> {\n",
          to:
            "  /**\n" +
            "   * Everything [exportedClass] exports: for a Rexc module, first what its generated Spec declares (in the Spec's\n" +
            "   * order, which is the order its events are bound in), each bound to the override that implements it; then the\n" +
            "   * class's own `@JS` members and events.\n" +
            "   */\n" +
            "  fun of(exportedClass: IrClass): List<Exported> {\n",
        },
        {
          from: "  fun of(exportedClass: IrClass): List<Exported> {\n",
          to:
            "  fun of(exportedClass: IrClass): List<Exported> {\n" +
            "    val fromSpec = exportedClass.rexcSpec()?.let { spec -> specMembers(spec, exportedClass) }.orEmpty()\n" +
            "    return fromSpec + own(exportedClass)\n" +
            "  }\n" +
            "\n" +
            "  /** The events a generated Spec declares, which the Spec binds itself, as their owner. */\n" +
            "  fun specEvents(spec: IrClass): List<ExportedEvent> {\n" +
            "    val rsModule = spec.isRsSpec()\n" +
            "    return spec.declarations.filterIsInstance<IrProperty>().mapNotNull { declaration ->\n" +
            "      declaration.getAnnotation(Identifiers.FqNames.EVENT_ANNOTATION)?.let { annotation ->\n" +
            "        event(declaration, annotation, BufferChoice.AUTO, rexc = true, rsModule)\n" +
            "      }\n" +
            "    }\n" +
            "  }\n" +
            "\n" +
            "  private fun own(exportedClass: IrClass): List<Exported> {\n",
        },
        {
          from: "      .declarations\n",
          to:
            "      .declarations\n" +
            "      // What a class inherits (a Spec's events, among them) is described where it is declared.\n" +
            "      .filterNot { it is IrOverridableDeclaration<*> && it.isFakeOverride }\n",
        },
        {
          from: "      }\n" + "  }\n" + "\n",
          to:
            "      }\n" +
            "  }\n" +
            "\n" +
            "  /**\n" +
            "   * Rexc: the members [spec] declares, each resolved to the override in [implementation] that implements it. Kotlin\n" +
            "   * does not copy annotations onto overrides, so the Spec member carries the binding and the override is what is\n" +
            "   * called. A Spec carries no `@BufferMode`: transport is the declaration's (REXC.md 10.2).\n" +
            "   */\n" +
            "  private fun specMembers(spec: IrClass, implementation: IrClass): List<Exported> {\n" +
            "    val rsModule = spec.isRsSpec()\n" +
            "    return spec.declarations.mapNotNull { declaration ->\n" +
            "      when (declaration) {\n" +
            "        is IrSimpleFunction -> {\n" +
            "          if (declaration.correspondingPropertySymbol != null) {\n" +
            "            return@mapNotNull null\n" +
            "          }\n" +
            "          val isRs = declaration.hasAnnotation(Identifiers.FqNames.RS_ANNOTATION)\n" +
            "          val isRexc = declaration.hasAnnotation(Identifiers.FqNames.REXC_ANNOTATION)\n" +
            "          val isJs = declaration.hasAnnotation(Identifiers.FqNames.JS_ANNOTATION)\n" +
            "          if (!isRs && !isRexc && !isJs) {\n" +
            "            return@mapNotNull null\n" +
            "          }\n" +
            "          val override = implementation.overrideOf(declaration)\n" +
            "          if (isJs) {\n" +
            "            return@mapNotNull function(\n" +
            "              override, declaration, BufferChoice.AUTO,\n" +
            "              jsName = declaration.name.asString(),\n" +
            "              spec = null,\n" +
            "              isRs = false,\n" +
            "            )\n" +
            "          }\n" +
            "          function(\n" +
            "            override, declaration, BufferChoice.AUTO,\n" +
            "            jsName = declaration.name.asString(),\n" +
            "            spec = declaration,\n" +
            "            isRs = rsModule || isRs,\n" +
            "          )\n" +
            "        }\n" +
            "\n" +
            "        is IrProperty -> declaration.getAnnotation(Identifiers.FqNames.EVENT_ANNOTATION)?.let { annotation ->\n" +
            "          val isRs = declaration.hasAnnotation(Identifiers.FqNames.RS_ANNOTATION)\n" +
            "          val isJs = declaration.hasAnnotation(Identifiers.FqNames.JS_ANNOTATION)\n" +
            "          event(\n" +
            "            declaration, annotation, BufferChoice.AUTO,\n" +
            "            rexc = !isJs,\n" +
            "            rsModule = rsModule || isRs,\n" +
            "          )\n" +
            "        } ?: if (\n" +
            "          declaration.hasAnnotation(Identifiers.FqNames.REXC_ANNOTATION) ||\n" +
            "          declaration.hasAnnotation(Identifiers.FqNames.RS_ANNOTATION) ||\n" +
            "          declaration.hasAnnotation(Identifiers.FqNames.JS_ANNOTATION)\n" +
            "        ) {\n" +
            "          val isRs = declaration.hasAnnotation(Identifiers.FqNames.RS_ANNOTATION)\n" +
            "          val isJs = declaration.hasAnnotation(Identifiers.FqNames.JS_ANNOTATION)\n" +
            "          if (isJs) {\n" +
            "            return@mapNotNull property(\n" +
            "              implementation.declarations.filterIsInstance<IrProperty>()\n" +
            "                .firstOrNull { !it.isFakeOverride && declaration.symbol in it.overriddenSymbols }\n" +
            "                ?: declaration.takeIf { it.modality != Modality.ABSTRACT }\n" +
            '                ?: error("Rexc: ${implementation.kotlinFqName} does not override ${declaration.name} of its Spec"),\n' +
            "              declaration.name.asString(), BufferChoice.AUTO,\n" +
            "              isConstant = false,\n" +
            "              spec = null,\n" +
            "              isRs = false,\n" +
            "            )\n" +
            "          }\n" +
            "          val override = implementation.declarations.filterIsInstance<IrProperty>()\n" +
            "            .firstOrNull { !it.isFakeOverride && declaration.symbol in it.overriddenSymbols }\n" +
            "            ?: declaration.takeIf { it.modality != Modality.ABSTRACT }\n" +
            '            ?: error("Rexc: ${implementation.kotlinFqName} does not override ${declaration.name} of its Spec")\n' +
            "          property(\n" +
            "            override, declaration.name.asString(), BufferChoice.AUTO,\n" +
            "            isConstant = false,\n" +
            "            spec = declaration,\n" +
            "            isRs = rsModule || declaration.hasAnnotation(Identifiers.FqNames.RS_ANNOTATION),\n" +
            "          )\n" +
            "        } else {\n" +
            "          null\n" +
            "        }\n" +
            "\n" +
            "        else -> null\n" +
            "      }\n" +
            "    }\n" +
            "  }\n" +
            "\n" +
            "  /** The override of [member] in this class; [member] itself when the Spec gives it a body this class keeps. */\n" +
            "  private fun IrClass.overrideOf(member: IrSimpleFunction): IrSimpleFunction =\n" +
            "    declarations.filterIsInstance<IrSimpleFunction>().firstOrNull { !it.isFakeOverride && member.symbol in it.overriddenSymbols }\n" +
            "      ?: member.takeIf { it.modality != Modality.ABSTRACT }\n" +
            '      ?: error("Rexc: ${kotlinFqName} does not override ${member.name} of its Spec")\n' +
            "\n",
        },
        {
          from:
            "    function: IrSimpleFunction,\n" +
            "    annotation: IrConstructorCall,\n" +
            "    classChoice: BufferChoice,\n",
          to:
            "    function: IrSimpleFunction,\n" +
            "    annotation: IrConstructorCall,\n" +
            "    classChoice: BufferChoice,\n" +
            "  ): ExportedFunction =\n" +
            "    function(\n" +
            "      function, function, classChoice,\n" +
            "      jsName = annotation.stringArgument(Identifiers.Names.ARG_NAME)?.takeIf { it.isNotEmpty() } ?: function.name.asString(),\n" +
            "    )\n" +
            "\n" +
            "  /** [target] is what the bridge calls; [declared] carries the annotations and the types (the same declaration, or the Spec member [target] overrides). */\n" +
            "  private fun function(\n" +
            "    target: IrSimpleFunction,\n" +
            "    declared: IrSimpleFunction,\n" +
            "    classChoice: BufferChoice,\n" +
            "    jsName: String,\n" +
            "    spec: IrSimpleFunction? = null,\n" +
            "    isRs: Boolean = false,\n",
        },
        {
          from: "  ): ExportedFunction {\n",
          to: "  ): ExportedFunction {\n" + "    val function = declared\n",
        },
        {
          from:
            "      jsName = annotation\n" +
            "        .stringArgument(Identifiers.Names.ARG_NAME)\n" +
            "        ?.takeIf { it.isNotEmpty() }\n" +
            "        ?: function.name.asString(),\n" +
            "      function = function,\n",
          to: "      jsName = jsName,\n" + "      function = target,\n",
        },
        {
          from: "      returnsPromise = promised != null,\n",
          to:
            "      returnsPromise = promised != null,\n" +
            "      spec = spec,\n" +
            "      isRs = isRs || (spec == null && function.hasAnnotation(Identifiers.FqNames.RS_ANNOTATION)),\n",
        },
        {
          from:
            "  private fun event(\n" +
            "    property: IrProperty,\n" +
            "    annotation: IrConstructorCall,\n" +
            "    classChoice: BufferChoice,\n",
          to:
            "  private fun event(\n" +
            "    property: IrProperty,\n" +
            "    annotation: IrConstructorCall,\n" +
            "    classChoice: BufferChoice,\n" +
            "    rexc: Boolean = false,\n" +
            "    rsModule: Boolean = false,\n",
        },
        {
          from: "      payload = policy.plan(payloadType, choice, Crossing.RESULT),\n",
          to:
            "      payload = policy.plan(payloadType, choice, Crossing.RESULT),\n" +
            "      rexc = rexc,\n" +
            "      isRs = rsModule || property.hasAnnotation(Identifiers.FqNames.RS_ANNOTATION),\n",
        },
        {
          from:
            "  private fun property(\n" +
            "    property: IrProperty,\n" +
            "    annotation: IrConstructorCall,\n" +
            "    classChoice: BufferChoice,\n",
          to:
            "  private fun property(\n" +
            "    property: IrProperty,\n" +
            "    annotation: IrConstructorCall,\n" +
            "    classChoice: BufferChoice,\n" +
            "  ): ExportedProperty =\n" +
            "    property(\n" +
            "      property,\n" +
            "      annotation.stringArgument(Identifiers.Names.ARG_NAME)?.takeIf { it.isNotEmpty() } ?: property.name.asString(),\n" +
            "      classChoice,\n" +
            "      isConstant = property.hasAnnotation(Identifiers.FqNames.CONSTANT_ANNOTATION) || holdsFixedValue(property),\n" +
            "    )\n" +
            "\n" +
            "  private fun property(\n" +
            "    property: IrProperty,\n" +
            "    jsName: String,\n" +
            "    classChoice: BufferChoice,\n" +
            "    isConstant: Boolean,\n" +
            "    spec: IrProperty? = null,\n" +
            "    isRs: Boolean = false,\n",
        },
        {
          from:
            "      jsName = annotation\n" +
            "        .stringArgument(Identifiers.Names.ARG_NAME)\n" +
            "        ?.takeIf { it.isNotEmpty() }\n" +
            "        ?: property.name.asString(),\n",
          to: "      jsName = jsName,\n",
        },
        {
          from:
            "      isConstant = property.hasAnnotation(Identifiers.FqNames.CONSTANT_ANNOTATION) ||\n" +
            "        holdsFixedValue(property),\n",
          to:
            "      isConstant = isConstant,\n" +
            "      spec = spec,\n" +
            "      isRs = isRs || (spec == null && property.hasAnnotation(Identifiers.FqNames.RS_ANNOTATION)),\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/FunctionTypes.kt": [
    {
      replacements: [
        {
          from: "package io.github.expo.modules.v2.compiler.ir\n" + "\n",
          to:
            "package io.github.expo.modules.v2.compiler.ir\n" +
            "\n" +
            "import org.jetbrains.kotlin.descriptors.ClassKind\n" +
            "import org.jetbrains.kotlin.descriptors.Modality\n" +
            "import org.jetbrains.kotlin.ir.declarations.IrParameterKind\n" +
            "import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction\n" +
            "import org.jetbrains.kotlin.ir.types.IrSimpleType\n",
        },
        {
          from: "import org.jetbrains.kotlin.ir.types.IrType\n",
          to:
            "import org.jetbrains.kotlin.ir.types.IrType\n" +
            "import org.jetbrains.kotlin.ir.types.IrTypeProjection\n",
        },
        {
          from: "import org.jetbrains.kotlin.ir.types.classOrNull\n",
          to:
            "import org.jetbrains.kotlin.ir.types.classOrNull\n" +
            "import org.jetbrains.kotlin.ir.types.isMarkedNullable\n" +
            "import org.jetbrains.kotlin.ir.util.functions\n",
        },
      ],
    },
    {
      kind: "object_declaration",
      startsWith: "internal object FunctionTypes {",
      replacements: [
        {
          from: "    type.classOrNull?.owner?.kotlinFqName?.asString()?.let(::isSuspendFunction) == true\n",
          to:
            "    type.classOrNull?.owner?.kotlinFqName?.asString()?.let(::isSuspendFunction) == true\n" +
            "\n" +
            "  /** The JVM primitives a primitive `fun interface` takes and returns, by their shape letter. */\n" +
            "  private val PRIMITIVES = mapOf(\n" +
            "    \"kotlin.Int\" to 'I',\n" +
            "    \"kotlin.Long\" to 'J',\n" +
            "    \"kotlin.Float\" to 'F',\n" +
            "    \"kotlin.Double\" to 'D',\n" +
            "    \"kotlin.Boolean\" to 'Z',\n" +
            "  )\n" +
            "\n" +
            "  /** The most parameters a primitive `fun interface`'s method takes: a closure's limit. */\n" +
            "  private const val MAX_PRIMITIVE_PARAMETERS = 8\n" +
            "\n" +
            "  /**\n" +
            "   * A primitive `fun interface`: a non-generic Kotlin `fun interface` whose one method is not `suspend` and takes\n" +
            "   * at most 8 parameters, each a non-null `Int`, `Long`, `Float`, `Double` or `Boolean`, and returns one of those or\n" +
            "   * `Unit`. It crosses as a function (shape code `f`), with no boxing: its lambda calls a\n" +
            "   * `io.github.expo.modules.v2.converters.SlotFunction`.\n" +
            "   */\n" +
            "  class PrimitiveSam(\n" +
            "    val method: IrSimpleFunction,\n" +
            "    val parameters: List<IrType>,\n" +
            "    val returns: IrType,\n" +
            "    /** One letter per parameter, `>`, and the result's letter (`V` for `Unit`): `PrimitiveLambda.shape`. */\n" +
            "    val shape: String,\n" +
            "  )\n" +
            "\n" +
            "  /**\n" +
            "   * A closure `fun interface` (REXC.md 5.5, what a generated Spec's `Callbacks.kt` declares): a non-generic Kotlin\n" +
            "   * `fun interface` whose one method, `suspend` or not, takes at most 8 parameters and no receiver. It crosses as the\n" +
            "   * lambda type of its method does (shape code `f`): Rust's closure or JavaScript's function is the lambda, and\n" +
            "   * the interface's object calls it ([TypeDescriptorPoet]). A primitive one ([primitiveSam]) calls without boxing.\n" +
            "   */\n" +
            "  class Sam(val method: IrSimpleFunction, val parameters: List<IrType>, val returns: IrType, val isSuspend: Boolean)\n" +
            "\n" +
            "  fun sam(type: IrType): Sam? {\n" +
            "    // Nullable or not: the caller reads that from the type itself.\n" +
            "    if ((type as? IrSimpleType)?.arguments?.isNotEmpty() == true) return null\n" +
            "    val owner = type.classOrNull?.owner ?: return null\n" +
            "    if (owner.kind != ClassKind.INTERFACE || !owner.isFun || owner.typeParameters.isNotEmpty()) return null\n" +
            "    val method = owner.functions.singleOrNull { it.modality == Modality.ABSTRACT } ?: return null\n" +
            "    if (method.typeParameters.isNotEmpty()) return null\n" +
            "    if (method.parameters.any { it.kind == IrParameterKind.ExtensionReceiver || it.kind == IrParameterKind.Context }) {\n" +
            "      return null\n" +
            "    }\n" +
            "    val parameters = method.parameters.filter { it.kind == IrParameterKind.Regular }.map { it.type }\n" +
            "    if (parameters.size > MAX_PRIMITIVE_PARAMETERS) return null\n" +
            "    return Sam(method, parameters, method.returnType, method.isSuspend)\n" +
            "  }\n" +
            "\n" +
            "  fun primitiveSam(type: IrType): PrimitiveSam? {\n" +
            "    val sam = sam(type) ?: return null\n" +
            "    if (sam.isSuspend) return null\n" +
            "    val method = sam.method\n" +
            "    val parameters = sam.parameters\n" +
            "    val letters = parameters.map { letterOf(it) ?: return null }\n" +
            "    val returns = method.returnType\n" +
            '    val result = if (returns.classOrNull?.owner?.kotlinFqName?.asString() == "kotlin.Unit" && !returns.isMarkedNullable()) {\n' +
            "      'V'\n" +
            "    } else {\n" +
            "      letterOf(returns) ?: return null\n" +
            "    }\n" +
            '    return PrimitiveSam(method, parameters, returns, letters.joinToString("") + ">" + result)\n' +
            "  }\n" +
            "\n" +
            "  private fun letterOf(type: IrType): Char? =\n" +
            "    if (type.isMarkedNullable()) null else PRIMITIVES[type.classOrNull?.owner?.kotlinFqName?.asString()]\n" +
            "\n" +
            "  /** Whether [type] crosses as a function: a lambda type or a closure `fun interface`. */\n" +
            "  fun isFunctionLike(type: IrType): Boolean =\n" +
            "    type.classOrNull?.owner?.kotlinFqName?.asString()?.let(::isFunction) == true || sam(type) != null\n" +
            "\n" +
            "  /** Whether [type] is a suspend lambda type or a `fun interface` whose method is `suspend`. */\n" +
            "  fun isSuspendLike(type: IrType): Boolean = isSuspendFunction(type) || sam(type)?.isSuspend == true\n" +
            "\n" +
            "  /** A lambda type's parameters and result, or a closure `fun interface`'s, or null for any other type. */\n" +
            "  fun parametersAndResult(type: IrType): Pair<List<IrType>, IrType>? {\n" +
            "    sam(type)?.let { return it.parameters to it.returns }\n" +
            "    val fqName = type.classOrNull?.owner?.kotlinFqName?.asString() ?: return null\n" +
            "    if (!isFunction(fqName)) return null\n" +
            "    val arguments = (type as IrSimpleType).arguments.map { (it as IrTypeProjection).type }\n" +
            "    return arguments.dropLast(1) to arguments.last()\n" +
            "  }\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/IrBuilder.kt": [
    {
      replacements: [
        {
          from:
            "): IrExpression = buildCall(function, receiver, arguments, returnType, typeArguments)\n" +
            "\n",
          to:
            "): IrExpression = buildCall(function, receiver, arguments, returnType, typeArguments)\n" +
            "\n" +
            "/** A call of a top-level function. */\n" +
            "internal fun callTopLevel(\n" +
            "  function: IrSimpleFunctionSymbol,\n" +
            "  arguments: List<IrExpression> = emptyList(),\n" +
            "): IrExpression = buildCall(function, null, arguments, function.owner.returnType, emptyList())\n" +
            "\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/ModuleDefinitionPoet.kt": [
    {
      kind: "function_declaration",
      startsWith: "fun fill(",
      replacements: [
        {
          from: "      }\n",
          to:
            "      }\n" +
            "      // Rexc: declared for Rust to bind, kept from JavaScript's registry.\n" +
            "      if (export.isRs) {\n" +
            "        val markRs = checkNotNull(symbols.functions.builderRs) {\n" +
            '          "@RS needs a runtime whose ModuleBuilder has rs(jsName)"\n' +
            "        }\n" +
            "        body.statements += callOn(\n" +
            "          function = markRs,\n" +
            "          receiver = builder.get(),\n" +
            "          arguments = listOf(poet.string(export.jsName)),\n" +
            "          returnType = irBuiltIns.unitType,\n" +
            "        )\n" +
            "      }\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/ModuleDiscoveryIrTransformer.kt": [
    {
      kind: "function_declaration",
      startsWith: "override fun visitClass(declaration: IrClass) {",
      replacements: [
        {
          from: "        if (declaration.hasAnnotation(Identifiers.FqNames.EXPO_MODULE_ANNOTATION)) {\n",
          to: "        if (declaration.hasAnnotation(Identifiers.FqNames.EXPO_MODULE_ANNOTATION) || declaration.hasAnnotation(Identifiers.FqNames.REXC_MODULE_ANNOTATION)) {\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/SymbolFinder.kt": [
    {
      kind: "class_declaration",
      startsWith: "inner class Functions internal constructor() {",
      replacements: [
        {
          from:
            "      classes.module.functions.singleOrNull { it.owner.name == Identifiers.Names.NAME_FUNCTION }\n" +
            "    }\n" +
            "\n",
          to:
            "      classes.module.functions.singleOrNull { it.owner.name == Identifiers.Names.NAME_FUNCTION }\n" +
            "    }\n" +
            "\n" +
            "    /** Rexc: `Module.rexc$ExpoModulesV2(): String?`, the `@Rexc` member table of a `@RexcModule`. */\n" +
            "    val rexcMembers: IrSimpleFunctionSymbol? by lazy {\n" +
            "      classes.module.functions.singleOrNull { it.owner.name == Identifiers.Names.REXC_FUNCTION }\n" +
            "    }\n" +
            "\n",
        },
        {
          from:
            "      classes.moduleBuilder.functions.single { it.owner.name == Identifiers.Names.SHARED_CLASS }\n" +
            "    }\n" +
            "\n",
          to:
            "      classes.moduleBuilder.functions.single { it.owner.name == Identifiers.Names.SHARED_CLASS }\n" +
            "    }\n" +
            "\n" +
            "    /** Rexc: `ModuleBuilder.rs(jsName)`, or `null` on a runtime without it. */\n" +
            "    val builderRs: IrSimpleFunctionSymbol? by lazy {\n" +
            '      classes.moduleBuilder.functions.singleOrNull { it.owner.name.asString() == "rs" }\n' +
            "    }\n" +
            "\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/TransportPolicy.kt": [
    {
      kind: "class_declaration",
      startsWith: "internal enum class ValueKind {",
      replacements: [
        {
          from: "  FUNCTION,\n",
          to:
            "  FUNCTION,\n" +
            "\n" +
            "  /** Rexc: `JsOption<T>`, `OrderedMap<V>`, and `JsonValue` (buffered binary codec). */\n" +
            "  JS_OPTION,\n" +
            "  ORDERED_MAP,\n" +
            "  JSON_VALUE,\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith: "fun kindOf(type: IrType): ValueKind {",
      replacements: [
        {
          from: '      "kotlin.Pair", "kotlin.Triple" -> ValueKind.TUPLE\n',
          to:
            '      "kotlin.Pair", "kotlin.Triple" -> ValueKind.TUPLE\n' +
            '      "dev.improve.rexc.JsOption" -> ValueKind.JS_OPTION\n' +
            '      "dev.improve.rexc.OrderedMap" -> ValueKind.ORDERED_MAP\n' +
            '      "dev.improve.rexc.JsonValue" -> ValueKind.JSON_VALUE\n',
        },
        {
          from: "        if (FunctionTypes.isFunction(fqName)) {\n",
          to:
            "        // A lambda type, or a closure `fun interface` (FunctionTypes.sam), which crosses as one.\n" +
            "        if (FunctionTypes.isFunction(fqName) || FunctionTypes.sam(type) != null) {\n",
        },
        {
          from: "          owner?.hasAnnotation(Identifiers.Classes.UnionAnnotation) == true -> ValueKind.UNION\n",
          to: "          owner?.isUnionDeclaration() == true -> ValueKind.UNION\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith: "private fun isPassthrough(kind: ValueKind, type: IrType): Boolean =",
      replacements: [
        {
          from: "      ValueKind.FUNCTION,\n",
          to:
            "      ValueKind.FUNCTION,\n" +
            "      ValueKind.JS_OPTION, ValueKind.ORDERED_MAP, ValueKind.JSON_VALUE,\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith: "fun canBuffer(kind: ValueKind, type: IrType, allowDynamic: Boolean = false): Boolean =",
      replacements: [
        {
          from: "      ValueKind.ENUM,\n",
          to: "      ValueKind.ENUM, ValueKind.JSON_VALUE,\n",
        },
        {
          from: "      ValueKind.RECORD,\n",
          to: "      ValueKind.RECORD, ValueKind.JS_OPTION, ValueKind.ORDERED_MAP,\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith: "private fun prefersBuffer(kind: ValueKind, crossing: Crossing): Boolean =",
      replacements: [
        {
          from: "      ValueKind.STRING -> crossing != Crossing.RESULT\n",
          to: "      ValueKind.STRING -> false\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith: "private fun jniType(kind: ValueKind, type: IrType): IrType =",
      replacements: [
        {
          from: "      ValueKind.SHARED_OBJECT,\n",
          to:
            "      ValueKind.SHARED_OBJECT,\n" +
            "      ValueKind.JS_OPTION, ValueKind.ORDERED_MAP, ValueKind.JSON_VALUE,\n",
        },
        {
          from: "      ValueKind.FUNCTION -> symbols.classes.javaScriptFunction.owner.defaultType.makeNullable()\n",
          to:
            "      // An Object: a JavaScript function, or a ForeignFunction (Rexc: a Rust closure).\n" +
            "      ValueKind.FUNCTION -> irBuiltIns.anyType.makeNullable()\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith: "fun containsFunction(type: IrType): Boolean =",
      replacements: [
        {
          from: "    type.classOrNull?.owner?.kotlinFqName?.asString()?.let(FunctionTypes::isFunction) == true ||\n",
          to:
            "    type.classOrNull?.owner?.kotlinFqName?.asString()?.let(FunctionTypes::isFunction) == true ||\n" +
            "      FunctionTypes.sam(type) != null ||\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/TypeDescriptorPoet.kt": [
    {
      replacements: [
        {
          from: "import org.jetbrains.kotlin.ir.util.kotlinFqName\n",
          to:
            "import org.jetbrains.kotlin.ir.util.kotlinFqName\n" +
            "import org.jetbrains.kotlin.descriptors.Modality\n" +
            "import org.jetbrains.kotlin.ir.builders.declarations.addValueParameter\n" +
            "import org.jetbrains.kotlin.ir.builders.declarations.buildVariable\n" +
            "import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction\n" +
            "import org.jetbrains.kotlin.ir.expressions.IrStatementOrigin\n" +
            "import org.jetbrains.kotlin.ir.expressions.IrTypeOperator\n" +
            "import org.jetbrains.kotlin.ir.expressions.impl.IrCatchImpl\n" +
            "import org.jetbrains.kotlin.ir.expressions.impl.IrConstImpl\n" +
            "import org.jetbrains.kotlin.ir.types.makeNotNull\n" +
            "import org.jetbrains.kotlin.ir.types.makeNullable\n" +
            "import org.jetbrains.kotlin.ir.util.SYNTHETIC_OFFSET\n" +
            "import org.jetbrains.kotlin.ir.util.constructors\n" +
            "import org.jetbrains.kotlin.ir.util.deepCopyWithSymbols\n" +
            "import org.jetbrains.kotlin.name.CallableId\n" +
            "import org.jetbrains.kotlin.name.ClassId\n" +
            "import org.jetbrains.kotlin.name.SpecialNames\n",
        },
      ],
    },
    {
      kind: "class_declaration",
      startsWith: "class TypeDescriptorPoet(",
      replacements: [
        {
          from: "  context: IrPluginContext,\n",
          to: "  private val context: IrPluginContext,\n",
        },
        {
          from: "    functionDescriptor(type, isNullable, fqName)?.let { return it }\n" + "\n",
          to:
            "    functionDescriptor(type, isNullable, fqName)?.let { return it }\n" +
            "\n" +
            "    primitiveFunctionDescriptor(type, isNullable)?.let { return it }\n" +
            "\n" +
            "    samFunctionDescriptor(type, isNullable)?.let { return it }\n" +
            "\n",
        },
        {
          from: "        boolean(isNullable),\n",
          to:
            "        boolean(isNullable),\n" +
            "        IrSyntheticConstImpl.constNull(primitiveLambdaClass.owner.defaultType.makeNullable()),\n" +
            "        IrSyntheticConstImpl.constNull(irBuiltIns.functionN(1).typeWith(irBuiltIns.anyType, irBuiltIns.anyType).makeNullable()),\n" +
            "        IrSyntheticConstImpl.constNull(bufferedLambdaType().makeNullable()),\n",
        },
        {
          from: "      ),\n" + "    )\n" + "  }\n" + "\n",
          to:
            "      ),\n" +
            "    )\n" +
            "  }\n" +
            "\n" +
            "  // --- Primitive `fun interface`s ------------------------------------------------------------------\n" +
            "\n" +
            '  private val convertersPackage = FqName("io.github.expo.modules.v2.converters")\n' +
            "\n" +
            "  private val primitiveLambdaClass: IrClassSymbol by lazy {\n" +
            '    requireNotNull(context.referenceClass(ClassId(convertersPackage, Name.identifier("PrimitiveLambda")))) {\n' +
            '      "the runtime on the classpath has no PrimitiveLambda: it predates primitive fun interfaces"\n' +
            "    }\n" +
            "  }\n" +
            "\n" +
            "  private val slotFunctionClass: IrClassSymbol by lazy {\n" +
            '    requireNotNull(context.referenceClass(ClassId(convertersPackage, Name.identifier("SlotFunction"))))\n' +
            "  }\n" +
            "\n" +
            "  private val bufferedFunctionClass: IrClassSymbol by lazy {\n" +
            '    requireNotNull(context.referenceClass(ClassId(convertersPackage, Name.identifier("BufferedFunction"))))\n' +
            "  }\n" +
            "\n" +
            "  private val typeConverterClass: IrClassSymbol by lazy {\n" +
            '    requireNotNull(context.referenceClass(ClassId(convertersPackage, Name.identifier("TypeConverter"))))\n' +
            "  }\n" +
            "\n" +
            "  private val binaryBufferClass: IrClassSymbol by lazy {\n" +
            '    requireNotNull(context.referenceClass(ClassId(FqName("io.github.expo.kolibri.binary"), Name.identifier("BinaryBuffer"))))\n' +
            "  }\n" +
            "\n" +
            "  private val bufferOverflowClass: IrClassSymbol by lazy {\n" +
            '    requireNotNull(context.referenceClass(ClassId(FqName("java.nio"), Name.identifier("BufferOverflowException"))))\n' +
            "  }\n" +
            "\n" +
            "  private val arrayGet: IrSimpleFunctionSymbol by lazy {\n" +
            '    irBuiltIns.arrayClass.owner.declarations.filterIsInstance<IrSimpleFunction>().single { it.name.asString() == "get" }.symbol\n' +
            "  }\n" +
            "\n" +
            "  private val converterType: IrType by lazy {\n" +
            "    typeConverterClass.typeWith(irBuiltIns.anyType)\n" +
            "  }\n" +
            "\n" +
            "  private val converterArrayType: IrType by lazy {\n" +
            "    irBuiltIns.arrayClass.typeWith(converterType)\n" +
            "  }\n" +
            "\n" +
            "  private fun bufferedLambdaType(): IrType =\n" +
            "    irBuiltIns.functionN(4).typeWith(\n" +
            "      bufferedFunctionClass.owner.defaultType,\n" +
            "      converterArrayType,\n" +
            "      converterType,\n" +
            "      irBuiltIns.booleanType,\n" +
            "      irBuiltIns.anyType,\n" +
            "    )\n" +
            "\n" +
            "  private fun bufferedMethod(name: String): IrSimpleFunctionSymbol =\n" +
            "    bufferedFunctionClass.owner.declarations.filterIsInstance<IrSimpleFunction>().single { it.name.asString() == name }.symbol\n" +
            "\n" +
            "  private fun binaryBufferMethod(name: String): IrSimpleFunctionSymbol =\n" +
            "    binaryBufferClass.owner.declarations.filterIsInstance<IrSimpleFunction>().single { it.name.asString() == name }.symbol\n" +
            "\n" +
            "  private fun typeConverterMethod(name: String): IrSimpleFunctionSymbol =\n" +
            "    typeConverterClass.owner.declarations.filterIsInstance<IrSimpleFunction>().single { it.name.asString() == name }.symbol\n" +
            "\n" +
            "  private val callSlots: IrSimpleFunctionSymbol by lazy {\n" +
            '    slotFunctionClass.owner.declarations.filterIsInstance<IrSimpleFunction>().single { it.name.asString() == "callSlots" }.symbol\n' +
            "  }\n" +
            "\n" +
            "  private fun slotFunction(name: String): IrSimpleFunctionSymbol =\n" +
            "    context.referenceFunctions(CallableId(convertersPackage, Name.identifier(name))).single()\n" +
            "\n" +
            "  private val letterNames = mapOf('I' to \"Int\", 'J' to \"Long\", 'F' to \"Float\", 'D' to \"Double\", 'Z' to \"Boolean\")\n" +
            "\n" +
            "  /**\n" +
            "   * `TypeDescriptor.Function(params, returns, false, isNullable, PrimitiveLambda(shape, factory))` for a primitive\n" +
            "   * `fun interface` (FunctionTypes.primitiveSam): its method's parameters and result, as for a lambda type, and the\n" +
            "   * factory that makes the interface's object from a `SlotFunction`.\n" +
            "   */\n" +
            "  private fun primitiveFunctionDescriptor(type: IrSimpleType, isNullable: Boolean): IrExpression? {\n" +
            "    val sam = FunctionTypes.primitiveSam(type) ?: return null\n" +
            "    val constructor = symbols.constructors.functionDescriptor\n" +
            "    return constructorCall(\n" +
            "      constructor = constructor,\n" +
            "      type = constructor.owner.returnType,\n" +
            "      arguments = listOf(\n" +
            "        arrayOf(symbols.classes.typeDescriptorObjectLike.owner.defaultType, sam.parameters.map(::boxedDescriptorFor)),\n" +
            "        boxedDescriptorFor(sam.returns),\n" +
            "        boolean(false),\n" +
            "        boolean(isNullable),\n" +
            "        constructorCall(\n" +
            "          primitiveLambdaClass.constructors.single(),\n" +
            "          primitiveLambdaClass.owner.defaultType,\n" +
            "          listOf(string(sam.shape), primitiveFactory(type.makeNotNull(), sam)),\n" +
            "        ),\n" +
            "        IrSyntheticConstImpl.constNull(irBuiltIns.functionN(1).typeWith(irBuiltIns.anyType, irBuiltIns.anyType).makeNullable()),\n" +
            "        IrSyntheticConstImpl.constNull(bufferedLambdaType().makeNullable()),\n" +
            "      ),\n" +
            "    )\n" +
            "  }\n" +
            "\n" +
            "  /**\n" +
            "   * `TypeDescriptor.Function(params, returns, isSuspend, isNullable, null, wrap)` for any other closure `fun interface`\n" +
            "   * (FunctionTypes.sam), such as a generated Spec's: it crosses as the lambda type of its method, and [wrap] makes the\n" +
            "   * interface's object over that lambda (samFactory).\n" +
            "   */\n" +
            "  private fun samFunctionDescriptor(type: IrSimpleType, isNullable: Boolean): IrExpression? {\n" +
            "    val sam = FunctionTypes.sam(type) ?: return null\n" +
            "    val constructor = symbols.constructors.functionDescriptor\n" +
            "    return constructorCall(\n" +
            "      constructor = constructor,\n" +
            "      type = constructor.owner.returnType,\n" +
            "      arguments = listOf(\n" +
            "        arrayOf(symbols.classes.typeDescriptorObjectLike.owner.defaultType, sam.parameters.map(::boxedDescriptorFor)),\n" +
            "        boxedDescriptorFor(sam.returns),\n" +
            "        boolean(sam.isSuspend),\n" +
            "        boolean(isNullable),\n" +
            "        IrSyntheticConstImpl.constNull(primitiveLambdaClass.owner.defaultType.makeNullable()),\n" +
            "        samFactory(type.makeNotNull(), sam),\n" +
            '        if (!sam.isSuspend && sam.returns.classOrNull?.owner?.kotlinFqName?.asString() != "io.github.expo.modules.v2.async.Promise") {\n' +
            "          bufferedFactory(type.makeNotNull(), sam)\n" +
            "        } else {\n" +
            "          IrSyntheticConstImpl.constNull(bufferedLambdaType().makeNullable())\n" +
            "        },\n" +
            "      ),\n" +
            "    )\n" +
            "  }\n" +
            "\n" +
            "  /**\n" +
            "   * Stage S7: `{ fn: BufferedFunction, params, returns, _ -> Sam { p0, p1 -> ... } }`.\n" +
            "   * Writes non-null primitive arguments directly with `buf.putX`, writes other arguments via `params[i].writeToBuffer`,\n" +
            "   * invokes `@CriticalNative` `fn.invokeBuffered(buf)`, catches `BufferOverflowException` via `fn.invokeBufferedLarge`\n" +
            "   * and anything else, such as a converter that refuses an argument, via `fn.failBuffered`, which releases what the\n" +
            "   * arguments before it lent and rethrows,\n" +
            "   * and reads non-null primitive returns directly with `res.getX` (zero boxing, zero `FunctionN` wrapper).\n" +
            "   */\n" +
            "  private fun bufferedFactory(samType: IrType, sam: FunctionTypes.Sam): IrExpression {\n" +
            "    val factory = context.irFactory\n" +
            "    val bufferedType = bufferedFunctionClass.owner.defaultType\n" +
            "    val bufferType = binaryBufferClass.owner.defaultType\n" +
            "    val outer = factory.buildSyntheticFun {\n" +
            "      name = SpecialNames.ANONYMOUS\n" +
            "      returnType = irBuiltIns.anyType\n" +
            "      visibility = DescriptorVisibilities.LOCAL\n" +
            "      modality = Modality.FINAL\n" +
            "      origin = IrDeclarationOrigin.LOCAL_FUNCTION_FOR_LAMBDA\n" +
            "    }\n" +
            '    val fn = outer.addValueParameter(Name.identifier("fn"), bufferedType, IrDeclarationOrigin.DEFINED)\n' +
            '    val paramsArr = outer.addValueParameter(Name.identifier("params"), converterArrayType, IrDeclarationOrigin.DEFINED)\n' +
            '    val returnsConv = outer.addValueParameter(Name.identifier("returns"), converterType, IrDeclarationOrigin.DEFINED)\n' +
            '    outer.addValueParameter(Name.identifier("hasRefs"), irBuiltIns.booleanType, IrDeclarationOrigin.DEFINED)\n' +
            "    val inner = factory.buildSyntheticFun {\n" +
            "      name = SpecialNames.ANONYMOUS\n" +
            "      returnType = sam.returns\n" +
            "      visibility = DescriptorVisibilities.LOCAL\n" +
            "      modality = Modality.FINAL\n" +
            "      origin = IrDeclarationOrigin.LOCAL_FUNCTION_FOR_LAMBDA\n" +
            "    }.apply { parent = outer }\n" +
            '    val parameters = sam.parameters.map { inner.addValueParameter(Name.identifier("p"), it, IrDeclarationOrigin.DEFINED) }\n' +
            "    val putNames = mapOf(\n" +
            '      "kotlin.Boolean" to "putBoolean",\n' +
            '      "kotlin.Int" to "putInt",\n' +
            '      "kotlin.Long" to "putLong",\n' +
            '      "kotlin.Float" to "putFloat",\n' +
            '      "kotlin.Double" to "putDouble",\n' +
            "    )\n" +
            "    val getNames = mapOf(\n" +
            '      "kotlin.Boolean" to "getBoolean",\n' +
            '      "kotlin.Int" to "getInt",\n' +
            '      "kotlin.Long" to "getLong",\n' +
            '      "kotlin.Float" to "getFloat",\n' +
            '      "kotlin.Double" to "getDouble",\n' +
            "    )\n" +
            "    val bufVar = buildVariable(\n" +
            "      parent = inner,\n" +
            "      startOffset = SYNTHETIC_OFFSET,\n" +
            "      endOffset = SYNTHETIC_OFFSET,\n" +
            "      origin = IrDeclarationOrigin.IR_TEMPORARY_VARIABLE,\n" +
            '      name = Name.identifier("buf"),\n' +
            "      type = bufferType,\n" +
            "      isVar = false,\n" +
            "      isConst = false,\n" +
            "      isLateinit = false,\n" +
            "    ).apply {\n" +
            '      initializer = callOn(bufferedMethod("beginBuffered"), fn.get(), emptyList(), bufferType)\n' +
            "    }\n" +
            "    val tryBlock = IrSyntheticBlockImpl(irBuiltIns.intType)\n" +
            '    val writeToBuffer = typeConverterMethod("writeToBuffer")\n' +
            "    parameters.forEachIndexed { index, param ->\n" +
            "      val fqName = param.type.classOrNull?.owner?.kotlinFqName?.asString()\n" +
            "      val putName = if (!param.type.isMarkedNullable()) putNames[fqName] else null\n" +
            "      if (putName != null) {\n" +
            "        tryBlock.statements += callOn(binaryBufferMethod(putName), bufVar.get(), listOf(param.get()), irBuiltIns.unitType)\n" +
            "      } else {\n" +
            "        val idx = IrConstImpl.int(SYNTHETIC_OFFSET, SYNTHETIC_OFFSET, irBuiltIns.intType, index)\n" +
            "        val conv = callOn(arrayGet, paramsArr.get(), listOf(idx), converterType)\n" +
            "        tryBlock.statements += callOn(writeToBuffer, conv, listOf(bufVar.get(), param.get()), irBuiltIns.unitType)\n" +
            "      }\n" +
            "    }\n" +
            '    tryBlock.statements += callOn(bufferedMethod("invokeBuffered"), fn.get(), listOf(bufVar.get()), irBuiltIns.intType)\n' +
            "    val catchParam = buildVariable(\n" +
            "      parent = inner,\n" +
            "      startOffset = SYNTHETIC_OFFSET,\n" +
            "      endOffset = SYNTHETIC_OFFSET,\n" +
            "      origin = IrDeclarationOrigin.CATCH_PARAMETER,\n" +
            '      name = Name.identifier("overflow"),\n' +
            "      type = bufferOverflowClass.owner.defaultType,\n" +
            "      isVar = false,\n" +
            "      isConst = false,\n" +
            "      isLateinit = false,\n" +
            "    )\n" +
            "    val argsArray = arrayOf(irBuiltIns.anyNType, parameters.map { it.get() })\n" +
            "    val largeCall = callOn(\n" +
            '      bufferedMethod("invokeBufferedLarge"),\n' +
            "      fn.get(),\n" +
            "      listOf(paramsArr.get(), argsArray),\n" +
            "      irBuiltIns.intType,\n" +
            "    )\n" +
            "    val failureParam = buildVariable(\n" +
            "      parent = inner,\n" +
            "      startOffset = SYNTHETIC_OFFSET,\n" +
            "      endOffset = SYNTHETIC_OFFSET,\n" +
            "      origin = IrDeclarationOrigin.CATCH_PARAMETER,\n" +
            '      name = Name.identifier("failure"),\n' +
            "      type = irBuiltIns.throwableType,\n" +
            "      isVar = false,\n" +
            "      isConst = false,\n" +
            "      isLateinit = false,\n" +
            "    )\n" +
            '    val failCall = callOn(bufferedMethod("failBuffered"), fn.get(), listOf(failureParam.get()), irBuiltIns.intType)\n' +
            "    val tryExpr = IrSyntheticTryImpl(irBuiltIns.intType).apply {\n" +
            "      tryResult = tryBlock\n" +
            "      catches += IrCatchImpl(SYNTHETIC_OFFSET, SYNTHETIC_OFFSET, catchParam, largeCall)\n" +
            "      catches += IrCatchImpl(SYNTHETIC_OFFSET, SYNTHETIC_OFFSET, failureParam, failCall)\n" +
            "    }\n" +
            "    val writtenVar = buildVariable(\n" +
            "      parent = inner,\n" +
            "      startOffset = SYNTHETIC_OFFSET,\n" +
            "      endOffset = SYNTHETIC_OFFSET,\n" +
            "      origin = IrDeclarationOrigin.IR_TEMPORARY_VARIABLE,\n" +
            '      name = Name.identifier("written"),\n' +
            "      type = irBuiltIns.intType,\n" +
            "      isVar = false,\n" +
            "      isConst = false,\n" +
            "      isLateinit = false,\n" +
            "    ).apply {\n" +
            "      initializer = tryExpr\n" +
            "    }\n" +
            "    inner.body = factory.createSyntheticBlockBody().apply {\n" +
            "      statements += bufVar\n" +
            "      statements += writtenVar\n" +
            "      val retFq = sam.returns.classOrNull?.owner?.kotlinFqName?.asString()\n" +
            '      if (retFq == "kotlin.Unit" && !sam.returns.isMarkedNullable()) {\n' +
            "        statements += IrSyntheticReturnImpl(\n" +
            "          irBuiltIns.nothingType, inner.symbol, IrSyntheticGetObjectValueImpl(irBuiltIns.unitType, irBuiltIns.unitClass),\n" +
            "        )\n" +
            "      } else {\n" +
            '        val resBuf = callOn(bufferedMethod("resultBuffer"), fn.get(), listOf(writtenVar.get()), bufferType)\n' +
            "        val getName = if (!sam.returns.isMarkedNullable()) getNames[retFq] else null\n" +
            "        val retExpr = if (getName != null) {\n" +
            "          callOn(binaryBufferMethod(getName), resBuf, emptyList(), sam.returns)\n" +
            "        } else {\n" +
            '          val decoded = callOn(typeConverterMethod("readFromBuffer"), returnsConv.get(), listOf(resBuf), irBuiltIns.anyNType)\n' +
            "          IrSyntheticTypeOperatorCallImpl(sam.returns, IrTypeOperator.CAST, sam.returns, decoded)\n" +
            "        }\n" +
            "        statements += IrSyntheticReturnImpl(irBuiltIns.nothingType, inner.symbol, retExpr)\n" +
            "      }\n" +
            "    }\n" +
            "    val lambda = IrSyntheticFunctionExpressionImpl(\n" +
            "      irBuiltIns.functionN(parameters.size).typeWith(sam.parameters + sam.returns),\n" +
            "      inner,\n" +
            "      IrStatementOrigin.LAMBDA,\n" +
            "    )\n" +
            "    val converted = IrSyntheticTypeOperatorCallImpl(samType, IrTypeOperator.SAM_CONVERSION, samType, lambda)\n" +
            "    outer.body = factory.createSyntheticBlockBody().apply {\n" +
            "      statements += IrSyntheticReturnImpl(irBuiltIns.nothingType, outer.symbol, converted)\n" +
            "    }\n" +
            "    return IrSyntheticFunctionExpressionImpl(bufferedLambdaType(), outer, IrStatementOrigin.LAMBDA)\n" +
            "  }\n" +
            "\n" +
            "  /**\n" +
            "   * `{ f: Any -> Sam { p0, p1 -> (f as FunctionN<..>).invoke(p0, p1) } }`, or with a suspend lambda over a\n" +
            "   * `SuspendFunctionN` for a `suspend` method: the interface's object over the lambda that Rust's closure or\n" +
            "   * JavaScript's function is. Its parent is set when the descriptor lands in its field (DescriptorFields).\n" +
            "   */\n" +
            "  private fun samFactory(samType: IrType, sam: FunctionTypes.Sam): IrExpression {\n" +
            "    val factory = context.irFactory\n" +
            "    val outer = factory.buildSyntheticFun {\n" +
            "      name = SpecialNames.ANONYMOUS\n" +
            "      returnType = irBuiltIns.anyType\n" +
            "      visibility = DescriptorVisibilities.LOCAL\n" +
            "      modality = Modality.FINAL\n" +
            "      origin = IrDeclarationOrigin.LOCAL_FUNCTION_FOR_LAMBDA\n" +
            "    }\n" +
            '    val function = outer.addValueParameter(Name.identifier("f"), irBuiltIns.anyType, IrDeclarationOrigin.DEFINED)\n' +
            "    val inner = factory.buildSyntheticFun {\n" +
            "      name = SpecialNames.ANONYMOUS\n" +
            "      returnType = sam.returns\n" +
            "      visibility = DescriptorVisibilities.LOCAL\n" +
            "      modality = Modality.FINAL\n" +
            "      origin = IrDeclarationOrigin.LOCAL_FUNCTION_FOR_LAMBDA\n" +
            "      isSuspend = sam.isSuspend\n" +
            "    }.apply { parent = outer }\n" +
            '    val parameters = sam.parameters.map { inner.addValueParameter(Name.identifier("p"), it, IrDeclarationOrigin.DEFINED) }\n' +
            "    val arity = parameters.size\n" +
            "    val functionClass = if (sam.isSuspend) irBuiltIns.suspendFunctionN(arity) else irBuiltIns.functionN(arity)\n" +
            "    val functionType = functionClass.typeWith(sam.parameters + sam.returns)\n" +
            '    val invoke = functionClass.declarations.filterIsInstance<IrSimpleFunction>().single { it.name.asString() == "invoke" }\n' +
            "    val lambda = IrSyntheticTypeOperatorCallImpl(functionType, IrTypeOperator.CAST, functionType, function.get())\n" +
            "    val call = callOn(invoke.symbol, lambda, parameters.map { it.get() }, sam.returns)\n" +
            "    inner.body = factory.createSyntheticBlockBody().apply {\n" +
            "      statements += IrSyntheticReturnImpl(irBuiltIns.nothingType, inner.symbol, call)\n" +
            "    }\n" +
            "    val expression = IrSyntheticFunctionExpressionImpl(functionType, inner, IrStatementOrigin.LAMBDA)\n" +
            "    val converted = IrSyntheticTypeOperatorCallImpl(samType, IrTypeOperator.SAM_CONVERSION, samType, expression)\n" +
            "    outer.body = factory.createSyntheticBlockBody().apply {\n" +
            "      statements += IrSyntheticReturnImpl(irBuiltIns.nothingType, outer.symbol, converted)\n" +
            "    }\n" +
            "    return IrSyntheticFunctionExpressionImpl(\n" +
            "      irBuiltIns.functionN(1).typeWith(irBuiltIns.anyType, irBuiltIns.anyType),\n" +
            "      outer,\n" +
            "      IrStatementOrigin.LAMBDA,\n" +
            "    )\n" +
            "  }\n" +
            "\n" +
            "  /**\n" +
            "   * `{ slots: SlotFunction -> Sam { p0, p1 -> ofSlot(slots.callSlots(slotOf(p0), slotOf(p1), 0, ...)) } }`: the\n" +
            "   * interface's object over a `SlotFunction`, through a SAM-converted lambda of the method's own primitive types,\n" +
            "   * so a call boxes nothing. Its parent is set when the descriptor lands in its field (DescriptorFields).\n" +
            "   */\n" +
            "  private fun primitiveFactory(samType: IrType, sam: FunctionTypes.PrimitiveSam): IrExpression {\n" +
            "    val factory = context.irFactory\n" +
            "    val slotType = slotFunctionClass.owner.defaultType\n" +
            "    val outer = factory.buildSyntheticFun {\n" +
            "      name = SpecialNames.ANONYMOUS\n" +
            "      returnType = irBuiltIns.anyType\n" +
            "      visibility = DescriptorVisibilities.LOCAL\n" +
            "      modality = Modality.FINAL\n" +
            "      origin = IrDeclarationOrigin.LOCAL_FUNCTION_FOR_LAMBDA\n" +
            "    }\n" +
            '    val slots = outer.addValueParameter(Name.identifier("slots"), slotType, IrDeclarationOrigin.DEFINED)\n' +
            "    val inner = factory.buildSyntheticFun {\n" +
            "      name = SpecialNames.ANONYMOUS\n" +
            "      returnType = sam.returns\n" +
            "      visibility = DescriptorVisibilities.LOCAL\n" +
            "      modality = Modality.FINAL\n" +
            "      origin = IrDeclarationOrigin.LOCAL_FUNCTION_FOR_LAMBDA\n" +
            "    }.apply { parent = outer }\n" +
            "    val letters = sam.shape.substringBefore('>')\n" +
            "    val result = sam.shape.substringAfter('>').single()\n" +
            "    val parameters = sam.parameters.mapIndexed { index, parameterType ->\n" +
            '      inner.addValueParameter(Name.identifier("p"), parameterType, IrDeclarationOrigin.DEFINED)\n' +
            "    }\n" +
            "    val zero = IrConstImpl.long(SYNTHETIC_OFFSET, SYNTHETIC_OFFSET, irBuiltIns.longType, 0L)\n" +
            "    val slotArguments = (0 until 8).map { index ->\n" +
            "      if (index < parameters.size) {\n" +
            '        callTopLevel(slotFunction("slotOf" + letterNames.getValue(letters[index])), listOf(parameters[index].get()))\n' +
            "      } else {\n" +
            "        zero.deepCopyWithSymbols()\n" +
            "      }\n" +
            "    }\n" +
            "    val call = callOn(callSlots, slots.get(), slotArguments)\n" +
            "    inner.body = factory.createSyntheticBlockBody().apply {\n" +
            "      if (result == 'V') {\n" +
            "        statements += IrSyntheticTypeOperatorCallImpl(\n" +
            "          irBuiltIns.unitType, IrTypeOperator.IMPLICIT_COERCION_TO_UNIT, irBuiltIns.unitType, call,\n" +
            "        )\n" +
            "        statements += IrSyntheticReturnImpl(\n" +
            "          irBuiltIns.nothingType, inner.symbol, IrSyntheticGetObjectValueImpl(irBuiltIns.unitType, irBuiltIns.unitClass),\n" +
            "        )\n" +
            "      } else {\n" +
            '        val value = callTopLevel(slotFunction(letterNames.getValue(result).replaceFirstChar(Char::lowercase) + "OfSlot"), listOf(call))\n' +
            "        statements += IrSyntheticReturnImpl(irBuiltIns.nothingType, inner.symbol, value)\n" +
            "      }\n" +
            "    }\n" +
            "    val lambda = IrSyntheticFunctionExpressionImpl(\n" +
            "      irBuiltIns.functionN(parameters.size).typeWith(sam.parameters + sam.returns),\n" +
            "      inner,\n" +
            "      IrStatementOrigin.LAMBDA,\n" +
            "    )\n" +
            "    val converted = IrSyntheticTypeOperatorCallImpl(samType, IrTypeOperator.SAM_CONVERSION, samType, lambda)\n" +
            "    outer.body = factory.createSyntheticBlockBody().apply {\n" +
            "      statements += IrSyntheticReturnImpl(irBuiltIns.nothingType, outer.symbol, converted)\n" +
            "    }\n" +
            "    return IrSyntheticFunctionExpressionImpl(\n" +
            "      irBuiltIns.functionN(1).typeWith(slotType, irBuiltIns.anyType),\n" +
            "      outer,\n" +
            "      IrStatementOrigin.LAMBDA,\n" +
            "    )\n" +
            "  }\n" +
            "\n",
        },
        {
          from: "      \"kotlin.Pair\" -> (type.classOrNull ?: unsupported(type)) to \"PairConverterFactory\"\n",
          to:
            "      \"kotlin.Pair\" -> (type.classOrNull ?: unsupported(type)) to \"PairConverterFactory\"\n" +
            "      \"dev.improve.rexc.JsOption\" -> (type.classOrNull ?: unsupported(type)) to \"JsOptionConverterFactory\"\n" +
            "      \"dev.improve.rexc.OrderedMap\" -> (type.classOrNull ?: unsupported(type)) to \"OrderedMapConverterFactory\"\n",
        },
        {
          from: '      owner.hasAnnotation(Identifiers.FqNames.UNION_ANNOTATION) -> "UnionConverterFactory"\n',
          to: '      owner.isUnionDeclaration() -> "UnionConverterFactory"\n',
        },
      ],
    },
    {
      kind: "property_declaration",
      startsWith: "private val LEAF_CONVERTERS: Map<String, String> = mapOf(",
      replacements: [
        {
          from: '  "io.github.expo.modules.v2.jsi.JavaScriptObject" to "jsObjectConverter",\n',
          to:
            '  "io.github.expo.modules.v2.jsi.JavaScriptObject" to "jsObjectConverter",\n' +
            '  "dev.improve.rexc.JsonValue" to "jsonValueConverter",\n',
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/UnionCodecIrTransformer.kt": [
    {
      kind: "function_declaration",
      startsWith: "override fun visitClass(declaration: IrClass) {",
      replacements: [
        {
          from: "    if (!declaration.hasAnnotation(Identifiers.Classes.UnionAnnotation) ||\n",
          to: "    if (!declaration.isUnionDeclaration() ||\n",
        },
      ],
    },
  ],
  "compiler-plugin/src/io/github/expo/modules/v2/compiler/ir/UnionVariants.kt": [
    {
      replacements: [
        {
          from: "/** One variant of an `@Union` type, and what it crosses as. */\n",
          to:
            "/** One variant of an `@Union` type, and what it crosses as. */\n" +
            "/** An `@Union`, or a Rexc `@RexcUnion`: the same codec, without JavaScript's rules. */\n" +
            "internal fun IrClass.isUnionDeclaration(): Boolean =\n" +
            "  hasAnnotation(Identifiers.FqNames.UNION_ANNOTATION) || hasAnnotation(Identifiers.FqNames.REXC_UNION_ANNOTATION)\n" +
            "\n",
        },
        {
          from: "      }\n" + "    }\n",
          to:
            "      }\n" +
            "    }\n" +
            "\n" +
            "/**\n" +
            " * The order a union's codec lists its variants in: the order they are declared. In the compilation that declares the\n" +
            " * union, that is the source order (by file name, not path: the frontend checks the same order, and only knows the\n" +
            " * name). A union another compilation declared has no source here, and its sealed subclasses come back by name; its\n" +
            " * nested classes keep their declared order, so a variant declared inside the union is placed by that. (The unions\n" +
            " * rexc-codegen generates declare their variants inside.)\n" +
            " */\n" +
            "private fun declarationOrder(unionClass: IrClass): Comparator<IrClass> {\n" +
            "  if (unionClass.fileOrNull != null && unionClass.startOffset >= 0) {\n" +
            "    return compareBy({ it.fileOrNull?.name.orEmpty() }, { it.startOffset })\n" +
            "  }\n" +
            "  val nested = unionClass.declarations.filterIsInstance<IrClass>().map { it.name }\n" +
            "  return compareBy { variant -> nested.indexOf(variant.name).takeIf { it >= 0 } ?: Int.MAX_VALUE }\n" +
            "}\n",
        },
      ],
    },
    {
      kind: "function_declaration",
      startsWith: "internal fun unionVariants(unionClass: IrClass): List<UnionVariant> =",
      replacements: [
        {
          from:
            "    // By file name, not path: the frontend checks the same order, and only knows the name.\n" +
            "    .sortedWith(compareBy({ it.fileOrNull?.name.orEmpty() }, { it.startOffset }))\n",
          to: "    .sortedWith(declarationOrder(unionClass))\n",
        },
      ],
    },
  ],
  "compiler-plugin/test-fixtures-compat/generate-tests/2.2.10/io/github/expo/modules/v2/compiler/GenerateTests.kt":
    [
      {
        replacements: [
          {
            from: "import io.github.expo.modules.v2.compiler.runners.AbstractJvmDiagnosticTest\n",
            to:
              "import io.github.expo.modules.v2.compiler.runners.AbstractJvmDiagnosticTest\n" +
              "import io.github.expo.modules.v2.compiler.runners.AbstractJvmTypegenTest\n",
          },
        ],
      },
      {
        kind: "function_declaration",
        startsWith: "fun main(args: Array<String>) {",
        replacements: [
          {
            from: "      }\n" + "    }\n",
            to:
              "      }\n" +
              "    }\n" +
              "\n" +
              "    // Typegen reports resolved types, which read the same on every Kotlin release, so its test\n" +
              "    // data is one directory for all of them rather than a copy per release.\n" +
              "    testGroup(testsRoot = args[0], testDataRoot = args[2]) {\n" +
              "      testClass<AbstractJvmTypegenTest> {\n" +
              '        model("typegen")\n' +
              "      }\n" +
              "    }\n" +
              "\n" +
              "    // Rexc's diagnostics and box tests, from its own test data directory.\n" +
              "    testGroup(testsRoot = args[0], testDataRoot = args[3]) {\n" +
              '      testClass<AbstractJvmDiagnosticTest>(suiteTestClassName = "RexcJvmDiagnosticTestGenerated") {\n' +
              '        model("diagnostics")\n' +
              "      }\n" +
              "\n" +
              '      testClass<AbstractJvmBoxTest>(suiteTestClassName = "RexcJvmBoxTestGenerated") {\n' +
              '        model("box")\n' +
              "      }\n" +
              "    }\n",
          },
        ],
      },
    ],
  "compiler-plugin/test-fixtures-compat/generate-tests/2.3.0/io/github/expo/modules/v2/compiler/GenerateTests.kt":
    [
      {
        replacements: [
          {
            from: "import io.github.expo.modules.v2.compiler.runners.AbstractJvmDiagnosticTest\n",
            to:
              "import io.github.expo.modules.v2.compiler.runners.AbstractJvmDiagnosticTest\n" +
              "import io.github.expo.modules.v2.compiler.runners.AbstractJvmTypegenTest\n",
          },
        ],
      },
      {
        kind: "function_declaration",
        startsWith: "fun main(args: Array<String>) {",
        replacements: [
          {
            from: "      }\n" + "    }\n",
            to:
              "      }\n" +
              "    }\n" +
              "\n" +
              "    // Typegen reports resolved types, which read the same on every Kotlin release, so its test\n" +
              "    // data is one directory for all of them rather than a copy per release.\n" +
              "    testGroup(testsRoot = args[0], testDataRoot = args[2]) {\n" +
              "      testClass<AbstractJvmTypegenTest> {\n" +
              '        model("typegen")\n' +
              "      }\n" +
              "    }\n" +
              "\n" +
              "    // Rexc's diagnostics and box tests, from its own test data directory.\n" +
              "    testGroup(testsRoot = args[0], testDataRoot = args[3]) {\n" +
              '      testClass<AbstractJvmDiagnosticTest>(suiteTestClassName = "RexcJvmDiagnosticTestGenerated") {\n' +
              '        model("diagnostics")\n' +
              "      }\n" +
              "\n" +
              '      testClass<AbstractJvmBoxTest>(suiteTestClassName = "RexcJvmBoxTestGenerated") {\n' +
              '        model("box")\n' +
              "      }\n" +
              "    }\n",
          },
        ],
      },
    ],
  "compiler-plugin/testData/box/moduleFunctions.kt": [
    {
      kind: "function_declaration",
      startsWith: "fun box(): String {",
      replacements: [
        {
          from:
            "    val clazz = Lambdas::class.java\n" +
            "    // Not initialized: JavaScriptFunction is a native object, and the native library is not loaded here.\n",
          to: "    val clazz = Lambdas::class.java\n",
        },
        {
          from: '    val function = Class.forName("io.github.expo.modules.v2.jsi.JavaScriptFunction", false, loader)\n',
          to:
            "    // An Object slot: a JavaScript function, or a ForeignFunction (Rexc: a Rust closure).\n" +
            "    val function = Any::class.java\n",
        },
      ],
    },
  ],
  "compiler-plugin/testData/diagnostics/unionShapeErrors.kt": [
    {
      replacements: [
        {
          from: "    class Anything(val value: Any) : CatchAllsLast\n" + "}\n",
          to:
            "    class Anything(val value: Any) : CatchAllsLast\n" +
            "}\n" +
            "\n" +
            "@Record\n" +
            "data class Sized(val width: Double)\n" +
            "\n" +
            "@Record\n" +
            "data class Sized2D(val width: Double, val height: Double)\n" +
            "\n" +
            "@Record\n" +
            "data class Labeled(val label: String)\n" +
            "\n" +
            "// A case wrapping a record takes the objects that record takes: it needs the record's fields, not every\n" +
            "// object, so a case wrapping a record with other fields is still picked.\n" +
            "@Union\n" +
            "sealed interface WrappedRecords {\n" +
            "    class Fit(val sized: Sized) : WrappedRecords\n" +
            "\n" +
            "    class Named(val labeled: Labeled) : WrappedRecords\n" +
            "}\n" +
            "\n" +
            "// A case wrapping a record needing less takes every object of one needing more, as the record itself would.\n" +
            "<!UNION_UNREACHABLE_VARIANT!>@Union\n" +
            "sealed interface WrappedRecordsShadowed<!> {\n" +
            "    class Fit(val sized: Sized) : WrappedRecordsShadowed\n" +
            "\n" +
            "    class Fit2D(val sized: Sized2D) : WrappedRecordsShadowed\n" +
            "}\n",
        },
      ],
    },
  ],
  "compiler-plugin/testData/box/moduleAsync.kt": [
    {
      kind: "function_declaration",
      startsWith: "fun box(): String {",
      replacements: [
        {
          from:
            '        function("greet") {\n' +
            "            args(buffered<String>())\n" +
            "            returns(slot<String>())\n" +
            "            trampoline()\n" +
            "            async()\n" +
            "        }\n",
          to:
            '        function("greet") {\n' +
            "            args(slot<String>())\n" +
            "            returns(slot<String>())\n" +
            "            trampoline()\n" +
            "            async()\n" +
            "        }\n",
        },
        {
          from:
            '        function("repeat") {\n' +
            "            args(slot<Int>(), buffered<String>())\n" +
            "            returns(slot<String>())\n" +
            "            trampoline()\n" +
            "            async()\n" +
            "        }\n",
          to:
            '        function("repeat") {\n' +
            "            args(slot<Int>(), slot<String>())\n" +
            "            returns(slot<String>())\n" +
            "            trampoline()\n" +
            "            async()\n" +
            "        }\n",
        },
        {
          from: '    val greet = clazz.getDeclaredMethod("greet$TRAMPOLINE", int, handle)\n',
          to: '    val greet = clazz.getDeclaredMethod("greet$TRAMPOLINE", String::class.java, handle)\n',
        },
        {
          from: '    clazz.getDeclaredMethod("repeat$TRAMPOLINE", int, int, handle)\n',
          to: '    clazz.getDeclaredMethod("repeat$TRAMPOLINE", int, String::class.java, handle)\n',
        },
      ],
    },
  ],
  "compiler-plugin/testData/box/moduleCrossModule.kt": [
    {
      kind: "function_declaration",
      startsWith: "fun box(): String {",
      replacements: [
        {
          from:
            '        function("name") {\n' +
            "            args(buffered<String>())\n" +
            "            returns(slot<String>())\n" +
            "            trampoline()\n" +
            "        }\n",
          to:
            '        function("name") {\n' +
            "            args(slot<String>())\n" +
            "            returns(slot<String>())\n" +
            "        }\n",
        },
        {
          from: '        "name$suffix" to "(I)Ljava/lang/String;",\n',
          to: '        "name$suffix" to "<absent>",\n',
        },
      ],
    },
  ],
  "compiler-plugin/testData/box/moduleEdgeCases.kt": [
    {
      kind: "function_declaration",
      startsWith: "fun box(): String {",
      replacements: [
        {
          from:
            '        function("eightBuffered") {\n' +
            "            args(buffered<String>(), buffered<String>(), buffered<String>(), buffered<String>(), buffered<String>(), buffered<String>(), buffered<String>(), buffered<String>())\n" +
            "            returns(slot<Int>())\n" +
            "            trampoline()\n" +
            "        }\n",
          to:
            '        function("eightBuffered") {\n' +
            "            args(slot<String>(), slot<String>(), slot<String>(), slot<String>(), slot<String>(), slot<String>(), slot<String>(), slot<String>())\n" +
            "            returns(slot<Int>())\n" +
            "        }\n",
        },
        {
          from:
            "    val eightBuffered = Arity::class.java\n" +
            '        .getDeclaredMethod("eightBuffered__trampoline\\$ExpoModulesV2", Int::class.javaPrimitiveType)\n',
          to:
            "    val eightBuffered = Arity::class.java\n" +
            '        .getDeclaredMethod("eightBuffered", String::class.java, String::class.java, String::class.java, String::class.java, String::class.java, String::class.java, String::class.java, String::class.java)\n',
        },
      ],
    },
  ],
  "compiler-plugin/testData/box/modulePromise.kt": [
    {
      kind: "function_declaration",
      startsWith: "fun box(): String {",
      replacements: [
        {
          from:
            '        function("greet") {\n' +
            "            args(buffered<String>())\n" +
            "            returns(slot<String>())\n" +
            "            trampoline()\n" +
            "            async()\n" +
            "        }\n",
          to:
            '        function("greet") {\n' +
            "            args(slot<String>())\n" +
            "            returns(slot<String>())\n" +
            "            trampoline()\n" +
            "            async()\n" +
            "        }\n",
        },
        {
          from: '    val greet = clazz.getDeclaredMethod("greet$TRAMPOLINE", int, handle)\n',
          to: '    val greet = clazz.getDeclaredMethod("greet$TRAMPOLINE", String::class.java, handle)\n',
        },
      ],
    },
  ],
  "compiler-plugin/testData/box/moduleTrampolines.kt": [
    {
      kind: "function_declaration",
      startsWith: "fun box(): String {",
      replacements: [
        {
          from:
            '        function("greet") {\n' +
            "            args(buffered<String>())\n" +
            "            returns(slot<String>())\n" +
            "            trampoline()\n" +
            "        }\n",
          to:
            '        function("greet") {\n' +
            "            args(slot<String>())\n" +
            "            returns(slot<String>())\n" +
            "        }\n",
        },
        {
          from:
            '        function("describe") {\n' +
            "            args(buffered<String>(), slot<Int>())\n" +
            "            returns(slot<String>())\n" +
            "            trampoline()\n" +
            "        }\n",
          to:
            '        function("describe") {\n' +
            "            args(slot<String>(), slot<Int>())\n" +
            "            returns(slot<String>())\n" +
            "        }\n",
        },
        {
          from:
            '        property("motto", slot<String>()) {\n' +
            "            trampoline()\n" +
            "            mutable(buffered<String>())\n" +
            "        }\n",
          to:
            '        property("motto", slot<String>()) {\n' +
            "            mutable(slot<String>())\n" +
            "        }\n",
        },
        {
          from: '        "greet$suffix" to "(I)Ljava/lang/String;",\n',
          to: '        "greet$suffix" to "<no method greet$suffix>",\n',
        },
        {
          from: '        "describe$suffix" to "(II)Ljava/lang/String;",\n',
          to: '        "describe$suffix" to "<no method describe$suffix>",\n',
        },
        {
          from: '        "getMotto$suffix" to "()Ljava/lang/String;",\n',
          to: '        "getMotto$suffix" to "<no method getMotto$suffix>",\n',
        },
        {
          from: '        "setMotto$suffix" to "(I)V",\n',
          to: '        "setMotto$suffix" to "<no method setMotto$suffix>",\n',
        },
      ],
    },
  ],
  "compiler-plugin/testData/box/sharedObject.kt": [
    {
      kind: "function_declaration",
      startsWith: "fun box(): String {",
      replacements: [
        {
          from: '        sharedClass("Nested", Owner.Nested::class, buffered<String>())\n',
          to: '        sharedClass("Nested", Owner.Nested::class, slot<String>())\n',
        },
        {
          from:
            '        function("rename") {\n' +
            "            args(buffered<String>())\n" +
            "            returns(slot<String>())\n" +
            "            trampoline()\n" +
            "        }\n",
          to:
            '        function("rename") {\n' +
            "            args(slot<String>())\n" +
            "            returns(slot<String>())\n" +
            "        }\n",
        },
        {
          from: '            "rename$suffix" to "(I)Ljava/lang/String;",\n',
          to: '            "rename$suffix" to "<absent>",\n',
        },
      ],
    },
  ],
  "compiler-plugin/testData/box/viewProps.kt": [
    {
      kind: "function_declaration",
      startsWith: "fun box(): String {",
      replacements: [
        {
          from: '    val expectedBuffered = listOf("title", "subtitle", "tint", "shadow", "tags")\n',
          to: '    val expectedBuffered = listOf("tint", "shadow", "tags")\n',
        },
      ],
    },
  ],
};
