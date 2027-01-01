import { spawnSync } from "node:child_process";
import { existsSync, readdirSync } from "node:fs";
import { basename, dirname, isAbsolute, join, relative, resolve } from "node:path";
import { defineCommand } from "citty-universal";
import {
  appleBuildFromXcode,
  buildAndroid,
  buildApple,
  buildNode,
  buildWeb,
  type CodegenCrate,
  codegenCrates,
  codegenTargetDir,
  ensureLinkCrates,
  findCodegen,
  linkCrate,
  type LinkTarget,
  newModule,
  type Platform,
  type Profile,
  readModuleConfig,
  resolutionJson,
  resolutionText,
  resolveModules,
  rexcPathsFor,
  runCodegen,
  syncCargoLocks,
  verify,
  verifyCodegen,
  verifyWebWarnings,
  withCratesReread,
  writeLinkCrate,
} from "../src/autolinking/index.ts";
import { rexcNodeTypesCommand } from "./rexc-node-types-command.ts";
import { explainAutolinking } from "../src/autolinking/explain.ts";
import { runSwiftTests } from "../src/autolinking/swift-tests.ts";
import { installKotlin } from "../src/test/index.ts";
import { findCrateManifest, REXC_CRATES } from "../src/autolinking/crate.ts";

function findProjectRoot(start: string): string {
  for (let dir = resolve(start); ; dir = dirname(dir)) {
    if (existsSync(join(dir, "package.json"))) return dir;
    if (dirname(dir) === dir) throw new Error(`no package.json above ${start}`);
  }
}

type CodegenTarget = Pick<CodegenCrate, "manifest" | "discovered">;

function resolveCodegenManifests(
  cwd: string,
  crateArg: string | undefined,
  all: boolean,
  projectArg: string | undefined,
): { manifests: CodegenTarget[]; resolution?: ReturnType<typeof resolveModules> } {
  if (all || (!crateArg && !findCrateManifest(cwd) && !readModuleConfig(cwd)?.crate)) {
    const projectRoot = findProjectRoot(projectArg ?? cwd);
    const resolution = resolveModules(projectRoot);
    const crates = codegenCrates(resolution);
    if (crates.length === 0) {
      throw new Error(`no local module crates, link.crates or Cargo workspace crates using rexc in ${projectRoot}`);
    }
    return { manifests: crates, resolution };
  }
  const named = (manifest: string): { manifests: CodegenTarget[] } => ({ manifests: [{ manifest, discovered: false }] });
  const manifestIn = (dir: string) => findCrateManifest(dir) ?? join(dir, "Cargo.toml");
  if (crateArg) {
    const target = resolve(cwd, crateArg);
    return named(["Cargo.toml", "package.json"].includes(basename(target)) ? target : manifestIn(target));
  }
  if (findCrateManifest(cwd)) return named(manifestIn(cwd));
  const modConfig = readModuleConfig(cwd);
  if (modConfig?.crate) return named(manifestIn(join(cwd, modConfig.crate)));
  throw new Error("pass a crate path or --all (no Cargo.toml, or expo-module.config.json with a \"rexc\" crate, in current directory)");
}

