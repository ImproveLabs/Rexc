import { afterEach, describe, expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, relative, resolve } from "node:path";
import { parse as parseToml } from "smol-toml";
import {
  androidEnv,
  APP_LINK_RLIB,
  appleBuildFromXcode,
  crateManifestPath,
  ConfigError,
  crateSourceDir,
  ensureLinkCrates,
  explainAutolinking,
  findCodegen,
  gradlePath,
  isLinkCrateStale,
  linkCrate,
  newModule,
  readAppConfig,
  readCrate,
  readModuleConfig,
  resolutionJson,
  resolutionText,
  resolveModules,
  rexcPaths,
  verify,
  verifyWebWarnings,
  withCratesReread,
  writeLinkCrate,
} from "../src/autolinking/index.ts";
import { cfgMayHold, formatCfg, targetCfg } from "../src/autolinking/cfg.ts";
import { definingCrate } from "../src/autolinking/objects.ts";
import { appOwnedBuildRoot, strayDeploymentTargets } from "../src/autolinking/rust-build.ts";
import { findEnclosingWorkspace } from "../src/autolinking/workspace.ts";

const FIXTURE_APP = resolve(import.meta.dirname, "autolinking/app");
const FIXTURE_APP_OWNED = resolve(import.meta.dirname, "autolinking/app-owned");
const FIXTURE_APP_OWNED_WS = resolve(import.meta.dirname, "autolinking/app-owned-ws");
const REXC_CLI = resolve(import.meta.dirname, "../bin/rexc.ts");

const temps: string[] = [];
function makeTemp(prefix = "rexc-autolink-test-"): string {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  temps.push(dir);
  return dir;
}

afterEach(() => {
  for (const dir of temps.splice(0)) rmSync(dir, { recursive: true, force: true });
});

function writeJson(path: string, value: unknown) {
  mkdirSync(join(path, ".."), { recursive: true });
  writeFileSync(path, JSON.stringify(value, null, 2) + "\n");
}

/** A module's config: the "rexc" key of its expo-module.config.json, beside Expo's own keys. */
function writeModuleConfig(dir: string, rexc: unknown, expo: Record<string, unknown> = {}) {
  writeJson(join(dir, "expo-module.config.json"), { ...expo, rexc });
}

function writeFile(path: string, content: string) {
  mkdirSync(join(path, ".."), { recursive: true });
  writeFileSync(path, content);
}

const ALL = ["android", "apple", "web"];

/** rexc.json's entry for a `#[rexc::start]` function. */
function start(name: string, options: { host?: boolean; platforms?: string[] } = {}) {
  return { host: options.host ?? false, name, platforms: options.platforms ?? ALL, source: "src/lib.rs" };
}

describe("config", () => {
  test("validates module and app configs strictly", () => {
    const dir = makeTemp();
    expect(readModuleConfig(dir)).toBeUndefined();
    writeJson(join(dir, "expo-module.config.json"), { platforms: ["android"] });
    expect(readModuleConfig(dir)).toBeUndefined();

    writeModuleConfig(dir, { crate: "rust", android: { project: "android" } }, { platforms: ["android"], android: { modules: [] } });
    expect(readModuleConfig(dir)).toEqual({ crate: "rust", android: { project: "android" } });

    // Start hooks are `#[rexc::start]` in Rust: the config key is gone.
    writeModuleConfig(dir, { crate: "rust", start: "boot::init" });
    expect(() => readModuleConfig(dir)).toThrow(ConfigError);

    writeModuleConfig(dir, { crate: "rust", typo: true });
    expect(() => readModuleConfig(dir)).toThrow(ConfigError);

    writeJson(join(dir, "package.json"), { name: "app", rexc: { link: { library: "my_app", autoStart: false } } });
    expect(readAppConfig(dir)).toEqual({
      runtime: "node",
      autolinking: { exclude: [], localModules: "modules" },
      link: { library: "my_app", crates: [], dir: ".rexc/link", entry: "src/lib.rs", autoStart: false },
    });

    writeJson(join(dir, "package.json"), { name: "app", rexc: { link: { library: "BadName" } } });
    expect(() => readAppConfig(dir)).toThrow(ConfigError);
  });
});

describe("crate", () => {
  test("reads the rexc dependency, crates taken by name, and generated rexc.json", () => {
    const dir = makeTemp();
    writeFile(
      join(dir, "Cargo.toml"),
      `[package]
name = "my-mod"
version = "0.1.0"
edition = "2021"

[lib]
name = "my_mod_lib"

[dependencies]
rexc = { version = "*", features = ["js"] }
other-mod = { version = "*" }
`,
    );
    writeJson(join(dir, "generated/rexc.json"), {
      modules: [
        { name: "RustJs", implementation: "rust", platforms: ["android", "apple"] },
        { name: "NativeMod", kotlin: "dev.ex.NativeMod", swift: "NativeMod", platforms: ["android", "apple"] },
      ],
    });
    const crate = readCrate(dir);
    expect(crate.package).toBe("my-mod");
    expect(crate.lib).toBe("my_mod_lib");
    expect(crate.rexc).toEqual({ named: true, path: undefined, features: ["js"] });
    expect(crate.namedDependencies).toEqual(["other-mod"]);
    expect(crate.rustModules).toEqual(["RustJs"]);
    expect(crate.kotlinModules).toEqual(["dev.ex.NativeMod"]);
    expect(crate.swiftModules).toEqual(["NativeMod"]);
  });

  test("reads manifest-dir and manifest-file from package and workspace metadata", () => {
    const dir = makeTemp();
    writeFile(
      join(dir, "Cargo.toml"),
      `[workspace]
members = ["a", "b"]

[workspace.metadata.rexc]
manifest-dir = "."
manifest-file = "-rexc.json"
`,
    );
    writeFile(join(dir, "a/Cargo.toml"), `[package]\nname = "a"\nversion = "0.1.0"\nedition = "2021"\n`);
    writeJson(join(dir, "a/-rexc.json"), {
      modules: [{ name: "ModA", swift: "ModA", platforms: ["apple"] }],
    });
    writeFile(
      join(dir, "b/Cargo.toml"),
      `[package]\nname = "b"\nversion = "0.1.0"\nedition = "2021"\n\n[package.metadata.rexc]\nmanifest-dir = "meta"\nmanifest-file = "custom.json"\n`,
    );
    writeJson(join(dir, "b/meta/custom.json"), {
      modules: [{ name: "ModB", implementation: "rust", platforms: ["android"] }],
    });

    expect(crateManifestPath(join(dir, "a"))).toBe(join(dir, "a", "-rexc.json"));
    expect(readCrate(join(dir, "a")).swiftModules).toEqual(["ModA"]);
    expect(crateManifestPath(join(dir, "b"))).toBe(join(dir, "b", "meta", "custom.json"));
    expect(readCrate(join(dir, "b")).rustModules).toEqual(["ModB"]);
    expect(verifyWebWarnings(join(dir, "a/Cargo.toml"))).toEqual([
      "module ModA has a native platform half but no web= implementation (members will throw ERR_REXC_UNSUPPORTED_PLATFORM on web unless pure Rust)",
    ]);
  });
});

describe("cfg", () => {
  test("parses a target table's cfg and judges it for each platform", () => {
    const format = (key: string) => {
      const cfg = targetCfg(key);
      return cfg && formatCfg(cfg);
    };
    expect(format('cfg(target_os = "android")')).toBe('target_os = "android"');
    expect(format("cfg( all( unix , not(target_vendor=\"apple\") ) )")).toBe('all(unix, not(target_vendor = "apple"))');
    // A target triple or a malformed key is not a cfg Rexc reads: its dependencies count on every target.
    expect(targetCfg("aarch64-linux-android")).toBeUndefined();
    expect(targetCfg("cfg(any(unix")).toBeUndefined();
    expect(targetCfg('cfg(unix, windows)')).toBeUndefined();
    const on = (key: string) => ALL.filter((p) => cfgMayHold(targetCfg(key), p as "android" | "apple" | "web"));
    expect(on('cfg(target_os = "android")')).toEqual(["android"]);
    expect(on('cfg(target_os = "ios")')).toEqual(["apple"]);
    expect(on('cfg(target_vendor = "apple")')).toEqual(["apple"]);
    expect(on('cfg(not(target_vendor = "apple"))')).toEqual(["android", "web"]);
    expect(on('cfg(target_arch = "wasm32")')).toEqual(["web"]);
    expect(on('cfg(not(target_arch = "wasm32"))')).toEqual(["android", "apple"]);
    expect(on("cfg(unix)")).toEqual(["android", "apple"]);
    expect(on('cfg(any(target_os = "android", target_os = "ios"))')).toEqual(["android", "apple"]);
    expect(on('cfg(all(target_os = "android", target_arch = "wasm32"))')).toEqual([]);
    // What Rexc does not know about a platform never rules it out.
    expect(on('cfg(target_env = "gnu")')).toEqual(ALL);
    expect(on('cfg(not(target_os = "android"))')).toEqual(ALL);
  });
});

