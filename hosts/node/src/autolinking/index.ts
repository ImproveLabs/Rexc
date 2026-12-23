export { buildCodegen, codegenTargetDir, findCodegen, platformPackageName, runCodegen } from "./codegen.ts";
export { type CodegenCrate, codegenCrates, workspaceRexcCrates } from "./codegen-crates.ts";
export { type AppConfig, appConfigSchema, ConfigError, MODULE_CONFIG_FILE, MODULE_CONFIG_KEY, type ModuleConfig, moduleConfigSchema, readAppConfig, readModuleConfig } from "./config.ts";
export { clearCrateCache, crateManifestPath, crateSourceDir, isRexcCrate, readCrate, REXC_CRATES, REXC_PACKAGE, type ResolvedCrate, type RexcCrate, type RexcDependency } from "./crate.ts";
export { explainAutolinking } from "./explain.ts";
export {
  type CargoLockSyncResult,
  ensureLinkCrates,
  type EnsureLinkCratesOptions,
  type EnsureLinkCratesResult,
  isLinkCrateStale,
  type LinkCrate,
  linkCrate,
  type LinkOptions,
  type LinkStaleOptions,
  type LinkTarget,
  NODE_LIBRARY,
  NODE_LINK_DIR,
  syncCargoLocks,
  WEB_LINK_DIR,
  writeLinkCrate,
} from "./link.ts";
export { APP_LINK_RLIB, linkOwnership, shippedLibrary, type LinkOwnership, type ShippedLibrary } from "./link-mode.ts";
export { newModule, type NewModuleOptions } from "./new.ts";
export { nodeModulePaths, PACKAGE_NAME, realpath, type RexcPaths, rexcPaths, rexcPathsFor } from "./paths.ts";
export {
  type AndroidExtraLibrary,
  type Duplicate,
  gradlePath,
  type Platform,
  type Resolution,
  resolutionJson,
  resolutionText,
  type ResolveOptions,
  resolveModules,
  withCratesReread,
  type ResolvedModule,
} from "./resolve.ts";
export {
  ANDROID_ABIS,
  type AndroidBuild,
  androidEnv,
  APPLE_TARGETS,
  type AppleBuild,
  appleBuildFromXcode,
  buildAndroid,
  buildApple,
  buildNode,
  buildWeb,
  type Profile,
  type NodeBuild,
  type WebBuild,
  type WebBuildResult,
} from "./rust-build.ts";
export { type Problem, verify, verifyCodegen, verifyWebWarnings } from "./verify.ts";
