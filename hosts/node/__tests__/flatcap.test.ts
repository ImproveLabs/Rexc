// Flatcap packages: the modules of one generated crate, each autolinked as the crate it would be alone. The same app is
// written both ways, and has to link the same.
import { afterAll, afterEach, beforeAll, describe, expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import { parse as parseToml } from "smol-toml";
import {
  clearCrateCache,
  codegenCrates,
  ensureLinkCrates,
  findCodegen,
  isLinkCrateStale,
  linkCrate,
  readCrate,
  resolutionJson,
  resolveModules,
  rexcPaths,
  verify,
} from "../src/autolinking/index.ts";
import { definingCrate } from "../src/autolinking/objects.ts";

const REXC_CLI = resolve(import.meta.dirname, "../bin/rexc.ts");

const temps: string[] = [];
function makeTemp(): string {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "rexc-flatcap-test-")));
  temps.push(dir);
  return dir;
}

function writeFile(path: string, content: string) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, content);
}
const writeJson = (path: string, value: unknown) => writeFile(path, JSON.stringify(value, null, 2) + "\n");

interface Package {
  /** Its name as a crate; its folder is under `packages/`. */
  name: string;
  path: string;
  /** The packages it lists, by crate name. */
  uses?: string[];
  /** Those it lists for one target. */
  target?: Record<string, string[]>;
  optional?: string[];
  features?: Record<string, string[]>;
  /** Its files. `{super}` leads to what a crate has at its root, `{to}` to another package. */
  files: Record<string, string>;
}

const PACKAGES: Package[] = [
  {
    name: "acme_scene",
    path: "acme/scene",
    uses: ["acme_scene__lib_watch"],
    optional: ["acme_tool"],
    features: { default: ["extras"], extras: ["dep:acme_tool"] },
    target: { 'cfg(target_os = "android")': ["acme_ice"] },
    files: {
      "+.rs": "mod scene;\npub use scene::*;\n#[rexc::start]\npub fn boot() {}\n",
      "scene.rs": `use {to}acme_scene__lib_watch::Watch;
#[rexc::service]
pub trait Stage: Send + Sync {}
pub struct Scene;
#[rexc::module]
impl Scene { pub fn watch() -> Watch { Watch } }
`,
    },
  },
  {
    name: "acme_scene__lib_watch",
    path: "acme/scene/_lib/watch",
    files: { "+.rs": "pub struct Watch;\n#[rexc::object]\nimpl Watch { pub fn cancel(&self) {} }\n" },
  },
  {
    name: "acme_ice",
    path: "acme/ice",
    files: {
      "+.rs": `#[rexc::service]
pub trait Endpoint: Send + Sync {}
#[derive(Default)]
pub struct Local;
#[rexc::provide(android)]
impl {super}::Endpoint for Local {}
#[rexc::start]
pub fn boot() {}
`,
    },
  },
  { name: "acme_tool", path: "acme/tool", files: { "+.rs": "#[rexc::start]\npub fn boot() {}\n" } },
  {
    name: "acme_frame",
    path: "acme/frame",
    uses: ["acme_scene"],
    optional: ["acme_frame__lib_trace"],
    features: { default: ["acme_frame__lib_trace"] },
    files: {
      "+.rs": "mod stage;\npub use stage::*;\n",
      "stage.rs": `use {to}acme_scene::Stage;
#[derive(Default)]
pub struct FrameStage;
#[rexc::provide]
impl Stage for FrameStage {}
#[rexc::start(host)]
pub fn subscribe() {}
`,
    },
  },
  { name: "acme_frame__lib_trace", path: "acme/frame/_lib/trace", files: { "+.rs": "#[rexc::start]\npub fn trace() {}\n" } },
  { name: "acme_sound", path: "acme/sound", files: { "+.rs": "#[rexc::start]\npub fn mute() {}\n" } },
  { name: "acme_other", path: "acme/other", files: { "+.rs": "#[rexc::start]\npub fn never() {}\n" } },
];

const SETTINGS = `[workspace.metadata.rexc]
typescript-dir = "."
typescript-file = "-{name}.ts"
manifest-dir = "."
manifest-file = "-rexc.json"
`;
const module = (name: string) => name.replace(/_+/g, "_");
const byName = (name: string) => PACKAGES.find((p) => p.name === name)!;
const npm = (p: Package) => `@-/${p.path.replaceAll("/", ".")}`;