describe("resolve", () => {
  test("follows a local module's dependencies and installed optional packages, ignoring optional peers and cycles", () => {
    const app = makeTemp();
    writeJson(join(app, "package.json"), { name: "app" });
    writeJson(join(app, "modules/top/package.json"), {
      name: "top", dependencies: { child: "*" }, optionalDependencies: { optional: "*" },
      peerDependencies: { peer: "*" }, peerDependenciesMeta: { peer: { optional: true } },
    });
    writeModuleConfig(join(app, "modules/top"), {});
    for (const name of ["child", "optional", "peer"]) {
      const dir = join(app, "modules/top/node_modules", name);
      writeJson(join(dir, "package.json"), { name, dependencies: { top: "*" } });
      writeModuleConfig(dir, {});
    }
    expect(resolveModules(app).modules.map((m) => m.name)).toEqual(["top", "child", "optional"]);
  });

  test("resolves the fixture app's local modules", () => {
    const res = resolveModules(FIXTURE_APP);
    expect(res.modules.map((m) => m.name)).toEqual(["rexc-fixture-clock", "rexc-fixture-greeter"]);
    expect(res.duplicates).toEqual([]);

    const androidOnly = resolveModules(FIXTURE_APP, { platform: "android" });
    expect(androidOnly.modules[1]!.android?.gradlePath).toBe(":rexc-fixture-greeter");
    expect(androidOnly.modules[1]!.apple).toBeUndefined();

    const appleOnly = resolveModules(FIXTURE_APP, { platform: "apple" });
    expect(appleOnly.modules[1]!.apple?.pod).toBe("RexcFixtureGreeter");
    expect(appleOnly.modules[1]!.android).toBeUndefined();

    const json = resolutionJson(res);
    expect(json.link.library).toBe("rexc_fixture");
    expect(json.link.shippedLibrary).toBe("rexc_fixture");
    expect(json.link.ownership).toBe("rexc");
    expect(json.link.registersJavaScript).toBe(true);
    expect(json.androidExtraLibraries.length).toBe(1);
    expect(json.androidExtraLibraries[0]!.lib).toBe("rexc_fixture_greeter_layer");
    expect(json.crates.length).toBeGreaterThanOrEqual(3);
    expect(resolutionText(res)).toContain("rexc-fixture-clock@0.1.0");
  });

  test("shallowest dependency wins, local overrides npm, exclude drops, symlinks resolve", () => {
    const app = makeTemp();
    const realStore = makeTemp("rexc-store-");

    // Store copy for @scope/shallow-mod (with android) and nested duplicate.
    writeJson(join(realStore, "shallow/package.json"), { name: "@scope/mod-a", version: "1.2.0" });
    writeModuleConfig(join(realStore, "shallow"), { android: { project: "android" } });
    writeFile(join(realStore, "shallow/android/build.gradle"), "");

    writeJson(join(realStore, "nested/package.json"), { name: "@scope/mod-a", version: "1.0.0" });
    writeModuleConfig(join(realStore, "nested"), { android: { project: "android" } });
    writeFile(join(realStore, "nested/android/build.gradle"), "");

    writeJson(join(app, "node_modules/helper/package.json"), {
      name: "helper",
      version: "1.0.0",
      dependencies: { "@scope/mod-a": "*" },
    });
    writeJson(join(app, "node_modules/excluded-mod/package.json"), { name: "excluded-mod", version: "1.0.0" });
    writeModuleConfig(join(app, "node_modules/excluded-mod"), {});

    mkdirSync(join(app, "node_modules/@scope"), { recursive: true });
    symlinkSync(join(realStore, "shallow"), join(app, "node_modules/@scope/mod-a"));
    mkdirSync(join(app, "node_modules/helper/node_modules/@scope"), { recursive: true });
    symlinkSync(join(realStore, "nested"), join(app, "node_modules/helper/node_modules/@scope/mod-a"));

    // Local module overrides npm module of the same name.
    writeJson(join(app, "node_modules/overridden/package.json"), { name: "overridden", version: "0.9.0" });
    writeModuleConfig(join(app, "node_modules/overridden"), {});
    writeJson(join(app, "modules/overridden/package.json"), { name: "overridden", version: "2.0.0" });
    writeModuleConfig(join(app, "modules/overridden"), {});

    writeJson(join(app, "package.json"), {
      name: "test-app",
      dependencies: {
        "@scope/mod-a": "*",
        helper: "*",
        "excluded-mod": "*",
        overridden: "*",
      },
      rexc: {
        autolinking: { exclude: ["excluded-mod"] },
      },
    });

    const res = resolveModules(app);
    expect(res.modules.map((m) => [m.name, m.version, m.local])).toEqual([
      ["overridden", "2.0.0", true],
      ["@scope/mod-a", "1.2.0", false],
    ]);
    expect(res.modules[1]!.android?.gradlePath).toBe(":scope_mod-a");
    expect(gradlePath("@scope/mod-a")).toBe(":scope_mod-a");
    expect(res.duplicates.length).toBe(1);
    expect(res.duplicates[0]!.name).toBe("@scope/mod-a");
    expect(res.duplicates[0]!.roots.length).toBe(2);
  });

  test("a resolution kept over a generate reads each crate's new rexc.json", () => {
    const app = makeTemp();
    writeJson(join(app, "package.json"), {
      name: "app",
      rexc: { link: { crates: ["crates/shared", { path: "crates/web", platforms: ["web"] }] } },
    });
    writeModuleConfig(join(app, "modules/clock"), { crate: "rust" });
    const crates = ["modules/clock/rust", "crates/shared", "crates/web"].map((dir) => join(app, dir));
    for (const dir of crates) {
      writeFile(join(dir, "Cargo.toml"), `[package]\nname = "${basename(dirname(dir))}-${basename(dir)}"\nversion = "0.1.0"\n`);
    }
    const before = resolveModules(app);
    expect(before.modules[0]!.crate!.rustModules).toEqual([]);
    for (const dir of crates) {
      writeJson(join(dir, "generated/rexc.json"), { modules: [{ name: "Clock", implementation: "rust" }] });
    }
    const after = withCratesReread(before);
    expect([after.modules[0]!.crate!, ...after.appCrates].map((c) => c.rustModules)).toEqual([["Clock"], ["Clock"], ["Clock"]]);
    expect(after).toEqual(resolveModules(app));
  });
});