function runCodegenCommand(check: boolean, args: { crate?: string; all: boolean; tests: boolean; package?: string; project?: string }) {
  const cwd = process.cwd();
  const projectRoot = args.project ? resolve(cwd, args.project) : existsSync(join(cwd, "package.json")) ? cwd : undefined;
  const rexc = rexcPathsFor(projectRoot ?? cwd);
  const { manifests, resolution: cachedResolution } = resolveCodegenManifests(cwd, args.crate, args.all, args.project);
  if (args.package && manifests.length > 1) throw new Error("--package picks a member of one workspace: give its Cargo.toml, not --all");
  for (const { manifest } of manifests) {
    if (!existsSync(manifest)) throw new Error(`no ${basename(manifest)} at ${manifest}`);
  }
  const binary = findCodegen(rexc, codegenTargetDir(rexc, projectRoot));
  const subcommand = check ? "check" : "generate";
  const runIn = manifests.length === 1 ? dirname(manifests[0]!.manifest) : (projectRoot ?? cwd);
  const shown = (manifest: string) => {
    const path = relative(runIn, manifest);
    return manifests.length > 1 && path && !path.startsWith("..") && !isAbsolute(path) ? path : manifest;
  };
  const cliArgs = [
    subcommand,
    ...manifests.flatMap((m) => [m.discovered ? "--declared-manifest" : "--manifest-path", shown(m.manifest)]),
  ];
  if (args.package) cliArgs.push("--package", args.package);
  if (args.tests) cliArgs.push("--tests");
  const status = runCodegen(binary, cliArgs, runIn);
  if (status !== 0) {
    process.exitCode = status;
    return;
  }
  // An app links nothing of its tests.
  if (args.tests) return;
  if (check) {
    for (const { manifest } of manifests) {
      for (const warning of verifyWebWarnings(manifest)) {
        console.warn(`warning: ${warning}`);
      }
    }
  }
  if (!check && projectRoot && manifests.length > 0 && (args.all || args.project)) {
    const resolution = cachedResolution ? withCratesReread(cachedResolution) : resolveModules(projectRoot);
    const link = linkCrate(resolution);
    for (const warning of link.warnings) console.warn(warning);
    writeLinkCrate(link, projectRoot);
  }
}

function parsePlatform(value: string | undefined): Platform | undefined {
  if (value === undefined) return undefined;
  if (value === "android" || value === "apple" || value === "web") return value;
  throw new Error(`--platform must be 'android', 'apple', or 'web', not '${value}'`);
}

/** `rust build` and `autolinking link` also take `node`: a Node add-on for Bun and Node on this machine. */
function parseBuildPlatform(value: string | undefined): Platform | "node" | undefined {
  return value === "node" ? "node" : parsePlatform(value);
}

function parseProfile(value: string | undefined): Profile {
  const normalized = (value ?? "debug").toLowerCase();
  if (normalized === "debug" || normalized === "release") return normalized;
  throw new Error(`--profile must be 'debug' or 'release', not '${value}'`);
}

function findNdk(explicit?: string): string {
  if (explicit) return explicit;
  if (process.env.ANDROID_NDK_HOME) return process.env.ANDROID_NDK_HOME;
  if (process.env.ANDROID_NDK_ROOT) return process.env.ANDROID_NDK_ROOT;
  const sdk = process.env.ANDROID_HOME ?? process.env.ANDROID_SDK_ROOT;
  if (sdk) {
    const ndkRoot = join(sdk, "ndk");
    if (existsSync(ndkRoot)) {
      const versions = readdirSync(ndkRoot).sort();
      const latest = versions.at(-1);
      if (latest) return join(ndkRoot, latest);
    }
  }
  throw new Error("no Android NDK found: pass --ndk or set ANDROID_NDK_HOME / ANDROID_HOME");
}

export function runCargo(cargoArgs: string[], cwd = process.cwd()): number {
  const rexc = rexcPathsFor(cwd);
  const tomlString = (value: string) => JSON.stringify(value);
  const configs = REXC_CRATES.map((crate) => `patch.crates-io.${crate}.path=${tomlString(join(rexc.crates, crate))}`);
  try {
    const projectRoot = findProjectRoot(cwd);
    const resolution = resolveModules(projectRoot);
    for (const module of resolution.modules) {
      // A Flatcap package is taken by path only, as a module of its crate.
      if (module.crate && !module.crate.use) configs.push(`patch.crates-io.${module.crate.package}.path=${tomlString(module.crate.dir)}`);
    }
  } catch {
    // Running outside an app package is fine: only Rexc itself is patched.
  }
  const result = spawnSync(
    process.env.CARGO ?? "cargo",
    [...configs.flatMap((entry) => ["--config", entry]), ...cargoArgs],
    { cwd, stdio: "inherit" },
  );
  if (result.error) throw result.error;
  return result.status ?? 1;
}

