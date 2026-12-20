// `rexc rust build`: the link crate built for Android (per ABI, with the NDK's toolchain, as cargo-ndk sets it up)
// or for Apple (per architecture, merged with lipo), at the paths Cargo reports.
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, lstatSync, mkdirSync, readFileSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { parse as parseToml, stringify as stringifyToml } from "smol-toml";
import { readCrate, type ResolvedCrate } from "./crate.ts";
import { linkCrate, writeLinkCrate } from "./link.ts";
import type { LinkCrate } from "./link.ts";
import { shippedLibrary } from "./link-mode.ts";
import type { AndroidExtraLibrary, Resolution } from "./resolve.ts";
import { declaredWorkspaceMember, findEnclosingWorkspace } from "./workspace.ts";

const posix = (path: string) => path.split("\\").join("/");

export type Profile = "debug" | "release";

export const ANDROID_ABIS: Record<string, { triple: string; clang: string }> = {
  "arm64-v8a": { triple: "aarch64-linux-android", clang: "aarch64-linux-android" },
  "armeabi-v7a": { triple: "armv7-linux-androideabi", clang: "armv7a-linux-androideabi" },
  x86: { triple: "i686-linux-android", clang: "i686-linux-android" },
  x86_64: { triple: "x86_64-linux-android", clang: "x86_64-linux-android" },
};

/** Xcode's PLATFORM_NAME and ARCHS to Rust targets. */
export const APPLE_TARGETS: Record<string, Record<string, string>> = {
  iphoneos: { arm64: "aarch64-apple-ios" },
  iphonesimulator: { arm64: "aarch64-apple-ios-sim", x86_64: "x86_64-apple-ios" },
  macosx: { arm64: "aarch64-apple-darwin", x86_64: "x86_64-apple-darwin" },
  xros: { arm64: "aarch64-apple-visionos" },
  xrsimulator: { arm64: "aarch64-apple-visionos-sim" },
};

export interface AndroidBuild {
  abis: string[];
  ndk: string;
  minSdk: number;
  profile: Profile;
  out: string;
}

export interface AppleBuild {
  sdk: string;
  archs: string[];
  profile: Profile;
  out: string;
}

const envKey = (triple: string) => triple.toUpperCase().replaceAll("-", "_");

function ndkHostTag(): string {
  if (process.platform === "darwin") return "darwin-x86_64";
  if (process.platform === "win32") return "windows-x86_64";
  return "linux-x86_64";
}

/** The environment cargo-ndk sets for one target: linker, C compiler and archiver from the NDK, at `minSdk`. */
export function androidEnv(ndk: string, abi: string, minSdk: number): Record<string, string> {
  const target = ANDROID_ABIS[abi];
  if (!target) throw new Error(`unknown Android ABI ${abi} (known: ${Object.keys(ANDROID_ABIS).join(", ")})`);
  const bin = join(ndk, "toolchains", "llvm", "prebuilt", ndkHostTag(), "bin");
  const exe = process.platform === "win32" ? ".cmd" : "";
  const clang = join(bin, `${target.clang}${minSdk}-clang${exe}`);
  if (!existsSync(clang)) throw new Error(`no NDK clang at ${clang}: is ${ndk} an NDK with API ${minSdk}?`);
  const key = envKey(target.triple);
  const underscored = target.triple.replaceAll("-", "_");
  const existingRustflags = process.env[`CARGO_TARGET_${key}_RUSTFLAGS`] ?? process.env.RUSTFLAGS ?? "";
  const androidRustflags = [
    existingRustflags,
    "-C link-arg=-Wl,-z,max-page-size=16384",
    "-C link-arg=-Wl,--gc-sections",
    "-C link-arg=-Wl,--icf=all",
  ]
    .filter(Boolean)
    .join(" ");
  return {
    ANDROID_NDK_HOME: ndk,
    ANDROID_NDK_ROOT: ndk,
    [`CARGO_TARGET_${key}_LINKER`]: clang,
    // 16 KB pages (Android 15): the loader rejects a library aligned to 4 KB on those devices.
    [`CARGO_TARGET_${key}_RUSTFLAGS`]: androidRustflags,
    [`CC_${underscored}`]: clang,
    [`CXX_${underscored}`]: join(bin, `${target.clang}${minSdk}-clang++${exe}`),
    [`AR_${underscored}`]: join(bin, `llvm-ar${process.platform === "win32" ? ".exe" : ""}`),
    [`RANLIB_${underscored}`]: join(bin, `llvm-ranlib${process.platform === "win32" ? ".exe" : ""}`),
  };
}