describe("link", () => {
  test("a test library patches its dependencies, starts only them, and does not overwrite user files", () => {
    const app = makeTemp();
    writeJson(join(app, "package.json"), { name: "app" });
    for (const name of ["first", "second", "third"]) {
      const root = join(app, "modules", name);
      writeModuleConfig(root, { crate: `crates/${name}` });
      const dep = name === "first" ? "second" : "rexc-buffer";
      writeFile(join(root, `crates/${name}/Cargo.toml`), `[package]\nname="${name}"\n[dependencies]\n${dep}={version="*"}\n`);
      writeJson(join(root, `crates/${name}/generated/rexc.json`), { starts: [start("boot")] });
    }
    const link = linkCrate(resolveModules(app), { only: "first" });
    const manifest = parseToml(link.files["Cargo.toml"]!) as Record<string, any>;
    expect(Object.keys(manifest.patch["crates-io"])).toEqual(["rexc-buffer", "second"]);
    const libRs = link.files["src/lib.rs"]!;
    expect(libRs.indexOf("second::boot();")).toBeGreaterThan(-1);
    expect(libRs.indexOf("first::boot();")).toBeGreaterThan(libRs.indexOf("second::boot();"));
    expect(libRs).not.toContain("third::boot");
    writeFile(join(link.dir, "src/lib.rs"), "// existing project");
    expect(() => writeLinkCrate(link, app)).toThrow("refusing to overwrite");
    expect(existsSync(join(link.dir, "Cargo.toml"))).toBe(false);
  });

  test("a crate taken by path, directly or from the workspace, has the Rexc crates it takes by name patched", () => {
    const app = makeTemp();
    writeJson(join(app, "package.json"), { name: "app" });
    writeFile(
      join(app, "Cargo.toml"),
      `[workspace]\nmembers=["modules/door/crate","shared","buffers"]\n[workspace.dependencies]\nshared={path="shared"}\n`,
    );
    const root = join(app, "modules", "door");
    writeModuleConfig(root, { crate: "crate" });
    writeFile(join(root, "crate/Cargo.toml"), `[package]\nname="door"\n[dependencies]\nshared={workspace=true}\n`);
    writeFile(join(app, "shared/Cargo.toml"), `[package]\nname="shared"\n[dependencies]\nbuffers={path="../buffers"}\n`);
    writeFile(join(app, "buffers/Cargo.toml"), `[package]\nname="buffers"\n[dependencies]\nrexc-buffer={package="rexc-buffer",version="*"}\nserde={version="1"}\n`);
    const link = linkCrate(resolveModules(app), { only: "door" });
    const manifest = parseToml(link.files["Cargo.toml"]!) as Record<string, any>;
    expect(Object.keys(manifest.patch["crates-io"])).toEqual(["rexc-buffer"]);
  });

  test("generates link crate, patches rexc, and handles --only test library", () => {
    const app = makeTemp();
    writeJson(join(app, "package.json"), {
      name: "app",
      rexc: { link: { library: "app_link", crates: ["crates/app-core"] } },
    });
    writeFile(
      join(app, "crates/app-core/Cargo.toml"),
      `[package]\nname = "app-core"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\nrexc = { version = "*" }\n`,
    );
    writeJson(join(app, "modules/m1/package.json"), { name: "mod-one", version: "0.1.0" });
    writeModuleConfig(join(app, "modules/m1"), { crate: "crates/mod-one" });
    writeFile(
      join(app, "modules/m1/crates/mod-one/Cargo.toml"),
      `[package]\nname = "mod-one"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\nrexc = { version = "*" }\n`,
    );
    writeJson(join(app, "modules/m1/crates/mod-one/generated/rexc.json"), {
      modules: [{ name: "Clock", implementation: "rust", platforms: ["android", "apple"] }],
      starts: [start("boot")],
    });

    const res = resolveModules(app);
    const link = linkCrate(res);
    expect(link.library).toBe("app_link");
    expect(link.javascriptModules).toEqual(["mod_one::Clock"]);
    const cargoToml = parseToml(link.files["Cargo.toml"]!) as Record<string, any>;
    expect(cargoToml.dependencies.rexc.features).toEqual(["js"]);
    expect(cargoToml.patch["crates-io"].rexc.path).toBeTruthy();
    expect(link.files[".cargo/config.toml"]).toBeUndefined();
    const libRs = link.files["src/lib.rs"]!;
    expect(libRs).toContain("pub use mod_one;");
    expect(libRs).toContain("pub use app_core;");
    expect(libRs).toContain("::rexc::js::register(&[&mod_one::Clock::REXC_JS])");
    expect(libRs).toContain("::rexc::web::register_buffer(&[&mod_one::Clock::REXC_WEB])");
    // rexc::web exists only on wasm32: a native build of the link crate must not see the call.
    expect(libRs).toContain(`#[cfg(target_arch = "wasm32")]\n    if let Err(error) = ::rexc::web::register_buffer`);
    expect(libRs).toContain("mod_one::boot();");
    expect(libRs).toContain("Java_dev_improve_rexc_link_RexcLink_nativeStart");

    const written1 = writeLinkCrate(link, res.projectRoot);
    // Cargo.toml, src/lib.rs and .rexc/.gitignore: no .cargo/config.toml.
    expect(written1.length).toBe(3);
    expect(existsSync(join(res.projectRoot, ".rexc/.gitignore"))).toBe(true);
    // The link crate is generated source and stays in git; only build output is ignored.
    const ignore = readFileSync(join(res.projectRoot, ".rexc/.gitignore"), "utf8");
    expect(ignore.split("\n")).toContain("target/");
    expect(ignore).not.toMatch(/^(\*|\/?link\/?.*)$/m);
    const written2 = writeLinkCrate(link, res.projectRoot);
    expect(written2).toEqual([]);

    const only = linkCrate(res, { only: "mod-one" });
    expect(only.library).toBe("mod_one_test");
    expect(only.files["src/lib.rs"]).not.toContain("app_core");
  });

  test("app-owned mode emits an rlib link crate without JNI exports", () => {
    const app = makeTemp();
    writeJson(join(app, "package.json"), {
      name: "app",
      rexc: { link: { owner: "crates/native", dir: ".rexc/link" } },
    });
    writeFile(
      join(app, "crates/native/Cargo.toml"),
      `[package]\nname = "native"\n[lib]\nname = "native"\ncrate-type = ["cdylib"]\n[dependencies]\nrexc-autolink = { path = "../../.rexc/link" }\n`,
    );
    writeFile(join(app, "crates/native/src/lib.rs"), "pub fn go() { let _ = rexc_autolink::start(); }");
    const link = linkCrate(resolveModules(app));
    expect(link.library).toBe(APP_LINK_RLIB);
    const manifest = parseToml(link.files["Cargo.toml"]!) as Record<string, any>;
    expect(manifest.lib["crate-type"]).toEqual(["rlib"]);
    expect(link.files["src/lib.rs"]).not.toContain("Java_dev_improve_rexc_link_RexcLink_nativeStart");
    expect(link.files["src/lib.rs"]).toContain("Later calls return the first result");
    expect(link.files["src/lib.rs"]).not.toContain("REXC0501");
  });

  test("app-owned mode leaves the workspace's root its patches, and verify asks for them there", () => {
    const app = realpathSync(makeTemp());
    writeJson(join(app, "package.json"), {
      name: "app",
      rexc: { link: { owner: "crates/native", dir: ".rexc/link", crates: ["crates/core"] } },
    });
    const crate = (name: string, dependencies: string) =>
      `[package]\nname = "${name}"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\n${dependencies}\n`;
    writeFile(join(app, "crates/native/Cargo.toml"), crate("native", `rexc-autolink = { path = "../../.rexc/link" }`));
    writeFile(join(app, "crates/native/src/lib.rs"), "pub fn go() { let _ = rexc_autolink::start(); }");
    writeFile(join(app, "crates/core/Cargo.toml"), crate("core-crate", `rexc = "*"`));
    writeFile(join(app, "crates/core/src/lib.rs"), "#[rexc::start]\npub fn boot() {}\n");
    writeJson(join(app, "crates/core/generated/rexc.json"), { modules: [], starts: [start("boot")] });
    const root = `[workspace]\nresolver = "2"\nmembers = [".rexc/link", "crates/*"]\n`;
    writeFile(join(app, "Cargo.toml"), root);

    const link = linkCrate(resolveModules(app));
    const manifest = parseToml(link.files["Cargo.toml"]!) as Record<string, any>;
    // Cargo warns about a [patch] outside the workspace's root, and about a member that says nothing of the root's lints.
    expect(manifest.patch).toBeUndefined();
    expect(manifest.lints).toEqual({});
    expect(Object.keys(link.patch)).toEqual(["rexc"]);

    for (const [file, text] of Object.entries(link.files)) writeFile(join(link.dir, file), text);
    const missing = () => verify(resolveModules(app)).filter((p) => p.message.includes("[patch.crates-io]"));
    const rexc = relative(app, resolve(link.dir, link.patch.rexc!.path));
    expect(missing().map((p) => p.message)).toEqual([expect.stringContaining(`rexc = { path = "${rexc}" }`)]);
    writeFile(join(app, "Cargo.toml"), `${root}\n[patch.crates-io]\nrexc = { path = "${rexc}" }\n`);
    expect(missing()).toEqual([]);
  });

  test("start() in the generated link crate is idempotent", () => {
    const link = linkCrate(resolveModules(FIXTURE_APP));
    const libRs = link.files["src/lib.rs"]!;
    expect(libRs).toContain("static RESULT: std::sync::OnceLock<bool>");
    expect(libRs).toContain("RESULT.get_or_init(run)");
    expect(libRs).not.toContain("AtomicBool");
  });
});