const generateCommand = defineCommand({
  meta: { name: "generate", description: "Generate Kotlin, Swift, TypeScript, and rexc.json from Rust declarations" },
  args: {
    crate: { type: "positional", required: false, description: "Crate directory or manifest (defaults to current crate or module)" },
    all: { type: "boolean", default: false, description: "Generate for every local module, link.crates entry and Rexc crate of the app's Cargo workspace" },
    package: { type: "string", alias: "p", description: "Cargo workspace package name" },
    project: { type: "string", description: "App root directory (for --all)" },
    tests: { type: "boolean", default: false, description: "Only the TypeScript clients of what the crates' tests open" },
  },
  run({ args }) {
    runCodegenCommand(false, args);
  },
});

const checkCommand = defineCommand({
  meta: { name: "check", description: "Verify that generated files are up to date with Rust declarations" },
  args: {
    crate: { type: "positional", required: false, description: "Crate directory or manifest (defaults to current crate or module)" },
    all: { type: "boolean", default: false, description: "Check every local module, link.crates entry and Rexc crate of the app's Cargo workspace" },
    package: { type: "string", alias: "p", description: "Cargo workspace package name" },
    project: { type: "string", description: "App root directory (for --all)" },
    tests: { type: "boolean", default: false, description: "Only the TypeScript clients of what the crates' tests open" },
  },
  run({ args }) {
    runCodegenCommand(true, args);
  },
});

const explainCommand = defineCommand({
  meta: { name: "explain", description: "Explain a Rexc diagnostic code (e.g. REXC0203)" },
  args: {
    code: { type: "positional", required: true, description: "Diagnostic code" },
  },
  run({ args }) {
    const autolinking = explainAutolinking(args.code);
    if (autolinking) {
      console.log(autolinking);
      return;
    }
    const rexc = rexcPathsFor(process.cwd());
    const binary = findCodegen(rexc, codegenTargetDir(rexc, process.cwd()));
    const status = runCodegen(binary, ["explain", args.code], process.cwd());
    if (status !== 0) process.exitCode = status;
  },
});

const newCommand = defineCommand({
  meta: { name: "new", description: "Scaffold a new Rexc module package" },
  args: {
    dir: { type: "positional", required: true, description: "Directory to create for the module package" },
    name: { type: "string", description: "npm package name (defaults to directory name)" },
    module: { type: "string", description: "PascalCase module name (defaults to package name)" },
    "kotlin-package": { type: "string", description: "Kotlin package name" },
  },
  run({ args }) {
    const rexc = rexcPathsFor(process.cwd());
    const files = newModule(rexc, {
      dir: args.dir,
      name: args.name,
      module: args.module,
      kotlinPackage: args["kotlin-package"],
    });
    for (const file of files) console.log(`created ${file}`);
  },
});