/** What both apps have: the config of the module `acme_scene`, a crate of the app's own that is linked too. */
function app(dir: string, { shell, to }: { shell: string; to: string }) {
  writeJson(join(dir, "package.json"), {
    name: "app",
    private: true,
    rexc: { autolinking: { localModules: "packages/acme" }, link: { crates: ["packages/acme/frame", "native/shell"] } },
  });
  writeJson(join(dir, "packages/acme/scene/expo-module.config.json"), { rexc: { crate: "." } });
  writeFile(
    join(dir, "native/shell/Cargo.toml"),
    `[package]\nname = "app-shell"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\nrexc = "*"\n${shell}`,
  );
  writeFile(
    join(dir, "native/shell/src/lib.rs"),
    `use ${to}acme_scene${to ? "" : "_"}_lib_watch::Watch;
pub struct Shell;
#[rexc::module]
impl Shell { pub fn watch() -> Watch { Watch } }
`,
  );
}

/** The app with a crate for each package. */
function crateApp(): string {
  const dir = makeTemp();
  const members = [...PACKAGES.map((p) => `packages/${p.path}`), "native/shell"];
  writeFile(join(dir, "Cargo.toml"), `[workspace]\nresolver = "2"\nmembers = ${JSON.stringify(members)}\n\n${SETTINGS}`);
  for (const p of PACKAGES) {
    const folder = join(dir, "packages", p.path);
    const line = (name: string, optional = false) =>
      `${name} = { path = "${relative(folder, join(dir, "packages", byName(name).path))}"${optional ? ", optional = true" : ""} }\n`;
    const targets = Object.entries(p.target ?? {}).map(
      ([cfg, names]) => `[target.'${cfg}'.dependencies]\n${names.map((name) => line(name)).join("")}`,
    );
    const features = Object.entries(p.features ?? {}).map(([name, on]) => `${name} = ${JSON.stringify(on)}\n`);
    writeFile(
      join(folder, "Cargo.toml"),
      `[package]\nname = "${p.name}"\nversion = "0.1.0"\nedition = "2021"\n\n[lib]\npath = "+.rs"\n\n[dependencies]\nrexc = "*"\n` +
        `${(p.uses ?? []).map((name) => line(name)).join("")}${(p.optional ?? []).map((name) => line(name, true)).join("")}` +
        `${targets.join("")}[features]\n${features.join("")}`,
    );
    for (const [file, text] of Object.entries(p.files)) {
      writeFile(join(folder, file), text.replaceAll("{super}", "crate").replaceAll("{to}", ""));
    }
  }
  const path = (name: string) => `../../packages/${byName(name).path}`;
  app(dir, {
    shell: `acme_scene__lib_watch = { path = "${path("acme_scene__lib_watch")}" }\nacme_sound = { path = "${path("acme_sound")}" }\n`,
    to: "",
  });
  return dir;
}