describe("services", () => {
  /** rexc.json's entry for a `#[rexc::service]` trait. */
  const service = (name: string, options: { optional?: boolean; platforms?: string[] } = {}) => ({
    name, optional: options.optional ?? false, platforms: options.platforms ?? ALL, source: "src/lib.rs",
  });
  /** rexc.json's entry for a `#[rexc::provide]` impl. */
  const provider = (type: string, service: string, platforms = ALL) => ({ platforms, service, source: "src/lib.rs", type });

  /** A crate at `dir` with these dependencies (TOML lines) and this rexc.json. */
  function crate(dir: string, name: string, dependencies: string[], manifest: Record<string, unknown>) {
    writeFile(join(dir, "Cargo.toml"), `[package]\nname = "${name}"\nversion = "0.1.0"\n[dependencies]\n${dependencies.join("\n")}\n`);
    writeJson(join(dir, "generated/rexc.json"), manifest);
  }

  /**
   * An app whose local module `scene` declares the service `Scene`, which `frame` provides: `frame` depends on
   * `scene`, so `scene` cannot depend on `frame`, and reaches it through the service.
   */
  function sceneApp(frameManifest: Record<string, unknown>, more: (app: string) => void = () => {}) {
    const app = makeTemp();
    writeJson(join(app, "package.json"), { name: "app" });
    writeModuleConfig(join(app, "modules/scene"), { crate: "crate" });
    crate(join(app, "modules/scene/crate"), "scene", [], { services: [service("Scene")], starts: [start("boot")] });
    writeModuleConfig(join(app, "modules/frame"), { crate: "crate" });
    crate(join(app, "modules/frame/crate"), "frame", ['scene = { version = "*" }'], frameManifest);
    more(app);
    return app;
  }

  const thrown = (run: () => unknown) => {
    try {
      run();
    } catch (error) {
      return error as { code?: string; message: string };
    }
    throw new Error("expected an error");
  };

  test("two crates that need each other: the provider is installed before anything else runs", () => {
    const app = sceneApp({ providers: [provider("FrameScene", "scene::Scene")], starts: [start("boot")] });
    const link = linkCrate(resolveModules(app));
    const libRs = link.files["src/lib.rs"]!;
    expect(libRs).toContain(`    // scene::Scene <- frame::FrameScene
    ok &= ::rexc::services::install::<dyn scene::Scene>(::std::boxed::Box::leak(
        ::std::boxed::Box::<frame::FrameScene>::default(),
    ));`);
    // Installs, then the hooks, the hooks of a crate after those of the crates it depends on.
    const order = ["::rexc::services::install", "let mut ok = install_services();", "scene::boot();", "frame::boot();"].map((text) => libRs.indexOf(text));
    expect(order).toEqual([...order].sort((a, b) => a - b));
    expect(order[0]).toBeGreaterThan(-1);
    // install_services() is the services alone, once, whether start() or the program calls it first.
    const alone = libRs.slice(libRs.indexOf("pub fn install_services() -> bool"), libRs.indexOf("fn run() -> bool"));
    expect(alone).toContain("*RESULT.get_or_init(install)");
    expect(alone).toContain("::rexc::services::install::<dyn scene::Scene>");
    expect(alone).not.toContain("boot();");
    const manifest = parseToml(link.files["Cargo.toml"]!) as Record<string, any>;
    expect(manifest.dependencies.rexc).toEqual({ package: "rexc", version: "*" });
    expect(Object.keys(manifest.patch["crates-io"])).toContain("rexc");
    expect(link.warnings).toEqual([]);
  });

  test("a provider's own crate is `crate`, and a crate reached only through dependencies is linked", () => {
    const app = makeTemp();
    writeJson(join(app, "package.json"), { name: "app" });
    writeModuleConfig(join(app, "modules/top"), { crate: "crate" });
    crate(join(app, "modules/top/crate"), "top", [
      'middle = { path = "../../../middle" }',
      'unused = { path = "../../../unused", optional = true }',
      'tool = { path = "../../../tool", optional = true }',
    ], {});
    writeFile(join(app, "modules/top/crate/Cargo.toml"), readFileSync(join(app, "modules/top/crate/Cargo.toml"), "utf8") + '[features]\ndefault = ["tool"]\n');
    crate(join(app, "middle"), "middle", ['deep = { path = "../deep" }'], {});
    crate(join(app, "deep"), "deep-scene", [], { services: [service("Scene")], providers: [provider("Local", "crate::Scene")] });
    crate(join(app, "tool"), "tool", [], { starts: [start("boot")] });
    crate(join(app, "unused"), "unused", [], { starts: [start("boot")] });
    const link = linkCrate(resolveModules(app));
    const manifest = parseToml(link.files["Cargo.toml"]!) as Record<string, any>;
    expect(Object.keys(manifest.dependencies).sort()).toEqual(["deep-scene", "rexc", "tool", "top"]);
    expect(link.files["src/lib.rs"]).toContain("::rexc::services::install::<dyn deep_scene::Scene>");
    expect(link.files["src/lib.rs"]).toContain("Box::<deep_scene::Local>::default()");
    expect(link.files["src/lib.rs"]).toContain("tool::boot();");
    expect(link.files["src/lib.rs"]).not.toContain("unused::boot");
  });

  test("a crate taken only under a target cfg is linked, checked and started under that cfg", () => {
    const app = makeTemp();
    writeJson(join(app, "package.json"), { name: "app" });
    writeModuleConfig(join(app, "modules/phone"), { crate: "crate" });
    crate(join(app, "modules/phone/crate"), "phone", ['shared = { path = "../../../shared" }'], {});
    writeFile(
      join(app, "modules/phone/crate/Cargo.toml"),
      readFileSync(join(app, "modules/phone/crate/Cargo.toml"), "utf8") +
        "[target.'cfg(target_os = \"android\")'.dependencies]\n" +
        'ice = { path = "../../../ice" }\nshared = { path = "../../../shared" }\n' +
        "[target.'cfg(target_vendor = \"apple\")'.dependencies]\nbroadcast = { path = \"../../../broadcast\" }\n",
    );
    // ice's service has a provider on Android alone: on Apple, where ice is not built, that is no REXC0504.
    crate(join(app, "ice"), "ice", [], {
      services: [service("Endpoint")],
      providers: [provider("AndroidEndpoint", "crate::Endpoint", ["android"])],
      starts: [start("boot")],
    });
    writeFile(join(app, "ice/Cargo.toml"), readFileSync(join(app, "ice/Cargo.toml"), "utf8") + "[target.'cfg(unix)'.dependencies]\nsocket = { path = \"../socket\" }\n");
    crate(join(app, "socket"), "socket", [], { starts: [start("open")] });
    crate(join(app, "broadcast"), "broadcast", [], { starts: [start("boot", { platforms: ["apple"] })] });
    crate(join(app, "shared"), "shared", [], { starts: [start("boot")] });
    const link = linkCrate(resolveModules(app));
    const manifest = parseToml(link.files["Cargo.toml"]!) as Record<string, any>;
    // Taken unconditionally by one table and under a cfg by another: unconditional.
    expect(Object.keys(manifest.dependencies).sort()).toEqual(["phone", "rexc", "shared"]);
    expect(manifest.target).toEqual({
      'cfg(target_os = "android")': { dependencies: { ice: { path: "../../ice" } } },
      'cfg(all(target_os = "android", unix))': { dependencies: { socket: { path: "../../socket" } } },
      'cfg(target_vendor = "apple")': { dependencies: { broadcast: { path: "../../broadcast" } } },
    });
    const libRs = link.files["src/lib.rs"]!;
    expect(libRs).toContain('    ::rexc::on_android! { #[cfg(target_os = "android")] { ok &= ::rexc::services::install::<dyn ice::Endpoint>(');
    expect(libRs).toContain('    ::rexc::on_android! { #[cfg(target_os = "android")] { ice::boot(); } }');
    expect(libRs).toContain('    ::rexc::on_android! { #[cfg(all(target_os = "android", unix))] { socket::open(); } }');
    expect(libRs).toContain('    ::rexc::on_apple! { #[cfg(target_vendor = "apple")] { broadcast::boot(); } }');
    expect(libRs).toContain("    shared::boot();");
    expect(link.warnings).toEqual([]);
    // The wasm library, checked for the web, builds none of them: no provider is missing there either.
    expect(linkCrate(resolveModules(app), { web: true }).warnings).toEqual([]);
  });

  test("REXC0504: a service with no provider names the service, the platform and the linked crates", () => {
    const app = sceneApp({});
    const error = thrown(() => linkCrate(resolveModules(app)));
    expect(error.code).toBe("REXC0504");
    expect(error.message).toContain("scene::Scene (modules/scene/crate/src/lib.rs) has no provider on android");
    expect(error.message).toContain("(frame, scene)");
    expect(error.message).toContain("#[rexc::service(optional)]");
    expect(verify(resolveModules(app)).map((p) => p.message).join("\n")).toContain("REXC0504");
    // A test library and the Node add-on link with mocks: a warning, and the call fails with ERR_REXC_NO_SERVICE.
    expect(linkCrate(resolveModules(app), { only: "scene" }).warnings.join("\n")).toContain("warning[REXC0504]");
    expect(linkCrate(resolveModules(app), { node: true }).warnings.join("\n")).toContain("warning[REXC0504]");
  });

  test("REXC0504 suggests an unlinked workspace crate that provides the service", () => {
    const app = sceneApp({}, (app) => {
      const rexc = join(import.meta.dirname, "../../../crates/rexc");
      writeFile(join(app, "Cargo.toml"), `[workspace]\nmembers = ["crates/room"]\n`);
      writeFile(join(app, "crates/room/src/lib.rs"), "");
      crate(join(app, "crates/room"), "room", [`rexc = { path = "${rexc}" }`], { providers: [provider("Room", "scene::Scene")] });
    });
    const error = thrown(() => linkCrate(resolveModules(app)));
    expect(error.code).toBe("REXC0504");
    expect(error.message).toContain('room (crates/room) provides it with room::Room, but the app does not link it: add "crates/room" to link.crates');
  });

  test("REXC0505: two providers on one platform name both", () => {
    const app = sceneApp({ providers: [provider("FrameScene", "scene::Scene"), provider("Other", "scene::Scene", ["apple"])] });
    const error = thrown(() => linkCrate(resolveModules(app)));
    expect(error.code).toBe("REXC0505");
    expect(error.message).toContain("service scene::Scene has 2 providers on apple: frame::FrameScene (modules/frame/crate/src/lib.rs) and frame::Other");
  });

  test("REXC0506: a provider of a service no linked crate declares names the crate it expected", () => {
    const app = sceneApp({ providers: [provider("FrameScene", "scene::Scene"), provider("Lost", "elsewhere::Missing")] });
    const error = thrown(() => linkCrate(resolveModules(app)));
    expect(error.code).toBe("REXC0506");
    expect(error.message).toContain("frame::Lost (modules/frame/crate/src/lib.rs) provides elsewhere::Missing");
    expect(error.message).toContain("a crate named elsewhere");
    const wrong = sceneApp({ providers: [provider("FrameScene", "scene::Scene"), provider("Lost", "scene::Sceen")] });
    expect(thrown(() => linkCrate(resolveModules(wrong))).message).toContain("crate scene declares no #[rexc::service] Sceen");
  });

  test("optional services and providers for one platform each are not errors, and each line is gated", () => {
    const app = sceneApp({
      services: [service("Telemetry", { optional: true }), service("Haptics", { platforms: ["android"] })],
      providers: [
        provider("AndroidScene", "scene::Scene", ["android"]),
        provider("AppleScene", "scene::Scene", ["apple"]),
        provider("Buzz", "crate::Haptics"),
      ],
      starts: [start("subscribe", { host: true }), start("vibrate", { platforms: ["android"] })],
    });
    const link = linkCrate(resolveModules(app));
    const libRs = link.files["src/lib.rs"]!;
    expect(libRs).toContain("    ::rexc::on_android! { ok &= ::rexc::services::install::<dyn scene::Scene>(");
    expect(libRs).toContain("    ::rexc::on_apple! { ok &= ::rexc::services::install::<dyn scene::Scene>(");
    // A provider on every platform of a service that is on Android only is installed there only.
    expect(libRs).toContain("    ::rexc::on_android! { ok &= ::rexc::services::install::<dyn frame::Haptics>(");
    expect(libRs).not.toContain("on_web! { ok &= ::rexc::services::install::<dyn frame::Haptics>");
    expect(libRs).toContain("    let host = ::rexc::has_host();");
    expect(libRs).toContain("    if host { frame::subscribe(); }");
    expect(libRs).toContain("    ::rexc::on_android! { frame::vibrate(); }");
    // The wasm library is checked for the web, where nothing provides Scene.
    expect(thrown(() => linkCrate(resolveModules(app), { web: true })).message).toContain("has no provider on web");
  });

  test("an app with no service, provider or start hook has nothing to install, and no dependency on rexc", () => {
    const app = makeTemp();
    writeJson(join(app, "package.json"), { name: "app" });
    writeModuleConfig(join(app, "modules/door"), { crate: "crate" });
    crate(join(app, "modules/door/crate"), "door", [], { modules: [{ name: "Door", kotlin: "a.Door", platforms: ["android"] }] });
    const link = linkCrate(resolveModules(app));
    const manifest = parseToml(link.files["Cargo.toml"]!) as Record<string, any>;
    expect(manifest.dependencies).toEqual({ door: { path: "../../modules/door/crate" } });
    expect(link.files["src/lib.rs"]).toContain(`pub fn install_services() -> bool {
    true // No linked crate provides a service.
}

fn run() -> bool {
    #[allow(unused_mut)]
    let mut ok = install_services();
    ok
}`);
  });

  test("verify reports a committed link crate that differs from what rexc writes", () => {
    const app = sceneApp({ providers: [provider("FrameScene", "scene::Scene")] });
    const resolution = resolveModules(app);
    expect(verify(resolution)).toEqual([]);
    writeLinkCrate(linkCrate(resolution), app);
    expect(verify(resolution)).toEqual([]);
    writeFile(join(app, ".rexc/link/src/lib.rs"), linkCrate(resolution).files["src/lib.rs"]!.replace(/ +ok &= ::rexc::services[^;]*;\n/, ""));
    expect(verify(resolution).map((p) => p.message)).toEqual([
      "differs from what rexc writes (.rexc/link/src/lib.rs): run rexc autolinking link and commit the result",
    ]);
  });
});