interface CargoArtifact {
  reason: string;
  target?: { name: string; kind: string[] };
  filenames?: string[];
}

function parseCargoArtifact(
  stdout: string,
  library: string,
  kind: "cdylib" | "staticlib",
): string {
  const suffix = kind === "cdylib" ? /\.(so|dylib|dll|wasm)$/ : /\.(a|lib)$/;
  for (const line of stdout.split("\n").reverse()) {
    if (!line.startsWith("{")) continue;
    const message = JSON.parse(line) as CargoArtifact;
    if (message.reason === "compiler-artifact" && message.target?.name === library) {
      const file = message.filenames?.find((f) => suffix.test(f));
      if (file) return file;
    }
  }
  throw new Error(`cargo reported no ${kind} for ${library}`);
}

function runCargo(
  args: string[],
  dir: string,
  env: Record<string, string>,
  targetDir: string | undefined,
  library: string,
  kind: "cdylib" | "staticlib",
) {
  // Every crate that can build does, so one failed build reports every broken crate, not the first.
  const result = spawnSync(process.env.CARGO ?? "cargo", [...args, "--keep-going"], {
    cwd: dir,
    // Without a target directory, Cargo uses the workspace's own, shared with its other builds.
    env: { ...process.env, ...env, ...(targetDir ? { CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR ?? targetDir } : {}) },
    stdio: ["ignore", "pipe", "inherit"],
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`cargo ${args.join(" ")} failed (exit ${result.status}) in ${dir}`);
  return parseCargoArtifact(result.stdout, library, kind);
}

/** Builds one library crate for one target and returns the artifact Cargo reports for `kind`. */
function cargoBuildCrate(
  dir: string,
  library: string,
  triple: string,
  kind: "cdylib" | "staticlib",
  profile: Profile,
  env: Record<string, string>,
  targetDir: string,
  workspacePackage?: string,
) {
  if (workspacePackage) {
    const args = ["build", "-p", workspacePackage, "--lib", "--target", triple, "--message-format=json-render-diagnostics"];
    if (profile === "release") args.push("--release");
    return runCargo(args, dir, env, targetDir, library, kind);
  }
  const args = ["rustc", "--lib", "--crate-type", kind, "--target", triple, "--message-format=json-render-diagnostics"];
  if (profile === "release") args.push("--release");
  return runCargo(args, dir, env, targetDir, library, kind);
}

function cargoBuild(crate: LinkCrate, triple: string, kind: "cdylib" | "staticlib", profile: Profile, env: Record<string, string>, targetDir: string) {
  return cargoBuildCrate(crate.dir, crate.library, triple, kind, profile, env, targetDir);
}

function cargoBuildResolved(crate: ResolvedCrate, triple: string, kind: "cdylib" | "staticlib", profile: Profile, env: Record<string, string>, targetDir: string) {
  return cargoBuildCrate(crate.dir, crate.lib, triple, kind, profile, env, targetDir);
}

function copyIfChanged(from: string, to: string): boolean {
  if (existsSync(to)) {
    const [a, b] = [statSync(from), statSync(to)];
    if (a.size === b.size && readFileSync(from).equals(readFileSync(to))) return false;
  }
  copyFileSync(from, to);
  return true;
}

function deployAndroidCdylib(abis: string[], out: string, library: string, buildFile: (abi: string, env: Record<string, string>) => string, build: AndroidBuild) {
  for (const abi of Object.keys(ANDROID_ABIS)) {
    if (!abis.includes(abi)) rmSync(join(out, abi, `lib${library}.so`), { force: true });
  }
  return abis.map((abi) => {
    const env = androidEnv(build.ndk, abi, build.minSdk);
    const built = buildFile(abi, env);
    const dest = join(out, abi, `lib${library}.so`);
    mkdirSync(join(out, abi), { recursive: true });
    copyIfChanged(built, dest);
    return dest;
  });
}

export interface AndroidRustBuildResult {
  shipped: string[];
  extras: string[];
}

export function buildAndroid(resolution: Resolution, build: AndroidBuild, only?: string, extra?: AndroidExtraLibrary): string[] {
  const result = buildAndroidAll(resolution, build, only, extra);
  return [...result.shipped, ...result.extras];
}

export function buildAndroidAll(resolution: Resolution, build: AndroidBuild, only?: string, extra?: AndroidExtraLibrary): AndroidRustBuildResult {
  const link = linkCrate(resolution, { only });
  for (const warning of link.warnings) console.warn(warning);
  writeLinkCrate(link, resolution.projectRoot);
  const targetDir = join(resolution.projectRoot, ".rexc", "target");
  const out = resolve(build.out);
  if (!build.abis.length) throw new Error("at least one Android ABI is required");

  if (extra) {
    const extraCrate = readExtraCrate(extra);
    const shipped = deployAndroidCdylib(
      build.abis,
      out,
      extraCrate.lib,
      (abi, env) => cargoBuildResolved(extraCrate, ANDROID_ABIS[abi]!.triple, "cdylib", build.profile, env, targetDir),
      build,
    );
    return { shipped, extras: [] };
  }

  const shippedLib = shippedLibrary(resolution);
  const shippedName = only !== undefined ? link.library : shippedLib.library;
  let shippedDir = only !== undefined ? link.dir : shippedLib.dir;
  let ownerPackage: string | undefined;
  if (only === undefined && shippedLib.ownerCrate) {
    const root = appOwnedBuildRoot(resolution, link);
    shippedDir = root.dir;
    ownerPackage = root.workspacePackage;
  }
  const shipped = deployAndroidCdylib(
    build.abis,
    out,
    shippedName,
    (abi, env) =>
      cargoBuildCrate(
        shippedDir,
        shippedName,
        ANDROID_ABIS[abi]!.triple,
        "cdylib",
        build.profile,
        env,
        targetDir,
        ownerPackage,
      ),
    build,
  );

  const extras: string[] = [];
  if (only === undefined) {
    for (const entry of resolution.androidExtraLibraries) {
      const extraCrate = readExtraCrate(entry);
      extras.push(
        ...deployAndroidCdylib(
          build.abis,
          out,
          extraCrate.lib,
          (abi, env) => cargoBuildResolved(extraCrate, ANDROID_ABIS[abi]!.triple, "cdylib", build.profile, env, targetDir),
          build,
        ),
      );
    }
  }
  return { shipped, extras };
}

function readExtraCrate(entry: AndroidExtraLibrary): ResolvedCrate {
  return readCrate(entry.dir);
}

export interface AppOwnedBuildRoot {
  dir: string;
  workspacePackage: string;
}

/** Cargo cwd and `-p` package for building the app-owned shipped library. */
export function appOwnedBuildRoot(resolution: Resolution, link: LinkCrate): AppOwnedBuildRoot {
  const owner = resolution.ownerCrate!;
  const enclosing = findEnclosingWorkspace(owner);
  if (enclosing) return { dir: enclosing.rootDir, workspacePackage: owner.package };
  return { dir: ensureAppOwnedWorkspace(resolution, link), workspacePackage: owner.package };
}

/** Cargo applies `[patch]` only at the workspace root; standalone owners use a short-lived workspace under `.rexc/native`. */
function ensureAppOwnedWorkspace(resolution: Resolution, link: LinkCrate): string {
  const owner = resolution.ownerCrate!;
  const root = join(resolution.projectRoot, ".rexc");
  mkdirSync(root, { recursive: true });
  const linkManifest = parseToml(link.files["Cargo.toml"]!) as { patch?: { "crates-io"?: Record<string, { path?: string }> } };
  const patch: Record<string, { path: string }> = {};
  for (const [name, spec] of Object.entries(linkManifest.patch?.["crates-io"] ?? {})) {
    if (!spec?.path) continue;
    patch[name] = { path: posix(relative(root, resolve(link.dir, spec.path))) };
  }
  const ownerLink = join(root, "owner");
  try {
    if (lstatSync(ownerLink).isSymbolicLink()) rmSync(ownerLink);
  } catch {
    /* absent */
  }
  symlinkSync(owner.dir, ownerLink, "dir");
  const workspaceToml = `${stringifyToml({
    workspace: { resolver: "2", members: ["link", "owner"] },
    ...(Object.keys(patch).length > 0 ? { patch: { "crates-io": patch } } : {}),
  })}\n`;
  const path = join(root, "Cargo.toml");
  if (!existsSync(path) || readFileSync(path, "utf8") !== workspaceToml) writeFileSync(path, workspaceToml);
  return root;
}

/** The environment Xcode leaves that breaks Cargo: host build scripts would link against the device SDK. */
const XCODE_ENV = ["SDKROOT", "LIBRARY_PATH", "LD_RUNPATH_SEARCH_PATHS"];

/** Each Apple platform's deployment target variable, which clang reads from the environment. */
const DEPLOYMENT_TARGETS: Record<string, string> = {
  iphoneos: "IPHONEOS_DEPLOYMENT_TARGET",
  iphonesimulator: "IPHONEOS_DEPLOYMENT_TARGET",
  macosx: "MACOSX_DEPLOYMENT_TARGET",
  xros: "XROS_DEPLOYMENT_TARGET",
  xrsimulator: "XROS_DEPLOYMENT_TARGET",
};

/** Xcode exports every platform's deployment target (`MACOSX_DEPLOYMENT_TARGET`, `TVOS_...`, ...) to a build
 * phase, and clang refuses to run with more than one set ("conflicting deployment targets"), so a C build
 * script such as ring's fails. Only the built platform's own variable is kept. */
export function strayDeploymentTargets(sdk: string, env: NodeJS.ProcessEnv): string[] {
  const own = DEPLOYMENT_TARGETS[sdk];
  return Object.keys(env).filter((key) => key.endsWith("_DEPLOYMENT_TARGET") && key !== own);
}

export function buildApple(resolution: Resolution, build: AppleBuild, only?: string): string {
  const link = linkCrate(resolution, { only });
  for (const warning of link.warnings) console.warn(warning);
  writeLinkCrate(link, resolution.projectRoot);
  const shippedLib = shippedLibrary(resolution);
  const shippedName = only !== undefined ? link.library : shippedLib.library;
  let shippedDir = only !== undefined ? link.dir : shippedLib.dir;
  let ownerPackage: string | undefined;
  if (only === undefined && shippedLib.ownerCrate) {
    const root = appOwnedBuildRoot(resolution, link);
    shippedDir = root.dir;
    ownerPackage = root.workspacePackage;
  }
  const targets = APPLE_TARGETS[build.sdk];
  if (!targets) throw new Error(`unknown Apple platform ${build.sdk} (known: ${Object.keys(APPLE_TARGETS).join(", ")})`);
  const triples = build.archs.map((arch) => {
    const triple = targets[arch];
    if (!triple) throw new Error(`no Rust target for ${arch} on ${build.sdk}`);
    return triple;
  });
  const cleared = [...XCODE_ENV, ...strayDeploymentTargets(build.sdk, process.env)];
  const saved = Object.fromEntries(cleared.map((k) => [k, process.env[k]]));
  for (const key of cleared) delete process.env[key];
  // With SDKROOT cleared, host build scripts that compile C (blake3, through wgsl_bindgen) run the clang on Xcode's
  // PATH, which has no default SDK, and find no <assert.h>; cc-rs passes no -isysroot for macOS. So they get the macOS
  // SDK. cc-rs and rustc ignore an SDKROOT of another platform for the Apple target.
  const macosSdk = spawnSync("xcrun", ["--sdk", "macosx", "--show-sdk-path"], { encoding: "utf8" }).stdout?.trim();
  if (macosSdk) process.env.SDKROOT = macosSdk;
  try {
    const targetDir = join(resolution.projectRoot, ".rexc", "target");
    const libs = triples.map((triple) =>
      cargoBuildCrate(
        shippedDir,
        shippedName,
        triple,
        "staticlib",
        build.profile,
        {},
        targetDir,
        ownerPackage,
      ),
    );
    const out = resolve(build.out);
    mkdirSync(out, { recursive: true });
    const dest = join(out, `lib${shippedName}.a`);
    if (libs.length === 1) {
      copyIfChanged(libs[0]!, dest);
    } else {
      mkdirSync(targetDir, { recursive: true });
      const merged = join(targetDir, `lib${shippedName}-${build.sdk}-${build.profile}.a`);
      const lipo = spawnSync("lipo", ["-create", ...libs, "-output", merged], { stdio: "inherit" });
      if (lipo.status !== 0) throw new Error("lipo failed");
      copyIfChanged(merged, dest);
    }
    return dest;
  } finally {
    for (const [key, value] of Object.entries(saved)) {
      if (value !== undefined) process.env[key] = value;
      else delete process.env[key];
    }
  }
}

/** Xcode's build settings for `buildApple`, from its environment. */
export interface WebBuild {
  profile: Profile;
  out: string;
}

export interface WebBuildResult {
  wasm: string;
  js: string;
  wasmBindgenDir: string;
}

/** Build the link crate as a single wasm module and run wasm-bindgen 0.2.x. */
export function buildWeb(resolution: Resolution, build: WebBuild, only?: string): WebBuildResult {
  const link = linkCrate(resolution, { only, web: true });
  for (const warning of link.warnings) console.warn(warning);
  writeLinkCrate(link, resolution.projectRoot);
  const shippedLib = shippedLibrary(resolution);
  const shippedName = only !== undefined ? link.library : shippedLib.library;
  let shippedDir = only !== undefined || !shippedLib.ownerCrate ? link.dir : shippedLib.dir;
  let ownerPackage: string | undefined;
  if (only === undefined && shippedLib.ownerCrate) {
    const root = appOwnedBuildRoot(resolution, link);
    shippedDir = root.dir;
    ownerPackage = root.workspacePackage;
  }
  const triple = "wasm32-unknown-unknown";
  const targetDir = join(resolution.projectRoot, ".rexc", "target");
  const existingWasmFlags = process.env.CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS ?? process.env.RUSTFLAGS ?? "";
  const wasmFlags = [
    existingWasmFlags,
    "-C target-feature=+simd128,+bulk-memory,+nontrapping-fptoint,+sign-ext,+mutable-globals",
  ]
    .filter(Boolean)
    .join(" ");
  const wasm = cargoBuildCrate(
    shippedDir,
    shippedName,
    triple,
    "cdylib",
    build.profile,
    { CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS: wasmFlags },
    targetDir,
    ownerPackage,
  );
  const out = resolve(build.out);
  mkdirSync(out, { recursive: true });
  const bindgen = process.env.WASM_BINDGEN ?? "wasm-bindgen";
  const outName = shippedName.replace(/^lib/, "").replace(/-/g, "_");
  const args = [wasm, "--target", "web", "--out-dir", out, "--out-name", outName];
  const result = spawnSync(bindgen, args, { stdio: "inherit" });
  if (result.status !== 0) throw new Error(`wasm-bindgen ${args.join(" ")} failed`);
  const js = join(out, `${outName}.js`);
  const wasmOut = join(out, `${outName}_bg.wasm`);
  if (!existsSync(js) || !existsSync(wasmOut)) {
    throw new Error(`wasm-bindgen did not produce ${js} and ${wasmOut}`);
  }
  if (build.profile === "release") {
    const wasmOpt = process.env.WASM_OPT ?? "wasm-opt";
    const optArgs = [
      "-O3",
      "--enable-simd",
      "--enable-bulk-memory",
      "--enable-nontrapping-float-to-int",
      "--enable-sign-ext",
      "--enable-mutable-globals",
      "-o",
      wasmOut,
      wasmOut,
    ];
    const optResult = spawnSync(wasmOpt, optArgs, { stdio: "inherit" });
    if (optResult.error) {
      if ((optResult.error as NodeJS.ErrnoException).code !== "ENOENT") {
        throw optResult.error;
      }
    } else if (optResult.status !== 0) {
      throw new Error(`wasm-opt ${optArgs.join(" ")} failed`);
    }
  }
  return { wasm: wasmOut, js, wasmBindgenDir: out };
}

export function appleBuildFromXcode(env: NodeJS.ProcessEnv, out: string): AppleBuild {
  const sdk = env.PLATFORM_NAME;
  if (!sdk) throw new Error("PLATFORM_NAME is not set: pass --sdk, or run from an Xcode build phase");
  return {
    sdk,
    archs: (env.ARCHS ?? "arm64").split(/\s+/).filter(Boolean),
    profile: (env.CONFIGURATION ?? "Debug").toLowerCase().startsWith("debug") ? "debug" : "release",
    out,
  };
}

export interface NodeBuild {
  profile: Profile;
  /** Where the add-on goes; default `.rexc/node`. */
  out: string;
}

/**
 * Build the link crate as a Node add-on for the build machine (`<library>.node`), for `loadRexcRustLibrary` on Bun and
 * Node. A link crate the enclosing workspace lists as a member builds there, sharing its lockfile and target directory.
 */
export function buildNode(resolution: Resolution, build: NodeBuild, only?: string): string {
  const link = linkCrate(resolution, { only, node: true });
  for (const warning of link.warnings) console.warn(warning);
  writeLinkCrate(link, resolution.projectRoot);
  const root = declaredWorkspaceMember(link.dir);
  const packageName = link.library.replaceAll("_", "-");
  const args = root
    ? ["build", "-p", packageName, "--lib", "--message-format=json-render-diagnostics"]
    : ["build", "--lib", "--message-format=json-render-diagnostics"];
  if (build.profile === "release") args.push("--release");
  const targetDir = root ? undefined : join(resolution.projectRoot, ".rexc", "target");
  const artifact = runCargo(args, root ?? link.dir, {}, targetDir, link.library, "cdylib");
  const out = resolve(build.out);
  mkdirSync(out, { recursive: true });
  const dest = join(out, `${link.library}.node`);
  if (existsSync(dest) && readFileSync(dest).equals(readFileSync(artifact))) return dest;
  // A new file, never rewritten in place: macOS kills a process whose loaded library changes under it.
  const staged = `${dest}.${process.pid}.tmp`;
  copyFileSync(artifact, staged);
  renameSync(staged, dest);
  return dest;
}