/** The app with the packages as Flatcap has them: modules of the crate `acme`. */
function flatcapApp(): string {
  const dir = makeTemp();
  writeFile(
    join(dir, "Cargo.toml"),
    `[workspace]\nresolver = "2"\nmembers = ["packages", "packages/-apps", "native/shell"]\n\n[workspace.dependencies]\n` +
      `rexc = "*"\nacme = { package = "acme-apps", path = "packages/-apps" }\n\n${SETTINGS}`,
  );
  let listed = "";
  let modules = "";
  const features: string[] = [];
  for (const p of PACKAGES) {
    const folder = join(dir, "packages", p.path);
    const list = (names: string[] = []) => Object.fromEntries(names.map((name) => [npm(byName(name)), "workspace:*"]));
    const targets = Object.entries(p.target ?? {}).map(([cfg, names]) => [cfg, { dependencies: list(names) }]);
    writeJson(join(folder, "package.json"), {
      name: npm(p),
      cargo: {
        dependencies: {
          rexc: "catalog:",
          ...list(p.uses),
          ...Object.fromEntries((p.optional ?? []).map((name) => [npm(byName(name)), { version: "workspace:*", optional: true }])),
        },
        target: Object.fromEntries(targets),
        // A feature names a package by its crate name, or by its own.
        features: { ...p.features, ...(p.features?.extras ? { extras: ["dep:@-/acme.tool"] } : {}) },
      },
    });
    const uses = [...(p.uses ?? []), ...Object.values(p.target ?? {}).flat()];
    writeFile(join(folder, "-packages.rs"), uses.map((name) => `use crate::${module(name)}${module(name) === name ? "" : ` as ${name}`};\n`).join(""));
    for (const [file, text] of Object.entries(p.files)) {
      const at = file === "+.rs" ? "self" : "super";
      const own = text.replaceAll("{super}", at).replaceAll("{to}", `${at}::`);
      writeFile(join(folder, file), `${file === "+.rs" ? 'include!("-packages.rs");\n' : ""}${own}`);
    }
    listed += `${module(p.name)} = { name = "${npm(p)}", path = "${p.path}" }\n`;
    modules += `#[path = "${p.path}/+.rs"]\npub mod ${module(p.name)};\n`;
    features.push(module(p.name), ...(p.features?.default ? [`${module(p.name)}+default`] : []));
  }
  const crate = (name: string, tables: string) => `[package]\nname = "${name}"\nversion = "0.1.0"\nedition = "2021"\n\n[lib]\npath = "-lib.rs"\n\n${tables}`;
  writeFile(join(dir, "packages/Cargo.toml"), crate("acme", `[package.metadata.flatcap]\n${listed}\n[dependencies]\nrexc = { version = "*", optional = true }\n`));
  writeFile(join(dir, "packages/-lib.rs"), modules);
  const switches = features.map((feature) => (feature.includes("+") ? `"${feature}" = []\n` : `${feature} = []\n`)).join("");
  writeFile(join(dir, "packages/-apps/Cargo.toml"), crate("acme-apps", `[features]\n${switches}`));
  writeFile(join(dir, "packages/-apps/-lib.rs"), "");
  app(dir, {
    shell: `acme = { workspace = true, features = ["acme_scene_lib_watch"] }\n\n[features]\ndefault = ["acme/acme_sound"]\n`,
    to: "acme::",
  });
  return dir;
}

/** The same with `crate.split`: Flatcap also gives each package a crate, which has it behind a feature. */
function splitFlatcapApp(): string {
  const dir = flatcapApp();
  const shared = join(dir, "packages/Cargo.toml");
  let manifest = readFileSync(shared, "utf8");
  for (const p of PACKAGES) {
    const name = module(p.name);
    const crate = `acme-package-${name}`;
    const folder = join(dir, "packages/-crates", name);
    writeFile(
      join(folder, "Cargo.toml"),
      `[package]\nname = "${crate}"\nversion = "0.1.0"\nedition = "2021"\n\n[lib]\nname = "acme"\npath = "-lib.rs"\n\n` +
        `[features]\n${name} = ["dep:rexc"]\n\n[dependencies]\nrexc = { version = "*", optional = true }\n`,
    );
    writeFile(join(folder, "-lib.rs"), `#[cfg(feature = "${name}")]\n#[path = "../../${p.path}/+.rs"]\npub mod ${name};\n`);
    manifest = manifest.replace(`path = "${p.path}" }`, `path = "${p.path}", crate = "${crate}" }`);
  }
  writeFileSync(shared, manifest);
  const root = join(dir, "Cargo.toml");
  writeFileSync(root, readFileSync(root, "utf8").replace('"packages/-apps"', '"packages/-apps", "packages/-crates/*"'));
  return dir;
}

function rexc(cwd: string, ...args: string[]) {
  return spawnSync("node", [REXC_CLI, ...args], {
    cwd,
    encoding: "utf8",
    env: { ...process.env, REXC_CODEGEN: findCodegen(rexcPaths()) },
  });
}