describe("verify", () => {
  test("passes on fixture apps and catches problems", () => {
    expect(verify(resolveModules(FIXTURE_APP))).toEqual([]);
    writeLinkCrate(linkCrate(resolveModules(FIXTURE_APP_OWNED)), FIXTURE_APP_OWNED);
    expect(verify(resolveModules(FIXTURE_APP_OWNED))).toEqual([]);
    writeLinkCrate(linkCrate(resolveModules(FIXTURE_APP_OWNED_WS)), FIXTURE_APP_OWNED_WS);
    expect(verify(resolveModules(FIXTURE_APP_OWNED_WS))).toEqual([]);

    const app = makeTemp();
    writeJson(join(app, "package.json"), {
      name: "app",
      dependencies: { "bad-mod": "*" },
    });
    writeJson(join(app, "node_modules/bad-mod/package.json"), {
      name: "bad-mod",
      version: "1.0.0",
      peerDependencies: { "@improvelabs/rexc": "^99.0.0" },
    });
    writeModuleConfig(join(app, "node_modules/bad-mod"), {
      crate: "crates/bad-mod",
      android: { project: "android" },
      apple: { podspec: "ios/Missing.podspec" },
    });
    writeFile(
      join(app, "node_modules/bad-mod/crates/bad-mod/Cargo.toml"),
      `[package]\nname = "bad-mod"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\nrexc = { git = "https://example.invalid/rexc" }\n`,
    );

    const problems = verify(resolveModules(app));
    expect(problems.length).toBe(4);
    expect(problems.map((p) => p.message).join("\n")).toContain("other than by name");
    expect(problems.map((p) => p.message).join("\n")).toContain("99.0.0");
    expect(problems.map((p) => p.message).join("\n")).toContain("no Android project");
    expect(problems.map((p) => p.message).join("\n")).toContain("no podspec");
  });
});

describe("new", () => {
  test("scaffolds a Rexc module package", () => {
    const dir = join(makeTemp(), "rexc-hello");
    const files = newModule(rexcPaths(), { dir, name: "@acme/hello", kotlinPackage: "com.acme.hello" });
    expect(files.length).toBeGreaterThan(5);
    expect(readFileSync(join(dir, "package.json"), "utf8")).toContain(`"name": "@acme/hello"`);
    expect(readFileSync(join(dir, "crates/hello/Cargo.toml"), "utf8")).toContain(`rexc = { version = "*" }`);
    expect(JSON.parse(readFileSync(join(dir, "expo-module.config.json"), "utf8")).rexc.crate).toBe("crates/hello");
    expect(readFileSync(join(dir, "android/build.gradle"), "utf8")).toContain(`namespace "com.acme.hello"`);
    expect(readFileSync(join(dir, "ios/Hello.swift"), "utf8")).toContain(`public final class Hello: HelloSpec`);
    expect(existsSync(join(dir, ".cargo/config.toml"))).toBe(false);
    expect(() => newModule(rexcPaths(), { dir })).toThrow(/not empty/);
  });
});