const autolinkingCommand = defineCommand({
  meta: { name: "autolinking", description: "Resolve, verify, and generate the link crate for Rexc modules" },
  subCommands: {
    resolve: defineCommand({
      meta: { name: "resolve", description: "Print resolved Rexc modules and paths" },
      args: {
        platform: { type: "string", description: "Filter native metadata for 'android' or 'apple'" },
        json: { type: "boolean", default: false, description: "Output machine-readable JSON" },
        project: { type: "string", description: "App root directory (defaults to current working directory)" },
      },
      run({ args }) {
        const resolution = resolveModules(args.project ?? process.cwd(), { platform: parsePlatform(args.platform) });
        console.log(args.json ? JSON.stringify(resolutionJson(resolution), null, 2) : resolutionText(resolution));
      },
    }),
    verify: defineCommand({
      meta: { name: "verify", description: "Verify module configs, duplicates, dependencies, and generated files" },
      args: {
        project: { type: "string", description: "App root directory (defaults to current working directory)" },
        "skip-codegen": { type: "boolean", default: false, description: "Skip checking that generated files match Rust declarations" },
      },
      run({ args }) {
        const resolution = resolveModules(args.project ?? process.cwd());
        const problems = [...verify(resolution), ...(args["skip-codegen"] ? [] : verifyCodegen(resolution))];
        if (problems.length > 0) {
          for (const problem of problems) console.error(`${problem.where}: ${problem.message}`);
          process.exitCode = 1;
          return;
        }
        console.log(`verified ${resolution.modules.length} Rexc module(s)`);
      },
    }),
    link: defineCommand({
      meta: { name: "link", description: "Generate the app's Rust link crate" },
      args: {
        project: { type: "string", description: "App root directory (defaults to current working directory)" },
        only: { type: "string", description: "Link only the named module, as a per-module test library" },
        platform: { type: "string", description: "'node' for the Node add-on's link crate (.rexc/node/link)" },
        all: { type: "boolean", default: false, description: "Generate both the native and Node add-on link crates" },
        "if-stale": { type: "boolean", default: false, description: "Only regenerate when missing, older than package.json/Cargo.toml, or referencing a missing path" },
        lock: { type: "boolean", default: false, description: "Refresh Cargo.lock offline via `cargo metadata --offline` after writing" },
      },
      run({ args }) {
        if (args.all && (args.only || args.platform)) {
          throw new Error("--all cannot be combined with --only or --platform");
        }
        const project = args.project ?? process.cwd();
        const node = parseBuildPlatform(args.platform) === "node";
        const platforms: LinkTarget[] = args.all ? ["native", "node"] : [node ? "node" : "native"];
        const warnLocks = (locks: ReturnType<typeof syncCargoLocks>, root: string) => {
          for (const lock of locks) {
            if (!lock.ok) {
              const label =
                resolve(lock.dir) === resolve(root)
                  ? "Cargo.lock"
                  : `${relative(root, lock.dir)}/Cargo.lock`;
              console.warn(`${label} not refreshed (${lock.error}): run \`cargo metadata --offline\``);
            }
          }
        };
        if (args["if-stale"]) {
          if (args.only) throw new Error("--if-stale cannot be combined with --only");
          const result = ensureLinkCrates(project, { platforms, lock: args.lock });
          for (const warning of result.warnings) console.warn(warning);
          warnLocks(result.locks, resolve(project));
          for (const dir of result.dirs) console.log(dir);
          return;
        }
        const resolution = resolveModules(project);
        const dirs: string[] = [];
        for (const platform of platforms) {
          const crate = linkCrate(resolution, { only: args.only, node: platform === "node" });
          for (const warning of crate.warnings) console.warn(warning);
          writeLinkCrate(crate, resolution.projectRoot);
          dirs.push(crate.dir);
          console.log(crate.dir);
        }
        if (args.lock) warnLocks(syncCargoLocks(dirs), resolution.projectRoot);
      },
    }),
  },
});