describe("Flatcap packages", () => {
  let crates: string;
  let packages: string;
  beforeAll(() => {
    crates = crateApp();
    packages = flatcapApp();
    for (const dir of [crates, packages]) {
      const generated = rexc(dir, "generate", "--all", "--project", ".");
      expect(generated.status, generated.stderr).toBe(0);
    }
  }, 300_000);
  afterEach(clearCrateCache);
  afterAll(() => {
    for (const dir of temps.splice(0)) rmSync(dir, { recursive: true, force: true });
  });

  test("are generated for as the crates they were", () => {
    const covered = (dir: string) => codegenCrates(resolveModules(dir)).map((crate) => relative(dir, crate.dir)).sort();
    expect(covered(packages)).toEqual(covered(crates));
    expect(covered(packages)).toEqual([...PACKAGES.map((p) => `packages/${p.path}`), "native/shell"].sort());
    for (const dir of covered(packages)) {
      const manifest = (app: string) => readFileSync(join(app, dir, "-rexc.json"), "utf8");
      expect(manifest(packages)).toBe(manifest(crates).replaceAll("__lib_", "_lib_"));
    }
    // A package on its own: in its folder, by its folder, and by its manifest.
    const watch = join(packages, "packages/acme/scene/_lib/watch");
    for (const [cwd, args] of [[watch, []], [packages, [watch]], [packages, [join(watch, "package.json")]]] as const) {
      const checked = rexc(cwd, "check", ...args);
      expect(checked.status, checked.stderr).toBe(0);
    }
    const trace = join(packages, "packages/acme/frame/_lib/trace");
    writeFileSync(join(trace, "-rexc.json"), readFileSync(join(trace, "-rexc.json"), "utf8").replace('"trace"', '"old"'));
    const stale = rexc(trace, "check");
    expect(stale.status).not.toBe(0);
    expect(stale.stderr).toContain("error[REXC0402]: `acme_frame_lib_trace`");
    expect(rexc(trace, "generate").status).toBe(0);
  }, 120_000);

  test("are generated for once when Flatcap splits them into crates", () => {
    const split = splitFlatcapApp();
    const covered = codegenCrates(resolveModules(split)).map((crate) => relative(split, crate.dir)).sort();
    expect(covered).toEqual([...PACKAGES.map((p) => `packages/${p.path}`), "native/shell"].sort());
    const generated = rexc(split, "generate", "--all", "--project", ".");
    expect(generated.status, generated.stderr).toBe(0);
    for (const p of PACKAGES) {
      const manifest = (app: string) => readFileSync(join(app, "packages", p.path, "-rexc.json"), "utf8");
      expect(manifest(split)).toBe(manifest(packages));
    }
  }, 120_000);

  test("link what the crates they were do", () => {
    for (const options of [{}, { node: true }, { web: true }, { only: "@-/acme.scene" }]) {
      const files = (dir: string, only = options.only) => linkCrate(resolveModules(dir), { ...options, only }).files;
      const now = files(packages);
      // A crate app's module has no package.json here, so it is named after its folder.
      const before = files(crates, options.only && "scene");
      expect(now["src/lib.rs"]!.replaceAll("acme::acme_", "acme_")).toBe(before["src/lib.rs"]!.replaceAll("__lib_", "_lib_"));
    }
    const link = linkCrate(resolveModules(packages));
    const manifest = parseToml(link.files["Cargo.toml"]!) as Record<string, any>;
    // One dependency for all of them, with a package's default features where it has any.
    expect(manifest.dependencies).toEqual({
      acme: {
        package: "acme-apps",
        path: "../../packages/-apps",
        features: ["acme_frame", "acme_frame+default", "acme_frame_lib_trace", "acme_scene", "acme_scene+default", "acme_scene_lib_watch", "acme_sound", "acme_tool"],
      },
      "app-shell": { path: "../../native/shell" },
      rexc: { package: "rexc", version: "*", features: ["js"] },
    });
    expect(manifest.target).toEqual({
      'cfg(target_os = "android")': {
        dependencies: { acme: { package: "acme-apps", path: "../../packages/-apps", features: ["acme_ice"] } },
      },
    });
    const libRs = link.files["src/lib.rs"]!;
    expect(libRs).toContain("pub use acme::acme_frame;\npub use acme::acme_scene;\npub use app_shell;\n");
    expect(libRs).toContain("::rexc::js::register(&[&acme::acme_scene::Scene::REXC_JS, &app_shell::Shell::REXC_JS])");
    expect(libRs).toContain("&acme::acme_scene_lib_watch::Watch::REXC_WEB");
    expect(libRs).toContain(`install::<dyn acme::acme_scene::Stage>(::std::boxed::Box::leak(
        ::std::boxed::Box::<acme::acme_frame::FrameStage>::default(),`);
    expect(libRs).toContain('::rexc::on_android! { #[cfg(target_os = "android")] { ok &= ::rexc::services::install::<dyn acme::acme_ice::Endpoint>(');
    expect(libRs).toContain('#[cfg(target_os = "android")] { acme::acme_ice::boot(); }');
    for (const call of ["acme::acme_tool::boot();", "acme::acme_frame_lib_trace::trace();", "acme::acme_sound::mute();"]) expect(libRs).toContain(call);
    expect(libRs).not.toContain("acme_other");
    expect(link.warnings).toEqual([]);
  });

  test("are read with their module's name, their package.json and what they take", () => {
    const at = (path: string) => join(packages, "packages/acme", path);
    const scene = readCrate(at("scene"));
    expect(scene).toMatchObject({
      manifest: at("scene/package.json"),
      package: "acme_scene",
      lib: "acme_scene",
      rustPath: "acme::acme_scene",
      libPath: "+.rs",
      rexc: { named: true, features: [] },
      rustModules: ["Scene"],
    });
    expect(scene.linked.paths).toEqual([at("scene/_lib/watch"), at("tool"), at("ice")]);
    expect([...scene.linked.cfg.keys()]).toEqual([at("ice")]);
    expect(readCrate(join(packages, "native/shell")).linked.paths).toEqual([at("scene/_lib/watch"), at("sound")]);
    expect(definingCrate(scene, "Watch")?.lib).toBe("acme_scene_lib_watch");
    expect(resolutionJson(resolveModules(packages)).modules[0]!.crate).toEqual({ dir: at("scene"), package: "acme_scene", lib: "acme_scene" });
    expect(verify(resolveModules(packages))).toEqual([]);
  });

  test("a link crate is stale when a package it takes is gone or gets default features", () => {
    expect(ensureLinkCrates(packages).updated).toBe(true);
    expect(isLinkCrateStale(packages)).toBe(false);
    const manifest = join(packages, "packages/-apps/Cargo.toml");
    const text = readFileSync(manifest, "utf8");
    for (const [from, to] of [["acme_tool = []\n", ""], ["acme_tool = []\n", 'acme_tool = []\n"acme_tool+default" = []\n'], ['"acme_scene+default" = []\n', ""]] as const) {
      writeFileSync(manifest, text.replace(from, to));
      expect(isLinkCrateStale(packages)).toBe(true);
    }
    writeFileSync(manifest, text.replace("acme_other = []\n", ""));
    expect(isLinkCrateStale(packages)).toBe(false);
    writeFileSync(manifest, text);
    rmSync(join(packages, ".rexc"), { recursive: true });
  });

  test("errors name the package's manifest, and what a package cannot be", () => {
    const appConfig = join(packages, "package.json");
    const text = readFileSync(appConfig, "utf8");
    writeFileSync(appConfig, text.replace('"link": {', '"link": { "owner": "packages/acme/tool",'));
    expect(() => resolveModules(packages)).toThrow("link.owner: packages/acme/tool is a Flatcap package");
    writeFileSync(appConfig, text);

    const frame = join(packages, "packages/acme/frame/package.json");
    const own = readFileSync(frame, "utf8");
    writeFileSync(frame, own.replace('"rexc": "catalog:"', '"rexc": { "path": "../rexc" }'));
    clearCrateCache();
    expect(verify(resolveModules(packages)).map((problem) => problem.where)).toEqual(["packages/acme/frame/package.json"]);
    writeFileSync(frame, own);

    writeJson(join(packages, "packages/acme/new/package.json"), { name: "@-/acme.new", cargo: {} });
    expect(() => readCrate(join(packages, "packages/acme/new"))).toThrow("run flatcap generate");
    const shared = join(packages, "packages/Cargo.toml");
    const listed = readFileSync(shared, "utf8");
    writeFileSync(shared, listed.replace('name = "@-/acme.tool", path = "acme/tool"', "metadata = {}"));
    clearCrateCache();
    expect(() => readCrate(join(packages, "packages/acme/scene"))).toThrow("does not say the name and path of acme_tool");
    writeFileSync(shared, listed);
    expect(existsSync(join(packages, "packages/acme/tool/Cargo.toml"))).toBe(false);
  });
});