describe("workspace owner", () => {
  test("detects an enclosing workspace and builds from its root", () => {
    writeLinkCrate(linkCrate(resolveModules(FIXTURE_APP_OWNED_WS)), FIXTURE_APP_OWNED_WS);
    const resolution = resolveModules(FIXTURE_APP_OWNED_WS);
    const owner = resolution.ownerCrate!;
    const enclosing = findEnclosingWorkspace(owner);
    expect(enclosing?.rootDir).toBe(FIXTURE_APP_OWNED_WS);
    const root = appOwnedBuildRoot(resolution, linkCrate(resolution));
    expect(root.dir).toBe(FIXTURE_APP_OWNED_WS);
    expect(root.workspacePackage).toBe("rexc-fixture-owned-ws");
  });

  test("detects the enclosing workspace when cargo metadata prints more than 1 MiB", () => {
    // A large workspace's `cargo metadata --no-deps` passes Node's default 1 MiB spawnSync buffer
    // (VRCode's reached 1.1 MB); detection then fell back to the synthetic workspace.
    writeLinkCrate(linkCrate(resolveModules(FIXTURE_APP_OWNED_WS)), FIXTURE_APP_OWNED_WS);
    const resolution = resolveModules(FIXTURE_APP_OWNED_WS);
    const bin = makeTemp();
    const cargo = join(bin, "cargo");
    const realCargo = spawnSync("sh", ["-c", "command -v cargo"], { encoding: "utf8" }).stdout.trim();
    const padding = join(bin, "padding");
    writeFileSync(padding, " ".repeat(2 * 1024 * 1024));
    writeFileSync(
      cargo,
      `#!/bin/sh\nif [ "$1" = metadata ]; then "${realCargo}" "$@" || exit $?; cat "${padding}"; exit 0; fi\nexec "${realCargo}" "$@"\n`,
    );
    chmodSync(cargo, 0o755);
    const previous = process.env.CARGO;
    process.env.CARGO = cargo;
    try {
      expect(findEnclosingWorkspace(resolution.ownerCrate!)?.rootDir).toBe(FIXTURE_APP_OWNED_WS);
    } finally {
      if (previous === undefined) delete process.env.CARGO;
      else process.env.CARGO = previous;
    }
  });

  test("standalone app-owned owner still uses the synthetic workspace", () => {
    writeLinkCrate(linkCrate(resolveModules(FIXTURE_APP_OWNED)), FIXTURE_APP_OWNED);
    const resolution = resolveModules(FIXTURE_APP_OWNED);
    expect(findEnclosingWorkspace(resolution.ownerCrate!)).toBeUndefined();
    const root = appOwnedBuildRoot(resolution, linkCrate(resolution));
    expect(root.dir).toBe(join(FIXTURE_APP_OWNED, ".rexc"));
  });
});

describe("rust-build helpers", () => {
  test("androidEnv sets NDK toolchain and 16 KB page flag", () => {
    const ndk = makeTemp("fake-ndk-");
    const hostTag = process.platform === "darwin" ? "darwin-x86_64" : process.platform === "win32" ? "windows-x86_64" : "linux-x86_64";
    const bin = join(ndk, "toolchains/llvm/prebuilt", hostTag, "bin");
    mkdirSync(bin, { recursive: true });
    const clang = join(bin, `aarch64-linux-android24-clang${process.platform === "win32" ? ".cmd" : ""}`);
    writeFileSync(clang, "");
    chmodSync(clang, 0o755);

    const env = androidEnv(ndk, "arm64-v8a", 24);
    expect(env.CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER).toBe(clang);
    expect(env.CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS).toContain("max-page-size=16384");
    expect(env.CC_aarch64_linux_android).toBe(clang);
  });

  test("appleBuildFromXcode reads Xcode environment", () => {
    const build = appleBuildFromXcode(
      { PLATFORM_NAME: "iphonesimulator", ARCHS: "arm64 x86_64", CONFIGURATION: "Release" },
      "/tmp/out",
    );
    expect(build).toEqual({ sdk: "iphonesimulator", archs: ["arm64", "x86_64"], profile: "release", out: "/tmp/out" });
  });

  test("an Apple build clears every other platform's deployment target, which clang refuses to mix", () => {
    const xcode = {
      IPHONEOS_DEPLOYMENT_TARGET: "18.0",
      MACOSX_DEPLOYMENT_TARGET: "27.2",
      TVOS_DEPLOYMENT_TARGET: "27.2",
      XROS_DEPLOYMENT_TARGET: "27.2",
      ANDROID_DEPLOYMENT_TARGET: "21.0",
      PLATFORM_NAME: "iphoneos",
    };
    expect(strayDeploymentTargets("iphoneos", xcode).sort()).toEqual([
      "ANDROID_DEPLOYMENT_TARGET",
      "MACOSX_DEPLOYMENT_TARGET",
      "TVOS_DEPLOYMENT_TARGET",
      "XROS_DEPLOYMENT_TARGET",
    ]);
    expect(strayDeploymentTargets("macosx", xcode)).not.toContain("MACOSX_DEPLOYMENT_TARGET");
  });
});

describe("CLI", () => {
  test("Node generates the scaffold, checks it and rejects stale TypeScript", () => {
    const dir = join(makeTemp(), "native-example");
    newModule(rexcPaths(), { dir });
    const run = (command: string) => spawnSync("node", [REXC_CLI, command], { cwd: dir, encoding: "utf8" });
    const generated = run("generate");
    expect(generated.status, generated.stderr).toBe(0);
    expect(run("check").status).toBe(0);
    const file = join(dir, "src/generated/NativeExample.gen.ts");
    expect(readFileSync(file, "utf8")).toContain("hello");
    writeFileSync(file, "// stale");
    expect(run("check").status).toBe(1);
  }, 120_000);

  test("rexc explain includes autolinking codes", () => {
    expect(explainAutolinking("REXC0501")).toContain("before rexc_autolink::start()");
    expect(explainAutolinking("REXC0502")).toContain("Cargo workspace");
    const out = spawnSync("bun", [REXC_CLI, "explain", "REXC0503"], { encoding: "utf8" });
    expect(out.status).toBe(0);
    expect(out.stdout).toContain("Android-only");
  });

  test("rexc autolinking resolve and verify work under bun", () => {
    const res = spawnSync("bun", [REXC_CLI, "autolinking", "resolve", "--project", FIXTURE_APP, "--json"], {
      encoding: "utf8",
    });
    expect(res.status, res.stderr).toBe(0);
    const parsed = JSON.parse(res.stdout) as { modules: { name: string }[] };
    expect(parsed.modules.map((m) => m.name)).toEqual(["rexc-fixture-clock", "rexc-fixture-greeter"]);

    const ver = spawnSync("bun", [REXC_CLI, "autolinking", "verify", "--project", FIXTURE_APP, "--skip-codegen"], {
      encoding: "utf8",
    });
    expect(ver.status, ver.stderr).toBe(0);

    const owned = spawnSync("bun", [REXC_CLI, "autolinking", "resolve", "--project", FIXTURE_APP_OWNED, "--json"], {
      encoding: "utf8",
    });
    expect(owned.status, owned.stderr).toBe(0);
    const ownedJson = JSON.parse(owned.stdout) as { link: { ownership: string; shippedLibrary: string } };
    expect(ownedJson.link.ownership).toBe("app");
    expect(ownedJson.link.shippedLibrary).toBe("rexc_fixture_owned");

    const outDir = join(makeTemp(), "cli-mod");
    const created = spawnSync("bun", [REXC_CLI, "new", outDir, "--name", "cli-mod"], { encoding: "utf8" });
    expect(created.status, created.stderr).toBe(0);
    expect(JSON.parse(readFileSync(join(outDir, "expo-module.config.json"), "utf8")).rexc.crate).toBe("crates/cli-mod");
  });
});