const rustCommand = defineCommand({
  meta: { name: "rust", description: "Build the app's linked Rust library" },
  subCommands: {
    build: defineCommand({
      meta: { name: "build", description: "Build the link crate for Android, Apple, web (wasm), or Bun and Node (node)" },
      args: {
        platform: { type: "string", required: true, description: "Target platform: 'android', 'apple', 'web', or 'node'" },
        project: { type: "string", description: "App root directory (defaults to current working directory)" },
        out: { type: "string", description: "Output directory" },
        profile: { type: "string", description: "Cargo profile: 'debug' or 'release'" },
        abis: { type: "string", description: "Comma-separated Android ABIs (default: arm64-v8a)" },
        ndk: { type: "string", description: "Android NDK directory" },
        "min-sdk": { type: "string", description: "Android minSdk API level (default: 29)" },
        sdk: { type: "string", description: "Apple PLATFORM_NAME (iphoneos, iphonesimulator, macosx, xros, xrsimulator)" },
        archs: { type: "string", description: "Comma- or space-separated Apple archs (default: ARCHS env or arm64)" },
        module: { type: "string", description: "Build a per-module test library for this package name" },
      },
      run({ args }) {
        const requested = parseBuildPlatform(args.platform)!;
        if (requested === "node") {
          const resolution = resolveModules(args.project ?? process.cwd());
          const out = args.out ?? join(resolution.projectRoot, ".rexc", "node");
          console.log(buildNode(resolution, { profile: parseProfile(args.profile), out }, args.module));
          return;
        }
        const platform = requested;
        const resolution = resolveModules(args.project ?? process.cwd(), { platform });
        if (platform === "android") {
          const out = args.out ?? join(resolution.projectRoot, ".rexc", "android", "jniLibs");
          const abis = (args.abis ?? "arm64-v8a").split(",").map((s) => s.trim()).filter(Boolean);
          const minSdk = Number(args["min-sdk"] ?? 29);
          if (!Number.isInteger(minSdk) || minSdk < 1) throw new Error(`invalid --min-sdk: ${args["min-sdk"]}`);
          const built = buildAndroid(
            resolution,
            { abis, ndk: findNdk(args.ndk), minSdk, profile: parseProfile(args.profile), out },
            args.module,
          );
          for (const file of built) console.log(file);
        } else if (platform === "web") {
          const out = args.out ?? join(resolution.projectRoot, ".rexc", "web");
          const built = buildWeb(resolution, { profile: parseProfile(args.profile), out }, args.module);
          console.log(built.js);
          console.log(built.wasm);
        } else {
          const out = args.out ?? join(resolution.projectRoot, ".rexc", "apple", "lib");
          const build = args.sdk
            ? {
                sdk: args.sdk,
                archs: (args.archs ?? process.env.ARCHS ?? "arm64").split(/[\s,]+/).filter(Boolean),
                profile: parseProfile(args.profile),
                out,
              }
            : appleBuildFromXcode(process.env, out);
          console.log(buildApple(resolution, build, args.module));
        }
      },
    }),
  },
});

const cargoCommand = defineCommand({
  meta: { name: "cargo", description: "Run Cargo with Rexc's crates and the app's module crates patched in" },
  run({ rawArgs }) {
    const status = runCargo(rawArgs);
    if (status !== 0) process.exitCode = status;
  },
});

const swiftTestsCommand = defineCommand({
  meta: { name: "swift-tests", description: "Generate what tests in TypeScript call a test target's Swift through (see --help of it)" },
  run({ rawArgs }) {
    const status = runSwiftTests(rexcPathsFor(process.cwd()), rawArgs);
    if (status !== 0) process.exitCode = status;
  },
});

const kotlinInstallCommand = defineCommand({
  meta: { name: "kotlin-install", description: "Install the APKs of Kotlin tests that differ from those on a device" },
  args: {
    launch: { type: "positional", description: "build/rexc-testing/device.json of the Gradle project", required: true },
    serial: { type: "string", description: "The device (default: ANDROID_SERIAL)" },
  },
  async run({ args }) {
    const installed = await installKotlin({ launch: args.launch, ...(args.serial ? { serial: args.serial } : {}) });
    console.log(installed.length > 0 ? `installed ${installed.join(", ")}` : "the device has them already");
  },
});

export const rexcCommand = defineCommand({
  meta: {
    name: "rexc",
    description: "Rexc CLI: codegen, autolinking, Rust builds, and scaffolding",
  },
  subCommands: {
    generate: generateCommand,
    check: checkCommand,
    explain: explainCommand,
    new: newCommand,
    autolinking: autolinkingCommand,
    rust: rustCommand,
    cargo: cargoCommand,
    "swift-tests": swiftTestsCommand,
    "kotlin-install": kotlinInstallCommand,
    "node-types": rexcNodeTypesCommand,
  },
});