describe("codegen --all", () => {
  const crate = (name: string) =>
    `[package]\nname = "${name}"\nversion = "0.1.0"\nedition = "2021"\npublish = false\n\n[dependencies]\nrexc = { version = "*" }\n`;
  const record = (name: string, fields: string) =>
    `/// A record.\n#[derive(Debug, Clone, PartialEq, rexc::Record)]\npub struct ${name} {\n${fields}}\n`;

  /**
   * An app whose Cargo workspace holds: the crate of a local module (also listed in link.crates), an app crate from
   * link.crates, a type-only crate nested inside the module's crate that neither names, a constants-only crate, a
   * crate with only plain non-exported constants, a crate that depends on rexc and declares nothing, and a binary-only
   * crate that depends on rexc.
   */
  function workspaceApp(): string {
    const app = makeTemp("rexc-all-crates-");
    const alpha = "modules/alpha/crates/alpha";
    writeJson(join(app, "package.json"), {
      name: "rexc-all-crates-fixture",
      private: true,
      rexc: { link: { crates: ["crates/app-types", alpha] } },
    });
    writeFile(
      join(app, "Cargo.toml"),
      `[workspace]\nresolver = "2"\nmembers = ["${alpha}", "${alpha}/nested/shapes", "crates/app-types", "crates/const-only", "crates/plain-const", "crates/plain", "crates/tool"]\n`,
    );
    writeJson(join(app, "modules/alpha/package.json"), { name: "alpha", version: "0.1.0" });
    writeModuleConfig(join(app, "modules/alpha"), { crate: "crates/alpha" });
    writeFile(join(app, alpha, "Cargo.toml"), crate("alpha"));
    writeFile(join(app, alpha, "src/lib.rs"), record("Alpha", "    pub count: i64,\n"));
    writeFile(join(app, alpha, "nested/shapes/Cargo.toml"), crate("shapes"));
    writeFile(join(app, alpha, "nested/shapes/src/lib.rs"), record("Point", "    pub x: f64,\n"));
    writeFile(join(app, "crates/app-types/Cargo.toml"), crate("app-types"));
    writeFile(join(app, "crates/app-types/src/lib.rs"), record("Theme", "    pub name: String,\n"));
    writeFile(join(app, "crates/const-only/Cargo.toml"), crate("const-only"));
    writeFile(
      join(app, "crates/const-only/src/lib.rs"),
      "#[rexc::constant(typescript)]\npub const MAX_ITEMS: u32 = 10;\n",
    );
    writeFile(join(app, "crates/plain-const/Cargo.toml"), crate("plain-const"));
    writeFile(join(app, "crates/plain-const/src/lib.rs"), "pub const PLAIN_ITEMS: u32 = 1;\n");
    writeFile(join(app, "crates/plain/Cargo.toml"), crate("plain"));
    writeFile(join(app, "crates/plain/src/lib.rs"), "pub fn plain() -> i32 {\n    1\n}\n");
    writeFile(join(app, "crates/tool/Cargo.toml"), crate("tool"));
    writeFile(join(app, "crates/tool/src/main.rs"), "fn main() {}\n");
    return app;
  }

  test("covers every workspace crate that declares Rexc items, once each", () => {
    const app = workspaceApp();
    const shapes = join(app, "modules/alpha/crates/alpha/nested/shapes");
    // Log every rexc-codegen and cargo metadata run, to see which crates --all reaches and at what cost.
    const logs = makeTemp();
    const log = join(logs, "codegen.log");
    const cargoLog = join(logs, "cargo.log");
    const wrapper = join(logs, "rexc-codegen");
    writeFileSync(wrapper, `#!/bin/sh\necho "$PWD $*" >> "${log}"\nexec "${findCodegen(rexcPaths())}" "$@"\n`);
    chmodSync(wrapper, 0o755);
    const cargo = join(logs, "cargo");
    const realCargo = spawnSync("sh", ["-c", "command -v cargo"], { encoding: "utf8" }).stdout.trim();
    writeFileSync(cargo, `#!/bin/sh\n[ "$1" = metadata ] && echo "$PWD" >> "${cargoLog}"\nexec "${realCargo}" "$@"\n`);
    chmodSync(cargo, 0o755);
    const rexc = (...args: string[]) => {
      const started = performance.now();
      const result = spawnSync("node", [REXC_CLI, ...args], {
        cwd: app,
        encoding: "utf8",
        env: { ...process.env, REXC_CODEGEN: wrapper, CARGO: cargo },
      });
      console.log(`rexc ${args.join(" ")}: ${Math.round(performance.now() - started)} ms`);
      return result;
    };
    /** Each rexc-codegen run since the last call, as the crate directories it was given. */
    const runs = () => {
      const lines = existsSync(log) ? readFileSync(log, "utf8").trim().split("\n") : [];
      rmSync(log, { force: true });
      return lines.map((line) => {
        const [cwd, ...words] = line.split(" ");
        return words.flatMap((word, i) =>
          words[i - 1] === "--manifest-path" || words[i - 1] === "--declared-manifest"
            ? [realpathSync(dirname(resolve(cwd!, word)))]
            : [],
        );
      });
    };
    const metadataRuns = () => {
      const count = existsSync(cargoLog) ? readFileSync(cargoLog, "utf8").trim().split("\n").length : 0;
      rmSync(cargoLog, { force: true });
      return count;
    };

    // Fresh outputs for the four crates that declare something, each generated on its own.
    for (const dir of ["modules/alpha/crates/alpha", "crates/app-types", shapes, "crates/const-only"]) {
      const generated = rexc("generate", dir);
      expect(generated.status, generated.stderr).toBe(0);
    }
    runs();
    metadataRuns();
    const clean = rexc("check", "--all", "--project", ".");
    expect(clean.status, clean.stderr).toBe(0);
    // One batched rexc-codegen for both named crates and those found in the workspace; cargo metadata runs once to
    // find them and once in rexc-codegen, as every crate is in one workspace.
    const processes = runs();
    expect(processes).toHaveLength(1);
    expect(metadataRuns()).toBe(2);
    const checked = processes.flat();
    // The module crate is also in link.crates and in the workspace: it is checked once.
    expect(checked.filter((dir) => dir.endsWith("/alpha"))).toHaveLength(1);
    expect(new Set(checked).size).toBe(checked.length);

    // The nested type-only, constants-only, and app crates change and go stale: all three are named.
    writeFile(join(shapes, "src/lib.rs"), record("Point", "    pub x: f64,\n    pub y: f64,\n"));
    writeFile(join(app, "crates/app-types/src/lib.rs"), record("Theme", "    pub name: String,\n    pub dark: bool,\n"));
    writeFile(join(app, "crates/const-only/src/lib.rs"), "#[rexc::constant(typescript)]\npub const MAX_ITEMS: u32 = 12;\n");
    const stale = rexc("check", "--all", "--project", ".");
    expect(stale.status).not.toBe(0);
    expect(stale.stderr).toContain("error[REXC0402]: `shapes`");
    expect(stale.stderr).toContain("error[REXC0402]: `app_types`");
    expect(stale.stderr).toContain("error[REXC0402]: `const_only`");
    expect(checked).toContain(realpathSync(shapes));
    expect(checked).toContain(realpathSync(join(app, "crates/const-only")));

    const staleVerify = rexc("autolinking", "verify", "--project", ".");
    expect(staleVerify.status).not.toBe(0);
    expect(staleVerify.stderr).toContain("error[REXC0402]: `const_only`");

    const fixed = rexc("generate", "--all", "--project", ".");
    expect(fixed.status, fixed.stderr).toBe(0);
    expect(fixed.stdout).toContain("wrote modules/alpha/crates/alpha/nested/shapes/generated/typescript/types.gen.ts");
    expect(fixed.stdout).toContain("wrote crates/const-only/generated/typescript/constants.gen.ts");
    expect(readFileSync(join(shapes, "generated/typescript/types.gen.ts"), "utf8")).toContain("y: number");
    expect(readFileSync(join(app, "crates/const-only/generated/typescript/constants.gen.ts"), "utf8")).toContain(
      "export const MAX_ITEMS = 12;",
    );
    runs();
    const after = rexc("check", "--all", "--project", ".");
    expect(after.status, after.stderr).toBe(0);
    const afterVerify = rexc("autolinking", "verify", "--project", ".");
    expect(afterVerify.status, afterVerify.stderr).toBe(0);

    // Crates with nothing declared (or only plain non-exported consts) are passed over quietly and get no generated folder.
    expect(after.stderr).toBe("");
    expect(existsSync(join(app, "crates/plain-const/generated"))).toBe(false);
    expect(existsSync(join(app, "crates/plain/generated"))).toBe(false);
    expect(existsSync(join(app, "crates/tool/generated"))).toBe(false);
  }, 300_000);
});

test("the link crate optimizes on several cores, except for the web, where size matters more", () => {
  const app = makeTemp("rexc-link-profile-");
  writeJson(join(app, "package.json"), { name: "link-profile-app" });
  const release = (options: { web?: boolean; node?: boolean }) => {
    const manifest = parseToml(linkCrate(resolveModules(app), options).files["Cargo.toml"]!) as {
      profile: { release: Record<string, unknown> };
    };
    return manifest.profile.release;
  };
  expect(release({})).toEqual({ "opt-level": 3, lto: "thin", "codegen-units": 16 });
  expect(release({ node: true })).toEqual({ "opt-level": 3, lto: "thin", "codegen-units": 16 });
  expect(release({ web: true })).toEqual({ "opt-level": 3, lto: "fat", "codegen-units": 1 });
});

test("tracked crate directories match their [package] name", () => {
  const repo = resolve(import.meta.dirname, "../../..");
  const manifests = spawnSync("git", ["ls-files", "*Cargo.toml"], { cwd: repo, encoding: "utf8" }).stdout
    .trim()
    .split("\n")
    .filter(Boolean);
  const violations: string[] = [];
  for (const file of manifests) {
    if (file.startsWith("floors/")) continue;
    const manifest = join(repo, file);
    const toml = parseToml(readFileSync(manifest, "utf8")) as { package?: { name?: string } };
    const name = toml.package?.name;
    if (typeof name !== "string") continue;
    const folder = basename(dirname(manifest));
    if (folder !== name) violations.push(`${file} ([package] name = ${name})`);
  }
  expect(violations).toEqual([]);
});

describe("Bun in place of Node", () => {
  /** A folder with these commands alone, each writing its name to `log` before it does anything else. */
  function commands(log: string, names: string[]): string {
    const bin = join(makeTemp(), "bin");
    for (const name of names) {
      writeFile(join(bin, name), `#!/bin/sh\necho ${name} >> "${log}"\nexec "${process.execPath}" "$@"\n`);
      chmodSync(join(bin, name), 0o755);
    }
    return bin;
  }

  test("rexc-bun is the rexc command, and needs no Node", () => {
    const log = join(makeTemp(), "log");
    const run = spawnSync(resolve(import.meta.dirname, "../bin/rexc-bun.ts"), ["explain", "REXC0502"], {
      encoding: "utf8",
      env: { PATH: `${commands(log, ["bun"])}:/usr/bin:/bin` },
    });
    expect(run.status, run.stderr).toBe(0);
    expect(run.stdout).toContain("Cargo workspace");
    expect(readFileSync(log, "utf8").trim()).toBe("bun");
  });

  test.skipIf(process.platform !== "darwin")("CocoaPods starts what the app's package.json says", () => {
    const hook = resolve(import.meta.dirname, "../apple/rexc_modules.rb");
    const runtime = (config: unknown, env: Record<string, string> = {}) => {
      const app = makeTemp();
      writeJson(join(app, "package.json"), { name: "app", ...(config === undefined ? {} : { rexc: config }) });
      const script = `require ARGV[0]; print Rexc::Autolinking.find_node(ARGV[1])`;
      const run = spawnSync("/usr/bin/ruby", ["-e", script, hook, app], { encoding: "utf8", env: { PATH: "/usr/bin:/bin", ...env } });
      expect(run.status, run.stderr).toBe(0);
      return basename(run.stdout);
    };
    expect(runtime(undefined)).toBe("node");
    expect(runtime({ runtime: "node" })).toBe("node");
    expect(runtime({ runtime: "bun" })).toBe("bun");
    expect(runtime({ runtime: "bun" }, { REXC_NODE: "/opt/node" })).toBe("node");
    // Xcode's build phase has another PATH, so it gets the whole path.
    const bin = commands(join(makeTemp(), "log"), ["bun"]);
    const found = spawnSync("/usr/bin/ruby", ["-e", "require ARGV[0]; print Rexc::Autolinking.find_bun", hook], {
      encoding: "utf8",
      env: { PATH: `${bin}:/usr/bin:/bin` },
    });
    expect(found.stdout).toBe(join(bin, "bun"));
  });

  test("the runtime is Node unless the app says Bun, and nothing else", () => {
    const app = makeTemp();
    const read = (rexc: unknown) => (writeJson(join(app, "package.json"), { name: "app", rexc }), readAppConfig(app).runtime);
    expect(read({})).toBe("node");
    expect(read({ runtime: "bun" })).toBe("bun");
    expect(() => read({ runtime: "deno" })).toThrow("runtime");
  });
});

describe("custom Rust entry paths", () => {
  test("owner crate with [lib] path = '+.rs' passes verify and reports custom libPath when missing", () => {
    const app = makeTemp("rexc-custom-owner-");
    writeJson(join(app, "package.json"), {
      name: "custom-owner-app",
      rexc: {
        link: {
          owner: "owner",
          dir: ".rexc/link",
        },
      },
    });
    writeFile(
      join(app, "owner/Cargo.toml"),
      `[package]
name = "owner"
version = "0.1.0"
edition = "2021"

[lib]
path = "+.rs"
crate-type = ["cdylib", "staticlib"]

[dependencies]
rexc-link = { path = "../.rexc/link" }

[workspace]
`,
    );

    const ownerMissing = readCrate(join(app, "owner"));
    expect(ownerMissing.libPath).toBe("+.rs");
    expect(crateSourceDir(ownerMissing)).toBe(join(app, "owner"));

    const missingProblems = verify(resolveModules(app));
    expect(missingProblems.some((p) => p.message === "owner crate has no +.rs")).toBe(true);

    writeFile(
      join(app, "owner/+.rs"),
      `pub fn init() {
    rexc_link::start();
}
`,
    );
    const okProblems = verify(resolveModules(app));
    expect(okProblems).toEqual([]);
  });

  test("definingCrate resolves imported objects from crates with [lib] path = '+.rs' and skips non-source dirs", () => {
    const root = makeTemp("rexc-custom-objects-");
    const watchDir = join(root, "watch-crate");
    const appDir = join(root, "app-crate");

    writeFile(
      join(watchDir, "Cargo.toml"),
      `[package]
name = "watch-crate"
version = "0.1.0"
edition = "2021"

[lib]
path = "+.rs"
`,
    );
    writeFile(join(watchDir, "+.rs"), "pub struct Watch;\n");

    writeFile(
      join(appDir, "Cargo.toml"),
      `[package]
name = "app-crate"
version = "0.1.0"
edition = "2021"

[lib]
path = "+.rs"

[dependencies]
watch-crate = { path = "../watch-crate" }
`,
    );
    writeFile(join(appDir, "+.rs"), "mod rexc;\n");
    writeFile(join(appDir, "rexc.rs"), "use watch_crate::Watch;\n");
    // Decoys in exempt paths that would falsely look like local definitions if scanned.
    writeFile(join(appDir, "build.rs"), "struct Watch;\n");
    writeFile(join(appDir, "tests/fake.rs"), "struct Watch;\n");
    writeFile(join(appDir, "__tests__/fake.rs"), "struct Watch;\n");
    writeFile(join(appDir, "generated/fake.rs"), "struct Watch;\n");
    writeFile(join(appDir, "nested/Cargo.toml"), "[package]\nname = \"nested\"\nversion = \"0.1.0\"\n");
    writeFile(join(appDir, "nested/lib.rs"), "struct Watch;\n");

    const declaring = readCrate(appDir);
    const defining = definingCrate(declaring, "Watch");
    expect(defining?.package).toBe("watch-crate");
    expect(defining?.lib).toBe("watch_crate");
  });

  test("custom link.entry generates Cargo.toml with [lib].path and writes the entry file there", () => {
    const app = makeTemp("rexc-custom-link-entry-");
    writeJson(join(app, "package.json"), {
      name: "custom-link-entry-app",
      rexc: {
        link: {
          dir: ".rexc/link",
          entry: "+.rs",
        },
      },
    });

    const resolution = resolveModules(app);
    expect(resolution.config.link.entry).toBe("+.rs");
    const link = linkCrate(resolution);
    expect(link.files["Cargo.toml"]).toContain('path = "+.rs"');
    expect(link.files["+.rs"]).toContain("pub fn start() -> bool");
    expect(link.files["src/lib.rs"]).toBeUndefined();

    writeLinkCrate(link, app);
    expect(existsSync(join(app, ".rexc/link/+.rs"))).toBe(true);
    expect(existsSync(join(app, ".rexc/link/src/lib.rs"))).toBe(false);
    expect(verify(resolution)).toEqual([]);
  });

  test("isLinkCrateStale detects missing, outdated, and broken path entries; ensureLinkCrates regenerates and touches mtimes", async () => {
    const app = makeTemp("rexc-link-stale-");
    writeJson(join(app, "package.json"), { name: "link-stale-app" });

    expect(isLinkCrateStale(app)).toBe(true);

    const first = ensureLinkCrates(app);
    expect(first.updated).toBe(true);
    expect(first.dirs).toHaveLength(2);
    expect(existsSync(join(app, ".rexc/link/Cargo.toml"))).toBe(true);
    expect(existsSync(join(app, ".rexc/node/link/Cargo.toml"))).toBe(true);
    expect(isLinkCrateStale(app)).toBe(false);

    // Second call is a no-op.
    const second = ensureLinkCrates(app);
    expect(second.updated).toBe(false);
    expect(second.dirs).toEqual([]);

    // Touching package.json marks the link crate stale until ensureLinkCrates refreshes it.
    await new Promise((r) => setTimeout(r, 20));
    writeJson(join(app, "package.json"), { name: "link-stale-app", description: "updated" });
    expect(isLinkCrateStale(app)).toBe(true);
    const third = ensureLinkCrates(app);
    expect(third.updated).toBe(true);
    expect(isLinkCrateStale(app)).toBe(false);

    // A dangling path dependency makes the manifest stale even with a newer mtime.
    const nodeManifest = join(app, ".rexc/node/link/Cargo.toml");
    writeFile(
      nodeManifest,
      readFileSync(nodeManifest, "utf8") + '\n[dependencies.missing]\npath = "../../does-not-exist"\n',
    );
    expect(isLinkCrateStale(app)).toBe(true);
  });

  test("autolinking link --all --if-stale writes both link crates", () => {
    const app = makeTemp("rexc-link-cli-all-");
    writeJson(join(app, "package.json"), { name: "link-cli-all-app" });
    const result = spawnSync(
      process.execPath,
      [REXC_CLI, "autolinking", "link", "--project", app, "--all", "--if-stale"],
      { encoding: "utf8" },
    );
    expect(result.status).toBe(0);
    expect(existsSync(join(app, ".rexc/link/Cargo.toml"))).toBe(true);
    expect(existsSync(join(app, ".rexc/node/link/Cargo.toml"))).toBe(true);
  });
});
