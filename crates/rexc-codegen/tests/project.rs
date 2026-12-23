//! The project reader on crates laid out on disk.

use rexc_codegen::project;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What makes a crate a Rexc crate: codegen reads a path dependency only when it depends on `rexc`.
const REXC_DEPENDENCY: &str = "rexc = \"*\"\n";

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rexc-codegen-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_path_dependency_that_is_a_proc_macro_crate_is_skipped() {
    let dir = scratch("proc-macro-dependency");
    write(
        &dir.join("door-derive/Cargo.toml"),
        "[package]\nname = \"door-derive\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\nproc-macro = true\n\n[workspace]\n",
    );
    write(&dir.join("door-derive/src/lib.rs"), "");
    write(
        &dir.join("door/Cargo.toml"),
        "[package]\nname = \"door\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ndoor-derive = { path = \"../door-derive\" }\n\n[workspace]\n",
    );
    write(
        &dir.join("door/src/lib.rs"),
        "#[rexc::module(kotlin = \"a.DoorModule\")]\npub trait Door {\n    fn open(&self, wide: bool) -> bool;\n}\n",
    );
    let project = project::read(&dir.join("door/Cargo.toml")).unwrap();
    assert_eq!(project.declarations.modules[0].name, "Door");
    assert!(project.dependencies.is_empty());
    // The crate itself still needs a library.
    let error = project::read(&dir.join("door-derive/Cargo.toml")).err().unwrap();
    assert!(error.contains("error[REXC0403]") && error.contains("no library target"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_crate_found_in_a_workspace_is_generated_only_when_it_declares_something() {
    let dir = scratch("declared-only");
    let package = |name: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    write(&dir.join("Cargo.toml"), "[workspace]\nmembers = [\"plain\", \"tool\", \"shapes\"]\n");
    write(&dir.join("plain/Cargo.toml"), &package("plain"));
    write(&dir.join("plain/src/lib.rs"), "pub fn plain() -> i32 {\n    1\n}\n");
    write(&dir.join("tool/Cargo.toml"), &package("tool"));
    write(&dir.join("tool/src/main.rs"), "fn main() {}\n");
    write(&dir.join("shapes/Cargo.toml"), &format!("{}[dependencies]\n{REXC_DEPENDENCY}", package("shapes")));
    write(&dir.join("shapes/src/lib.rs"), "#[derive(rexc::Record)]\npub struct Point {\n    pub x: f64,\n}\n");
    project::share_metadata();
    for crate_dir in ["plain", "tool"] {
        let manifest = dir.join(crate_dir).join("Cargo.toml");
        assert_eq!(project::generate_declared(&manifest, false).unwrap(), None, "{crate_dir}");
        assert!(!dir.join(crate_dir).join("generated").exists(), "{crate_dir}");
    }
    // Named, a crate with nothing declared still gets its manifest, and one with no library is an error.
    let error = project::generate(&dir.join("tool/Cargo.toml"), true).unwrap_err();
    assert!(error.contains("no library target"), "{error}");
    let shapes = dir.join("shapes/Cargo.toml");
    let written = project::generate_declared(&shapes, false).unwrap().unwrap();
    assert!(written.contains(&"generated/typescript/types.gen.ts".to_string()), "{written:?}");
    assert_eq!(project::generate_declared(&shapes, true).unwrap(), Some(vec![]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_constants_only_crate_is_generated_only_when_it_exports_constants() {
    let dir = scratch("declared-only-constants");
    let package = |name: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    write(&dir.join("Cargo.toml"), "[workspace]\nmembers = [\"plain_const\", \"exported_const\"]\n");
    write(&dir.join("plain_const/Cargo.toml"), &package("plain_const"));
    write(&dir.join("plain_const/src/lib.rs"), "pub const PLAIN: u32 = 1;\n");
    write(
        &dir.join("exported_const/Cargo.toml"),
        &format!("{}[dependencies]\n{REXC_DEPENDENCY}", package("exported_const")),
    );
    write(&dir.join("exported_const/src/lib.rs"), "#[rexc::constant(typescript)]\npub const MAX_ITEMS: u32 = 10;\n");
    project::share_metadata();

    let plain_manifest = dir.join("plain_const/Cargo.toml");
    assert_eq!(project::generate_declared(&plain_manifest, false).unwrap(), None);
    assert!(!dir.join("plain_const/generated").exists());

    let exported_manifest = dir.join("exported_const/Cargo.toml");
    let written = project::generate_declared(&exported_manifest, false).unwrap().unwrap();
    assert!(written.contains(&"generated/typescript/constants.gen.ts".to_string()), "{written:?}");
    assert_eq!(project::generate_declared(&exported_manifest, true).unwrap(), Some(vec![]));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_path_dependency_that_does_not_depend_on_rexc_is_not_read() {
    let dir = scratch("not-rexc");
    // Declarations without `rexc` would not compile; the generator does not open the crate to find them.
    write(
        &dir.join("hinge/Cargo.toml"),
        "[package]\nname = \"hinge\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    write(&dir.join("hinge/src/lib.rs"), "#[derive(rexc::Record)]\npub struct Hinge {\n    pub angle: f64,\n}\n");
    write(
        &dir.join("door/Cargo.toml"),
        &format!(
            "[package]\nname = \"door\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{REXC_DEPENDENCY}\
             hinge = {{ path = \"../hinge\" }}\n\n[workspace]\n"
        ),
    );
    write(
        &dir.join("door/src/lib.rs"),
        "#[rexc::module(kotlin = \"a.DoorModule\")]\npub trait Door {\n    fn swing(&self) -> bool;\n}\n",
    );
    assert!(project::read(&dir.join("door/Cargo.toml")).unwrap().dependencies.is_empty());
    // Once it depends on `rexc`, it is.
    write(
        &dir.join("hinge/Cargo.toml"),
        &format!("[package]\nname = \"hinge\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{REXC_DEPENDENCY}\n[workspace]\n"),
    );
    let names: Vec<String> =
        project::read(&dir.join("door/Cargo.toml")).unwrap().dependencies.iter().map(|d| d.name.clone()).collect();
    assert_eq!(names, ["hinge"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_path_dependency_is_read_once_and_only_as_a_normal_dependency() {
    let dir = scratch("dependency-kinds");
    let types = "#[derive(rexc::Record)]\npub struct Hinge {\n    pub angle: f64,\n}\n";
    for (name, source) in
        [("hinge", types), ("frame", "#[derive(rexc::Record)]\npub struct Frame {\n    pub width: f64,\n}\n")]
    {
        write(
            &dir.join(format!("{name}/Cargo.toml")),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{REXC_DEPENDENCY}\n[workspace]\n"),
        );
        write(&dir.join(format!("{name}/src/lib.rs")), source);
    }
    write(
        &dir.join("door/Cargo.toml"),
        "[package]\nname = \"door\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nhinge = { path = \"../hinge\" }\n\n[dev-dependencies]\nhinge = { path = \"../hinge\", features = [] }\nframe = { path = \"../frame\" }\n\n[workspace]\n",
    );
    write(
        &dir.join("door/src/lib.rs"),
        "#[rexc::module(kotlin = \"a.DoorModule\")]\npub trait Door {\n    fn swing(&self, hinge: &Hinge) -> bool;\n}\n",
    );
    let project = project::read(&dir.join("door/Cargo.toml")).unwrap();
    let names: Vec<&str> = project.dependencies.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["hinge"]);
    project::files(&project).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn registration_lists_each_package_s_modules_and_every_apple_module() {
    let dir = scratch("registration");
    write(
        &dir.join("door_bell/Cargo.toml"),
        "[package]\nname = \"door_bell\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    write(
        &dir.join("door_bell/src/lib.rs"),
        "#[rexc::module(kotlin = \"a.DoorModule\", swift = \"Door\")]\npub trait Door {\n    fn open(&self) -> bool;\n}\n\n\
         #[rexc::module(kotlin = \"b.BellModule\")]\npub trait Bell {\n    fn ring(&self);\n}\n\n\
         #[rexc::module(kotlin = \"a.LockModule\", swift = \"Lock\", rs)]\npub trait Lock {\n    fn turn(&self);\n}\n",
    );
    let files = project::files(&project::read(&dir.join("door_bell/Cargo.toml")).unwrap()).unwrap();
    let a = &files["kotlin/a/DoorBellModules.kt"];
    assert!(a.contains("package a\n"), "{a}");
    assert!(a.contains("    implementing<DoorSpec>(DoorModule::class.java),\n    implementing<LockSpec>(LockModule::class.java),\n"), "{a}");
    assert!(!a.contains("BellSpec"), "{a}");
    assert!(files["kotlin/b/DoorBellModules.kt"].contains("    implementing<BellSpec>(BellModule::class.java),\n  )"));
    let swift = &files["swift/DoorBellModules.swift"];
    assert!(swift.contains("    [\n      _rexcVTable_Door(),\n      _rexcVTable_Lock(),\n    ]\n"), "{swift}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rexc_json_holds_each_member_s_text_and_the_fingerprint_the_specs_pin() {
    let dir = scratch("rexc-json");
    let manifest = door(
        &dir,
        "kotlin-package = \"a\"",
        "#[derive(rexc::Record)]\npub struct Size {\n    pub width: i32,\n}\n\n\
         #[rexc::module(kotlin = \"a.DoorModule\", swift = \"Door\")]\npub trait Door {\n    \
         fn open(&self, size: Size) -> bool;\n    #[rexc(get, set)]\n    fn width(&self) -> i32;\n    \
         #[rexc(android, rs)]\n    fn lock(&self);\n}\n",
    );
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    let text = &files["rexc.json"];
    assert!(text.lines().nth(1).unwrap().contains("Generated by Rexc from door (src). Do not edit."), "{text}");
    let json: serde_json::Value = serde_json::from_str(text).unwrap();
    let door = &json["modules"][0];
    assert_eq!(door["kotlin"], "a.DoorModule");
    assert_eq!(door["platforms"], serde_json::json!(["android", "apple"]));
    let open = &door["members"][0];
    assert_eq!(open["text"], "(Size{width:i32})->bool");
    assert_eq!(open["parameters"], serde_json::json!([{ "name": "size", "swiftType": "Size" }]));
    assert_eq!(open["swiftReturnType"], "Bool");
    let fingerprint = open["fingerprint"].as_str().unwrap();
    assert!(files["kotlin/a/DoorSpec.kt"].contains(fingerprint), "{}", files["kotlin/a/DoorSpec.kt"]);
    assert!(files["swift/DoorSpec.swift"].contains(fingerprint), "{}", files["swift/DoorSpec.swift"]);
    assert_eq!(door["members"][1]["setter"]["text"], "(i32)->()");
    let lock = &door["members"][2];
    assert_eq!((lock["rs"].as_bool(), &lock["platforms"]), (Some(true), &serde_json::json!(["android"])));
    assert!(lock.get("parameters").is_none());
    assert_eq!(
        json["types"][0],
        serde_json::json!({
            "fields": [{ "name": "width", "swiftType": "Int32" }],
            "kind": "record", "layout": "Size{width:i32}", "name": "Size"
        })
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn swift_keywords_in_fields_only_need_backticks_in_swift() {
    let dir = scratch("swift-names");
    let record = |fields: &str| {
        format!(
            "#[derive(rexc::Record)]\npub struct Latch {{\n{fields}}}\n\n\
             #[rexc::module(swift = \"Door\")]\npub trait Door {{\n    fn latch(&self) -> Latch;\n}}\n"
        )
    };
    let manifest = door(&dir, "", &record("    pub open: bool,\n    pub some: bool,\n    pub any: bool,\n"));
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(swift_types(&files).unwrap().contains("var open: Bool"), "{}", swift_types(&files).unwrap());
    let source = record("    pub extension: bool,\n    pub r#as: i32,\n");
    let manifest = door(&dir, "", &source);
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(swift_types(&files).unwrap().contains("var `extension`: Bool"));
    assert!(swift_types(&files).unwrap().contains("var `as`: Int32"));
    let source = source.replace("swift = \"Door\"", "kotlin = \"a.DoorModule\"");
    let manifest = door(&dir, "", &source);
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(files["kotlin/a/Types.kt"].contains("val extension: Boolean"));
    assert!(files["kotlin/a/Types.kt"].contains("val `as`: Int"));
    assert!(swift_types(&files).is_none());
    let manifest =
        door(&dir, "swift-dir = \"SwiftTypes\"", "#[derive(rexc::Record)] pub struct Latch { extension: bool }");
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(swift_types(&files).unwrap().contains("var `extension`: Bool"));
    assert!(!files.keys().any(|path| path.starts_with("kotlin/")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn typescript_leaves_out_what_javascript_cannot_call_or_carry() {
    let dir = scratch("typescript");
    write(
        &dir.join("hinge/Cargo.toml"),
        "[package]\nname = \"hinge\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nrex = { package = \"rexc\", version = \"*\" }\n\n[workspace]\n",
    );
    write(
        &dir.join("hinge/src/lib.rs"),
        "#[derive(rexc::Record)]\npub struct Hinge {\n    pub angle_degrees: f64,\n}\n",
    );
    write(
        &dir.join("door/Cargo.toml"),
        "[package]\nname = \"door\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nhinge = { path = \"../hinge\" }\n\n[workspace]\n",
    );
    write(
        &dir.join("door/src/lib.rs"),
        r#"#[derive(rexc::Union)]
pub enum Knock {
    Once,
    Times(i32),
}

/// JavaScript can't tell `Maybe(None)` from nothing.
#[derive(rexc::Union)]
pub enum Muffled {
    Maybe(Option<i32>),
}

/// A door.
#[rexc::module(kotlin = "a.DoorModule", swift = "Door")]
pub trait Door {
    /// Swings it.
    fn swing(&self, hinge: &Hinge, knocks: &[Option<Knock>]) -> Option<Knock>;
    #[rexc(android)]
    async fn slam(&self, at: i64);
    #[rexc(rs)]
    fn muffle(&self, muffled: &Muffled);
    #[rexc(get, set)]
    fn open(&self) -> bool;
    #[rexc(event)]
    fn knocked(payload: Knock);
    #[rexc(event)]
    fn closed();
}

#[rexc::module(kotlin = "a.LockModule", rs)]
pub trait Lock {
    fn turn(&self);
}
"#,
    );
    let files = project::files(&project::read(&dir.join("door/Cargo.toml")).unwrap()).unwrap();
    assert!(!files.contains_key("typescript/Lock.gen.ts"));
    assert_eq!(
        files["typescript/Door.gen.ts"],
        r#"// Generated by Rexc from door::Door (src/lib.rs). Do not edit.
import type { Hinge, Knock } from "./types.gen";

/** The events of `Door`, by name, for `addListener`. */
export type DoorEvents = {
  knocked: (event: Knock) => void;
  closed: () => void;
};

/** A door. */
export type DoorModule = {
  /** Swings it. */
  swing(hinge: Hinge, knocks: (Knock | null)[]): Knock | null;
  /**
   * Android only: `undefined` on Apple.
   * An `i64` crosses as a JavaScript number: values past 2^53 lose precision.
   */
  slam?(at: number): Promise<void>;
  open: boolean;
  /** Listens to one of `DoorEvents`, until `remove()`. */
  addListener<E extends keyof DoorEvents>(event: E, listener: DoorEvents[E]): { remove(): void };
};

/** JavaScript's name for `Door`: `requireNativeModule<DoorModule>(Door.name)`. */
export const Door = { name: "Door" } as const;
"#
    );
    assert_eq!(
        files["typescript/types.gen.ts"],
        r#"// Generated by Rexc from door (src). Do not edit.

/**
 * JavaScript passes a case as its value: a case with none is its name, a case of one value that
 * value, a case of several an object of them.
 */
export type Knock =
  | "once"
  | number;

export type Hinge = {
  angleDegrees: number;
};
"#
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_module_split_across_crates_generates_what_one_crate_does() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/crates");
    let (dependency, dependent) = (crates.join("rexc-dependency-fixture"), crates.join("rexc-dependent-fixture"));
    // The same declarations in one crate, under the dependent crate's name.
    let dir = scratch("split-module");
    let rexc = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rexc");
    write(
        &dir.join("Cargo.toml"),
        &format!(
            "[package]\nname = \"rexc-dependent-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nrexc = {{ path = {:?} }}\n\n[workspace]\n",
            rexc.display().to_string()
        ),
    );
    let read = |crate_dir: &Path, file: &str| std::fs::read_to_string(crate_dir.join(file)).unwrap();
    write(&dir.join("src/lib.rs"), &read(&dependent, "src/lib.rs"));
    let mut source = read(&dependency, "src/rexc.rs");
    source.push('\n');
    source.extend(
        read(&dependent, "src/rexc.rs")
            .lines()
            .filter(|line| !line.starts_with("use rexc_dependency_fixture"))
            .map(|line| format!("{line}\n")),
    );
    write(&dir.join("src/rexc.rs"), &source);
    let split = project::files(&project::read(&dependent.join("Cargo.toml")).unwrap()).unwrap();
    let single = project::files(&project::read(&dir.join("Cargo.toml")).unwrap()).unwrap();

    // Every file is the single crate's, except that the wrapper of the dependency's object is that crate's file.
    let wrapper = "typescript/Watch.gen.web.ts";
    let imported = r#""../../../rexc-dependency-fixture/generated/typescript/Watch.gen.web.ts""#;
    let expected: BTreeMap<String, String> = single
        .iter()
        .filter(|(path, _)| path.as_str() != wrapper)
        .map(|(path, text)| (path.clone(), text.replace(r#""./Watch.gen.web.ts""#, imported)))
        .collect();
    assert_eq!(split, expected);
    let owner = project::files(&project::read(&dependency.join("Cargo.toml")).unwrap()).unwrap();
    assert_eq!(owner[wrapper], single[wrapper].replace("rexc_dependent_fixture", "rexc_dependency_fixture"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A crate named `door` in `dir` with `metadata` under `[package.metadata.rexc]` and `source` as its library.
fn door(dir: &Path, metadata: &str, source: &str) -> PathBuf {
    let manifest = dir.join("door/Cargo.toml");
    write(
        &manifest,
        &format!(
            "[package]\nname = \"door\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.rexc]\n{metadata}\n\n\
             [workspace]\n"
        ),
    );
    write(&dir.join("door/src/lib.rs"), source);
    manifest
}

#[test]
fn the_generator_s_own_checks_name_the_declaration_and_the_fix() {
    let dir = scratch("generator-diagnostics");
    let error = |metadata: &str, source: &str| {
        let manifest = door(&dir, metadata, source);
        project::read(&manifest).and_then(|p| project::files(&p)).err().unwrap_or_else(|| panic!("no error: {source}"))
    };
    let hinge = "#[derive(rexc::Record)]\npub struct Hinge {\n    pub angle: f64,\n}\n";
    let cases = [
        (
            "REXC0202",
            "`Door::open`",
            error("", "#[rexc::module(kotlin = \"a.DoorModule\")]\npub trait Door {\n    fn open(&self) -> Option<Hinge>;\n}\n"),
        ),
        (
            "REXC0202",
            "`Frame.hinge`",
            error("", "#[derive(rexc::Record)]\npub struct Frame {\n    pub hinge: Hinge,\n}\n"),
        ),
        (
            "REXC0301",
            "`door::Hinge`",
            error("", &format!("{hinge}\nmod more {{\n#[derive(rexc::Enum)]\npub enum Hinge {{ Left }}\n}}\n")),
        ),
        (
            "REXC0401",
            "`Hinge`",
            error(
                "",
                &format!(
                    "{hinge}\n#[rexc::module(kotlin = \"a.DoorModule\")]\npub trait Door {{\n    fn open(&self, h: &Hinge);\n}}\n\n\
                     #[rexc::module(kotlin = \"b.BellModule\")]\npub trait Bell {{\n    fn ring(&self, h: &Hinge);\n}}\n"
                ),
            ),
        ),
        ("REXC0403", "[package.metadata.rexc]`", error("kotlin-pakage = \"a\"", hinge)),
        ("REXC0403", "[package.metadata.rexc]`", error("kotlin-dir = 1", hinge)),
    ];
    for (code, place, message) in cases {
        assert!(message.starts_with(&format!("error[{code}]: ")), "expected {code}: {message}");
        assert!(message.contains(place), "expected {place}: {message}");
        assert!(message.contains("\n   = help: "), "no help: {message}");
        assert!(rexc_decl::codes::describe(code).is_some(), "{code} has no description");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn check_names_the_stale_files_and_the_declarations_that_changed_them() {
    let dir = scratch("stale");
    let manifest =
        door(&dir, "", "#[rexc::module(kotlin = \"a.DoorModule\")]\npub trait Door {\n    fn open(&self) -> bool;\n}\n");
    project::generate(&manifest, false).unwrap();
    project::generate(&manifest, true).unwrap();
    write(
        &dir.join("door/src/lib.rs"),
        "#[rexc::module(kotlin = \"a.DoorModule\")]\npub trait Door {\n    fn open(&self, wide: bool) -> bool;\n}\n",
    );
    let error = project::generate(&manifest, true).err().unwrap();
    assert!(error.starts_with("error[REXC0402]: `door`: "), "{error}");
    assert!(error.contains("\n  generated/android/kotlin/a/DoorSpec.kt (Door::open)\n"), "{error}");
    assert!(error.contains("\n   = help: run `rexc-codegen generate"), "{error}");
    // `--package` finds a member of the workspace its manifest names.
    assert_eq!(
        project::manifest_of(&manifest, "door").unwrap().canonicalize().unwrap(),
        manifest.canonicalize().unwrap()
    );
    assert!(project::manifest_of(&manifest, "bell").unwrap_err().contains("error[REXC0403]"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recursive_union_and_regular_sample_types_compile_with_tsc() {
    let dir = scratch("typescript-recursion");
    let manifest = door(
        &dir,
        "",
        r#"
#[derive(rexc::Union)]
pub enum Value {
    Empty,
    Fields { entries: std::collections::HashMap<String, Value> },
}

#[rexc::module(swift = "Door")]
pub trait Door {
    fn read(&self) -> Value;
}
"#,
    );
    project::generate(&manifest, false).unwrap();
    let output = dir.join("door/generated/typescript");
    assert!(std::fs::read_to_string(output.join("types.gen.ts")).unwrap().contains("{ [key: string]: Value }"));
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let local_tsc = repo.join("hosts/node/node_modules/.bin/tsc");
    let tsc = std::env::var_os("TSC").unwrap_or_else(|| {
        if local_tsc.is_file() {
            local_tsc.into_os_string()
        } else {
            "tsc".into()
        }
    });
    let status = std::process::Command::new(tsc)
        .args(["--ignoreConfig", "--noEmit", "--strict", "--target", "ES2022"])
        .arg(output.join("Door.gen.ts"))
        .arg(repo.join("crates/rexc-android-mocks/generated/typescript/RexcTest.gen.ts"))
        .output()
        .expect("TypeScript is required for this test: install the Node host dependencies or set TSC");
    assert!(
        status.status.success(),
        "{}{}",
        String::from_utf8_lossy(&status.stdout),
        String::from_utf8_lossy(&status.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn conditional_rexc_attributes_and_unresolved_nested_fields_are_errors() {
    let dir = scratch("conditional-declarations");
    for (source, declaration) in [
        ("#[cfg_attr(feature = \"x\", derive(rexc::Enum))] pub enum Mode { Ready }", "Mode"),
        ("#[cfg_attr(feature = \"x\", cfg_attr(feature = \"y\", derive(Clone, rexc::Enum)))] pub enum Mode { Ready }", "Mode"),
        ("#[cfg_attr(feature = \"x\", rexc::module(swift = \"Door\"))] pub trait Door { fn open(&self); }", "Door"),
        ("#[rexc::module(swift = \"Door\")] pub trait Door { #[cfg_attr(feature = \"x\", rexc(get))] fn open(&self) -> bool; }", "Door::open"),
        ("#[derive(rexc::Record)] pub struct Frame { #[cfg(feature = \"x\")] width: i32 }", "Frame.width"),
        ("#[cfg(feature = \"x\")] mod hidden { #[derive(rexc::Enum)] pub enum Mode { Ready } }
           #[rexc::module(swift = \"Door\")] pub trait Door { fn mode(&self) -> Mode; }", "hidden::Mode"),
    ] {
        let manifest = door(&dir, "", source);
        let error = project::generate(&manifest, false).unwrap_err();
        assert!(error.contains("REXC0105") && error.contains(declaration), "{error}");
        assert!(!dir.join("door/generated").exists());
    }
    let manifest = door(&dir, "", "#[derive(rexc::Union)] pub enum DoorState { Ready { mode: Option<Vec<Mode>> } }");
    let error = project::generate(&manifest, false).unwrap_err();
    assert!(error.contains("REXC0202") && error.contains("DoorState::Ready.mode") && error.contains("Mode"), "{error}");
    let manifest = door(
        &dir,
        "",
        r#"
        #[derive(rexc::Enum)]
        #[cfg_attr(feature = "serde", derive(serde::Serialize))]
        pub enum Mode { Ready }
    "#,
    );
    project::generate(&manifest, false).unwrap();
    assert!(std::fs::read_to_string(dir.join("door/generated/typescript/types.gen.ts"))
        .unwrap()
        .contains("export type Mode"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nullable_kotlin_buffer_results_suggest_an_empty_buffer() {
    let dir = scratch("nullable-buffer");
    let source = "#[rexc::module(kotlin = \"a.DoorModule\")] pub trait Door {
        fn frame(&self) -> Option<rexc::RexcBuffer>;
    }";
    let manifest = door(&dir, "", source);
    let error = project::generate(&manifest, false).unwrap_err();
    assert!(error.contains("REXC0209") && error.contains("Door::frame"), "{error}");
    assert!(
        error.contains("return `rexc::RexcBuffer`") && error.contains("return an empty buffer for absence"),
        "{error}"
    );
    let with_parameter = source
        .replace("fn frame(&self) -> Option<rexc::RexcBuffer>;", "fn frame(&self, buffer: Option<&rexc::RexcBuffer>);");
    let manifest = door(&dir, "", &with_parameter);
    let error = project::generate(&manifest, false).unwrap_err();
    assert!(error.contains("REXC0209") && error.contains("take `&rexc::RexcBuffer`"), "{error}");
    assert!(error.contains("separate member without the buffer parameter"), "{error}");
    let manifest = door(&dir, "", &source.replace("Option<rexc::RexcBuffer>", "rexc::RexcBuffer"));
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(files["kotlin/a/DoorSpec.kt"].contains("shape = \"()X\""));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_closure_that_returns_a_buffer_is_refused_for_kotlin_only() {
    let dir = scratch("made-buffer");
    let source = |attributes: &str, closure: &str| {
        format!(
            "#[rexc::module(kotlin = \"a.DoorModule\", swift = \"Door\")] pub trait Door {{ {attributes} fn frame(&self, make: &rexc::{closure}); }}"
        )
    };
    for closure in ["Closure<(), rexc::RexcBuffer>", "AsyncClosure<(i32,), rexc::RexcBuffer>"] {
        let manifest = door(&dir, "", &source("", closure));
        let error = project::generate(&manifest, false).unwrap_err();
        assert!(error.contains("REXC0209") && error.contains("Door::frame"), "{error}");
        assert!(error.contains("that a Rust closure returns") && error.contains("#[rexc(apple)]"), "{error}");
    }
    for allowed in
        [source("#[rexc(apple)]", "Closure<(), rexc::RexcBuffer>"), source("", "Closure<(rexc::RexcBuffer,), i32>")]
    {
        let manifest = door(&dir, "", &allowed);
        if let Err(error) = project::files(&project::read(&manifest).unwrap()) {
            panic!("{allowed}: {error}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn types_from_distinct_crates_collide_only_in_a_shared_output_namespace() {
    let dir = scratch("crate-type-names");
    write(&dir.join("swift/Package.swift"), "// Targets use the default Sources layout.\n");
    let dependency = |crate_name: &str, package: &str, swift_dir: &str, field: &str| {
        let manifest = dir.join(crate_name).join("Cargo.toml");
        write(&manifest, &format!(
            "[package]\nname = \"{crate_name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.rexc]\nswift-dir = \"{swift_dir}\"\n\n[dependencies]\n{REXC_DEPENDENCY}\n[workspace]\n"
        ));
        write(
            &dir.join(crate_name).join("src/lib.rs"),
            &format!(
                r#"
            #[derive(rexc::Record)]
            pub struct State {{ {field}: bool }}
            #[rexc::module(kotlin = "{package}.Door", swift = "Door")]
            pub trait Door {{
                fn state(&self) -> State;
            }}
        "#
            ),
        );
        project::generate(&manifest, false).unwrap();
        project::generate(&manifest, true).unwrap();
    };
    dependency("inside", "example.inside", "../swift/Sources/Inside/Rexc", "locked");
    dependency("outside", "example.outside", "../swift/Sources/Outside/Rexc", "covered");
    let source = r#"
        use selected::State;
        #[rexc::module(kotlin = "example.consumer.Portal")]
        pub trait Portal {
            fn state(&self) -> State;
        }
    "#;
    let manifest = door(&dir, "", source);
    let manifest_text = std::fs::read_to_string(&manifest).unwrap();
    write(&manifest, &format!(
        "{manifest_text}\n[dependencies]\nselected = {{ package = \"inside\", path = \"../inside\" }}\noutside = {{ path = \"../outside\" }}\n"
    ));
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(files["kotlin/example/consumer/PortalSpec.kt"].contains("import example.inside.State"));
    assert!(files["rexc.json"].contains("State{locked:bool}"));
    assert!(!files["rexc.json"].contains("covered"));

    write(&dir.join("door/src/lib.rs"), &source.replace("use selected::State;", ""));
    let ambiguity = project::files(&project::read(&manifest).unwrap()).unwrap_err();
    assert!(
        ambiguity.contains("both candidates")
            && ambiguity.contains("inside::State")
            && ambiguity.contains("outside::State")
            && ambiguity.contains("with `use`"),
        "{ambiguity}"
    );
    write(&dir.join("door/src/lib.rs"), source);

    dependency("outside", "example.inside", "../swift/Sources/Outside/Rexc", "covered");
    let error = project::generate(&manifest, true).unwrap_err();
    assert!(
        error.contains("REXC0301")
            && error.contains("inside::State")
            && error.contains("outside::State")
            && error.contains("Kotlin package `example.inside`"),
        "{error}"
    );
    dependency("outside", "example.outside", "../swift/Sources/Inside/OtherRexc", "covered");
    let error = project::generate(&manifest, true).unwrap_err();
    assert!(
        error.contains("REXC0301")
            && error.contains("inside::State")
            && error.contains("outside::State")
            && error.contains("Swift module")
            && error.contains("Sources/Inside"),
        "{error}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shared_output_cleans_only_the_owners_files_and_refuses_collisions() {
    let dir = scratch("shared-outputs");
    let metadata =
        "kotlin-dir = \"../shared/kotlin\"\nswift-dir = \"../shared/swift\"\ntypescript-dir = \"../shared/ts\"";
    let make = |name: &str, module: &str| {
        let crate_dir = dir.join(name);
        let manifest = crate_dir.join("Cargo.toml");
        write(&manifest, &format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n[package.metadata.rexc]\n{metadata}\n"
        ));
        write(
            &crate_dir.join("src/lib.rs"),
            &format!(
            "#[rexc::module(swift = \"{module}\", kotlin = \"shared.{module}\")] pub trait {module} {{ fn run(&self); }}"
        ),
        );
        manifest
    };
    let left = make("left", "Left");
    let right = make("right", "Right");
    project::generate(&left, false).unwrap();
    project::generate(&right, false).unwrap();
    project::generate(&left, true).unwrap();
    project::generate(&right, true).unwrap();
    let left_spec = dir.join("shared/swift/generated/LeftSpec.swift");
    let right_spec = dir.join("shared/swift/generated/RightSpec.swift");
    let original = std::fs::read_to_string(&left_spec).unwrap();
    let right = make("right", "Left");
    for check in [true, false] {
        let error = project::generate(&right, check).unwrap_err();
        assert!(error.contains("REXC0404") && error.contains("`left`") && error.contains("`right`"), "{error}");
        assert_eq!(std::fs::read_to_string(&left_spec).unwrap(), original);
        assert!(right_spec.exists());
    }
    let right = make("right", "Door");
    project::generate(&right, false).unwrap();
    assert!(!right_spec.exists());
    assert_eq!(std::fs::read_to_string(left_spec).unwrap(), original);
    project::generate(&left, true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn platform_types_follow_transitive_member_usage() {
    let dir = scratch("platform-types");
    let manifest = door(
        &dir,
        "",
        r#"
        #[derive(rexc::Record)]
        pub struct Activity { id: rexc::ActivityId }
        #[derive(rexc::Record)]
        pub struct Activities { values: Vec<Activity> }
        #[derive(rexc::Record)]
        pub struct Snapshot { when: rexc::Date }
        #[derive(rexc::Record)]
        pub struct Shared { count: i32 }
        #[rexc::module(kotlin = "doors.Door", swift = "Door")]
        pub trait Door {
            #[rexc(android)]
            fn activities(&self) -> Activities;
            #[rexc(apple)]
            fn snapshot(&self) -> Snapshot;
            fn shared(&self) -> Shared;
        }
    "#,
    );
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    let kotlin = &files["kotlin/doors/Types.kt"];
    assert!(
        kotlin.contains("class Activity(") && kotlin.contains("class Activities(") && kotlin.contains("class Shared(")
    );
    assert!(!kotlin.contains("Snapshot"));
    let swift = swift_types(&files).unwrap();
    assert!(swift.contains("struct Snapshot") && swift.contains("struct Shared"));
    assert!(!swift.contains("Activity"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn callback_names_follow_signatures_instead_of_member_order() {
    let dir = scratch("callback-name");
    let source = r#"
        #[rexc::module(kotlin = "doors.Door", swift = "Door")]
        pub trait Door {
            fn later(&self, handler: &rexc::Closure<(i32,), bool>);
            fn async_handler(&self, handler: &rexc::AsyncClosure<(i32,), bool>);
        }
    "#;
    let manifest = door(&dir, "", source);
    let before = project::files(&project::read(&manifest).unwrap()).unwrap();
    let next = source.replace("fn later", "fn earlier(&self, another: &rexc::Closure<(i32,), bool>); fn later");
    let manifest = door(&dir, "", &next);
    let after = project::files(&project::read(&manifest).unwrap()).unwrap();
    let callbacks = "kotlin/doors/Callbacks.kt";
    assert_eq!(before[callbacks], after[callbacks]);
    let name = after[callbacks].split("fun interface RexcCallback_").nth(1).unwrap().split_whitespace().next().unwrap();
    assert!(name.starts_with("Int_To_Boolean_"));
    assert!(after["kotlin/doors/DoorSpec.kt"].contains(&format!("another: RexcCallback_{name}")));
    assert!(after[callbacks].contains("RexcAsyncCallback_Int_To_Boolean_"));
    assert!(after["swift/DoorSpec.swift"].contains("@escaping @Sendable (Int32) throws -> Bool"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn module_files_follow_rust_paths_and_skip_test_modules() {
    let dir = scratch("rust-module-path");
    let manifest = door(
        &dir,
        "",
        r#"
        mod ordinary;
        #[path = "elsewhere/entry.rs"] mod renamed;
        #[cfg(test)] mod no_test_file;
        #[cfg(test)] mod inline_test {
            #[rexc::module(swift = "Ignored")] pub trait Ignored { fn foo(&self); }
            mod also_missing;
        }
    "#,
    );
    let src = dir.join("door/src");
    write(
        &src.join("ordinary.rs"),
        r#"
        #[path = "sibling.rs"] mod sibling;
        mod inline { #[path = "child.rs"] mod child; }
        #[path = "redirected"] mod special { mod nested; }
    "#,
    );
    let declarations = [
        ("sibling.rs", "Sibling"),
        ("ordinary/inline/child.rs", "Child"),
        ("redirected/nested.rs", "Nested"),
        ("elsewhere/child.rs", "RenamedChild"),
        ("folder/mod.rs", "Folder"),
    ];
    for (path, name) in declarations {
        write(&src.join(path), &format!("#[rexc::module(swift = \"{name}\")] pub trait {name} {{ fn open(&self); }}"));
    }
    write(&src.join("elsewhere/entry.rs"), "mod child; #[cfg(test)] mod tests;");
    write(&src.join("sibling.rs"), "#[rexc::module(swift = \"Sibling\")] pub trait Sibling { fn open(&self); } #[path = \"folder/mod.rs\"] mod folder;");
    let project = project::read(&manifest).unwrap();
    for (path, name) in declarations {
        assert_eq!(project.files[name], format!("src/{path}"));
    }
    assert!(!project.files.contains_key("Ignored"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn conditional_types_are_ignored_until_a_member_reaches_them() {
    let dir = scratch("conditional-type-usage");
    let fixture = dir.join("door/src/records.rs");
    write(
        &fixture,
        r#"
        #[cfg(any(feature = "extra", test))]
        #[derive(rexc::Record)]
        pub struct Gated { value: i32 }

        #[derive(rexc::Record)]
        pub struct Wrapper { entries: Vec<Gated> }
    "#,
    );
    let source = r#"
        mod records;
        #[rexc::module(swift = "Door")]
        pub trait Door { fn open(&self) -> bool; }
    "#;
    let manifest = door(&dir, "", source);
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(files.values().all(|text| !text.contains("Gated") && !text.contains("Wrapper")));
    for result in ["Gated", "Wrapper"] {
        let manifest = door(&dir, "", &source.replace("-> bool", &format!("-> {result}")));
        let error = project::generate(&manifest, false).unwrap_err();
        assert!(error.contains("REXC0105") && error.contains("Gated") && error.contains("src/records.rs:2:"), "{error}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn generate_migrates_only_owned_old_output_names() {
    let dir = scratch("old-output-names");
    let manifest = door(
        &dir,
        "swift-dir = \"../swift\"\ntypescript-dir = \"../ts\"",
        "#[rexc::module(swift = \"Door\")] pub trait Door { fn open(&self); }",
    );
    let old_ts = dir.join("ts/Door.ts");
    let old_swift = dir.join("swift/DoorSpec.swift");
    let foreign = dir.join("ts/Shared.ts");
    let hand_written = dir.join("swift/Support.swift");
    for path in [&old_ts, &old_swift] {
        write(path, "// Generated by Rexc from door::Door (src/lib.rs). Do not edit.\n");
    }
    write(&foreign, "// Generated by Rexc from other::Shared (src/lib.rs). Do not edit.\n");
    write(&hand_written, "// Hand-written Swift.\n");
    assert!(project::generate(&manifest, true).unwrap_err().contains("REXC0402"));
    assert!(old_ts.exists() && old_swift.exists());
    project::generate(&manifest, false).unwrap();
    assert!(!old_ts.exists() && !old_swift.exists());
    assert!(foreign.exists() && hand_written.exists());
    assert!(dir.join("ts/Door.gen.ts").is_file());
    assert!(dir.join("swift/generated/DoorSpec.swift").is_file());
    project::generate(&manifest, true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn typescript_file_names_follow_the_template_the_workspace_or_crate_sets() {
    let dir = scratch("typescript-file");
    let package = |name: &str, metadata: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.rexc]\n{metadata}\n")
    };
    write(
        &dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"door\", \"gate\"]\n\n[workspace.metadata.rexc]\ntypescript-dir = \".\"\ntypescript-file = \"-{name}.ts\"\n",
    );
    let source = "#[derive(rexc::Record)]\npub struct Knock { pub times: i32 }\n\
                  #[rexc::module(swift = \"Door\")]\npub trait Door { fn knock(&self) -> Knock; }\n";
    write(&dir.join("door/Cargo.toml"), &package("door", ""));
    write(&dir.join("door/src/lib.rs"), source);
    write(&dir.join("gate/Cargo.toml"), &package("gate", "typescript-file = \"{name}.generated.ts\""));
    write(&dir.join("gate/src/lib.rs"), &source.replace("Door", "Gate"));
    // An old output Rexc wrote in generated/ goes; Rexc's header below the crate's top level is not Rexc's output there.
    let old = dir.join("door/generated/typescript/Door.gen.ts");
    let nested = dir.join("door/node_modules/door/-Door.ts");
    for path in [&old, &nested] {
        write(path, "// Generated by Rexc from door::Door (src/lib.rs). Do not edit.\n");
    }
    project::share_metadata();
    project::generate(&dir.join("door/Cargo.toml"), false).unwrap();
    let door_ts = std::fs::read_to_string(dir.join("door/-Door.ts")).unwrap();
    assert!(door_ts.starts_with("// Generated by Rexc from door::Door"), "{door_ts}");
    assert!(door_ts.contains("import type { Knock } from \"./-types\";"), "{door_ts}");
    assert!(dir.join("door/-types.ts").is_file());
    assert!(!old.exists() && nested.exists());
    project::generate(&dir.join("door/Cargo.toml"), true).unwrap();
    // A crate's own setting wins over the workspace's.
    project::generate(&dir.join("gate/Cargo.toml"), false).unwrap();
    let gate = std::fs::read_to_string(dir.join("gate/Gate.generated.ts")).unwrap();
    assert!(gate.contains("from \"./types.generated\";"), "{gate}");
    let _ = std::fs::remove_dir_all(&dir);

    // `share_metadata()` keeps each manifest as first read, so each case has its own crate.
    for (case, (metadata, expected)) in [
        ("typescript-file = \"{name}.js\"", "must end in `.ts`"),
        ("typescript-file = \"ts/{name}.ts\"", "names a file, not a path"),
        ("typescript-file = \"{name}.web.ts\"", "must not end in `.web.ts`"),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = scratch(&format!("typescript-file-error-{case}"));
        let manifest = door(&dir, metadata, "#[rexc::module(swift = \"Door\")] pub trait Door { fn open(&self); }");
        let error = project::generate(&manifest, true).unwrap_err();
        assert!(error.contains(expected), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The crate's generated Swift types file, `swift/<Crate>Types.swift` (REXC.md 6.6).
fn swift_types<'a>(files: impl IntoIterator<Item = (&'a String, &'a String)>) -> Option<&'a String> {
    files
        .into_iter()
        .find(|(path, _)| path.starts_with("swift/") && path.ends_with("Types.swift"))
        .map(|(_, text)| text)
}

#[test]
fn rexc_json_lists_services_providers_and_start_hooks_and_nothing_else_is_generated_for_them() {
    let dir = scratch("linked");
    write(
        &dir.join("scene/Cargo.toml"),
        "[package]\nname = \"scene-crate\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\nname = \"scene\"\n\n[workspace]\n",
    );
    write(
        &dir.join("scene/src/lib.rs"),
        "mod boot;\npub use boot::*;\n\n/// Whether the scene is up.\n#[rexc::service]\npub trait Scene: Send + Sync {\n    fn stage(&self) -> Stage;\n}\n\n\
         #[rexc::service(optional, android)]\npub trait Telemetry: Send + Sync {\n    fn count(&self) -> usize;\n}\n\n\
         #[derive(Default)]\npub struct Local;\n\n#[rexc::provide(apple)]\nimpl Scene for Local {\n    fn ready(&self) -> bool {\n        true\n    }\n}\n\n\
         #[rexc::provide]\nimpl startup::Opening for Local {}\n",
    );
    write(
        &dir.join("scene/src/boot.rs"),
        "#[rexc::start]\npub fn start() {}\n\n#[rexc::start(host)]\npub fn subscribe() {}\n",
    );
    let changed = project::generate(&dir.join("scene/Cargo.toml"), false).unwrap();
    assert_eq!(changed, ["generated/rexc.json"], "only services and hooks: only the manifest");
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("scene/generated/rexc.json")).unwrap()).unwrap();
    assert_eq!(
        manifest["services"],
        serde_json::json!([
            { "name": "Scene", "optional": false, "platforms": ["android", "apple", "web"], "source": "src/lib.rs" },
            { "name": "Telemetry", "optional": true, "platforms": ["android"], "source": "src/lib.rs" },
        ])
    );
    assert_eq!(
        manifest["providers"],
        serde_json::json!([
            { "platforms": ["apple"], "service": "crate::Scene", "source": "src/lib.rs", "type": "Local" },
            { "platforms": ["android", "apple", "web"], "service": "startup::Opening", "source": "src/lib.rs", "type": "Local" },
        ])
    );
    assert_eq!(
        manifest["starts"],
        serde_json::json!([
            { "host": false, "name": "start", "platforms": ["android", "apple", "web"], "source": "src/boot.rs" },
            { "host": true, "name": "subscribe", "platforms": ["android", "apple", "web"], "source": "src/boot.rs" },
        ])
    );
    // A crate without them writes none of the keys.
    write(
        &dir.join("door/Cargo.toml"),
        "[package]\nname = \"door\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    write(
        &dir.join("door/src/lib.rs"),
        "#[rexc::module(kotlin = \"a.DoorModule\")]\npub trait Door {\n    fn open(&self);\n}\n",
    );
    project::generate(&dir.join("door/Cargo.toml"), false).unwrap();
    let door = std::fs::read_to_string(dir.join("door/generated/rexc.json")).unwrap();
    for key in ["services", "providers", "starts"] {
        assert!(!door.contains(&format!("\"{key}\"")), "{door}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn installed_closures_generate_kotlin_and_swift_specs_and_skip_javascript() {
    let dir = scratch("installed-closures");
    let manifest = door(
        &dir,
        "",
        r#"
#[derive(rexc::Record)]
pub struct ProfileOptions {
    pub label: String,
}

#[rexc::module(kotlin = "a.FrameModule", swift = "Frame", web = "FrameWeb")]
pub trait Frame {
    fn ping(&self) -> i32;

    /// Profile commands installed by Rust.
    #[rexc(installed)]
    fn profiles(
        create: rexc::Closure<(ProfileOptions,), bool>,
        release: rexc::Closure<(i64,), ()>,
    );

    /// Single-closure decider.
    #[rexc(installed)]
    fn decider(run: rexc::Closure<(i32,), i32>);
}
"#,
    );
    let project = project::read(&manifest).unwrap();
    let files = project::files(&project).unwrap();

    let kotlin = &files["kotlin/a/FrameSpec.kt"];
    assert!(kotlin.contains("import dev.improve.rexc.RexcNotInstalledException"), "{kotlin}");
    assert!(kotlin.contains("class FrameProfiles("), "{kotlin}");
    assert!(kotlin.contains("val profiles: FrameProfiles"), "{kotlin}");
    assert!(kotlin.contains("throw RexcNotInstalledException(\"Frame\", \"profiles\")"), "{kotlin}");
    assert!(kotlin.contains("val profilesOrNull: FrameProfiles?"), "{kotlin}");
    assert!(kotlin.contains("fun installProfiles(create: RexcCallback_"), "{kotlin}");
    assert!(kotlin.contains("@RS @RexcPin(fingerprint = "), "{kotlin}");
    assert!(kotlin.contains("shape = \"(ff)V\""), "{kotlin}");
    assert!(kotlin.contains("val decider: RexcCallback_Int_To_Int_"), "{kotlin}");
    assert!(kotlin.contains("val deciderOrNull: RexcCallback_Int_To_Int_"), "{kotlin}");
    assert!(kotlin.contains("fun installDecider(run: RexcCallback_Int_To_Int_"), "{kotlin}");

    let swift = &files["swift/FrameSpec.swift"];
    assert!(swift.contains("installed: [\"profiles\", \"decider\"],"), "{swift}");
    assert!(swift.contains("rs: [\"installProfiles\", \"installDecider\"],"), "{swift}");
    assert!(swift.contains("nonisolated public struct FrameProfiles: Sendable {"), "{swift}");
    assert!(swift.contains("var profiles: FrameProfiles { get throws }"), "{swift}");
    assert!(swift.contains("var profilesOrNull: FrameProfiles? { get }"), "{swift}");
    assert!(swift.contains("func installProfiles(create: @escaping @Sendable (ProfileOptions) throws -> Bool, release: @escaping @Sendable (Int) throws -> Void)"), "{swift}");
    assert!(swift.contains("var decider: @Sendable (Int32) throws -> Int32 { get throws }"), "{swift}");
    assert!(swift.contains("var deciderOrNull: (@Sendable (Int32) throws -> Int32)? { get }"), "{swift}");
    assert!(swift.contains("func installDecider(run: @escaping @Sendable (Int32) throws -> Int32)"), "{swift}");

    // JavaScript TypeScript and Web Spec omit installed closures.
    let ts = &files["typescript/Frame.gen.ts"];
    assert!(!ts.contains("profiles") && !ts.contains("decider"), "{ts}");
    let web_spec = &files["web/FrameSpec.ts"];
    assert!(!web_spec.contains("profiles") && !web_spec.contains("decider"), "{web_spec}");

    // Manifest lists installed members as kind "installed", rs = true, platforms android & apple (not web).
    let manifest_json: serde_json::Value = serde_json::from_str(&files["rexc.json"]).unwrap();
    let members = manifest_json["modules"][0]["members"].as_array().unwrap();
    let profiles = members.iter().find(|m| m["name"] == "profiles").unwrap();
    assert_eq!(profiles["kind"], "installed");
    assert_eq!(profiles["javascriptName"], "installProfiles");
    assert_eq!(profiles["rs"], true);
    assert_eq!(profiles["platforms"], serde_json::json!(["android", "apple"]));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_type_is_written_once_by_its_declaring_crate_however_many_crates_reach_it() {
    let dir = scratch("dependent-reach");
    write(
        &dir.join("hinge/Cargo.toml"),
        "[package]\nname = \"hinge\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.rexc]\nkotlin-package = \"h\"\n\n[dependencies]\nrexc = \"*\"\n\n[workspace]\n",
    );
    write(
        &dir.join("hinge/src/lib.rs"),
        "#[derive(rexc::Record)]\npub struct Hinge {\n    pub angle_degrees: f64,\n}\n\n\
         #[derive(rexc::Record)]\npub struct Bolt {\n    pub hinge: Hinge,\n}\n\n\
         #[derive(rexc::Record)]\npub struct Rivet {\n    pub length: f64,\n}\n\n\
         /// Kotlin has no unsigned 64-bit integer, so this one is not written for Kotlin.\n\
         #[derive(rexc::Record)]\npub struct Huge {\n    pub count: u64,\n}\n\n\
         #[rexc::module(kotlin = \"h.HingeModule\", swift = \"Hinges\")]\npub trait Hinges {\n    fn rivet(&self, rivet: Rivet) -> bool;\n}\n",
    );
    for (name, module) in [("door", "Door"), ("latch", "Latch")] {
        write(
            &dir.join(format!("{name}/Cargo.toml")),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nhinge = {{ path = \"../hinge\" }}\n\n[workspace]\n"),
        );
        write(
            &dir.join(format!("{name}/src/lib.rs")),
            &format!("#[rexc::module(kotlin = \"a.{module}Module\", swift = \"{module}\")]\npub trait {module} {{\n    fn swing(&self, bolt: Bolt) -> bool;\n}}\n"),
        );
    }
    let generate =
        |name: &str| project::files(&project::read(&dir.join(format!("{name}/Cargo.toml"))).unwrap()).unwrap();
    let owner = generate("hinge");
    let kotlin = &owner["kotlin/h/Types.kt"];
    for name in ["Hinge", "Bolt", "Rivet"] {
        assert_eq!(kotlin.matches(&format!("class {name}(")).count(), 1, "{kotlin}");
    }
    assert!(!kotlin.contains("class Huge"), "{kotlin}");
    let swift = owner.iter().find(|(path, _)| path.ends_with("Types.swift")).unwrap().1;
    assert!(swift.contains("struct Bolt") && swift.contains("struct Hinge"), "{swift}");
    // The crates that reach it only import it.
    for name in ["door", "latch"] {
        let files = generate(name);
        let written: Vec<&String> = files
            .iter()
            .filter(|(path, text)| path.contains("Types") && text.contains("Bolt("))
            .map(|(p, _)| p)
            .collect();
        assert!(written.is_empty(), "{name} writes Bolt in {written:?}");
        assert!(files.iter().any(|(path, text)| path.ends_with("Spec.kt") && text.contains("import h.Bolt")), "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_union_case_named_like_its_field_s_type_writes_the_type_with_its_package() {
    let dir = scratch("case-named-like-type");
    let manifest = door(
        &dir,
        "kotlin-package = \"a\"",
        "#[derive(rexc::Record)]\npub struct Shortcut {\n    pub key: String,\n}\n\n\
         #[derive(rexc::Union)]\npub enum Ask {\n    Shortcut(Shortcut),\n    Chord { shortcut: Option<Shortcut>, held: i32 },\n    Other(i32),\n}\n\n\
         #[rexc::module(kotlin = \"a.DoorModule\", swift = \"Door\")]\npub trait Door {\n    fn ask(&self, ask: Ask) -> bool;\n}\n",
    );
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    let kotlin = &files["kotlin/a/Types.kt"];
    assert!(kotlin.contains("value class Shortcut(val value: a.Shortcut) : Ask"), "{kotlin}");
    assert!(kotlin.contains("val shortcut: a.Shortcut?,"), "{kotlin}");
    // The record itself and a field of another name stay as they were.
    assert!(kotlin.contains("data class Shortcut(\n  val key: String,"), "{kotlin}");
    assert!(kotlin.contains("value class Other(val value: Int) : Ask"), "{kotlin}");
    let swift = files.iter().find(|(path, _)| path.ends_with("Types.swift")).unwrap().1;
    assert!(swift.contains("case shortcut(Shortcut)"), "{swift}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_case_wrapping_a_record_is_told_apart_by_that_record_s_required_fields() {
    // The Kotlin compiler plugin reads such a case the same way (`wrappedRecords` in its `unionShapeErrors.kt`), so
    // the `@Union` this writes is one it accepts.
    let dir = scratch("wrapped-record-cases");
    let manifest = door(
        &dir,
        "kotlin-package = \"a\"",
        "#[derive(rexc::Record)]\npub struct Sized {\n    pub width: f64,\n}\n\n\
         #[derive(rexc::Record)]\npub struct Sized2D {\n    pub width: f64,\n    pub height: f64,\n}\n\n\
         #[derive(rexc::Record)]\npub struct Labeled {\n    pub label: String,\n}\n\n\
         #[derive(rexc::Union)]\npub enum Apart {\n    Fit(Sized),\n    Named(Labeled),\n}\n\n\
         #[derive(rexc::Union)]\npub enum Shadowed {\n    Fit(Sized),\n    Fit2D(Sized2D),\n}\n\n\
         #[rexc::module(kotlin = \"a.DoorModule\", swift = \"Door\")]\npub trait Door {\n    fn apart(&self, a: Apart) -> bool;\n    #[rexc(android, rs)]\n    fn shadowed(&self, s: Shadowed) -> bool;\n}\n",
    );
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    let kotlin = &files["kotlin/a/Types.kt"];
    assert!(kotlin.contains("@Union\nsealed interface Apart"), "{kotlin}");
    assert!(kotlin.contains("@RexcUnion\nsealed interface Shadowed"), "{kotlin}");
    let _ = std::fs::remove_dir_all(&dir);
}

const DOOR_SOURCE: &str = "#[derive(rexc::Record)]\npub struct Knock { pub times: i32 }\n\
    #[rexc::module(kotlin = \"a.DoorModule\", swift = \"Door\")]\npub trait Door { fn knock(&self) -> Knock; }\n";

/// A crate named `name` in the workspace at `dir`, declaring `DOOR_SOURCE` with its module named `module`.
fn member(dir: &Path, name: &str, metadata: &str, module: &str) -> PathBuf {
    let manifest = dir.join(name).join("Cargo.toml");
    write(
        &manifest,
        &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.rexc]\n{metadata}\n"),
    );
    write(&dir.join(name).join("src/lib.rs"), &DOOR_SOURCE.replace("Door", module));
    manifest
}

#[test]
fn native_files_default_to_nitros_platform_and_language_folders() {
    let dir = scratch("nitro-layout");
    let manifest = door(&dir, "", DOOR_SOURCE);
    // The layout before Nitro's: Rexc's own old output goes, another crate's stays.
    let old = dir.join("door/generated/kotlin/a/DoorSpec.kt");
    let other = dir.join("door/generated/swift/Other.swift");
    write(&old, "// Generated by Rexc from door::Door (src/lib.rs). Do not edit.\n");
    write(&other, "// Generated by Rexc from other::Door (src/lib.rs). Do not edit.\n");
    project::generate(&manifest, false).unwrap();
    let generated = dir.join("door/generated");
    for file in [
        "android/kotlin/a/DoorSpec.kt",
        "android/kotlin/a/DoorModules.kt",
        "android/kotlin/a/Types.kt",
        "ios/swift/DoorSpec.swift",
        "ios/swift/DoorModules.swift",
        "ios/swift/DoorTypes.swift",
        "typescript/Door.gen.ts",
        "rexc.json",
    ] {
        assert!(generated.join(file).is_file(), "{file}");
    }
    assert!(!generated.join(".gitattributes").exists());
    assert!(!old.exists() && other.exists());
    assert!(!generated.join("kotlin/a").exists());
    project::generate(&manifest, true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn kotlin_and_swift_file_names_follow_the_template_the_workspace_or_crate_sets() {
    let dir = scratch("native-file");
    write(
        &dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"door\", \"gate\"]\n\n[workspace.metadata.rexc]\n\
         kotlin-dir = \"kotlin\"\nkotlin-file = \"-{name}.kt\"\nswift-dir = \"swift\"\nswift-file = \"-{name}.swift\"\n",
    );
    let door = member(&dir, "door", "", "Door");
    // A crate's own template wins over the workspace's.
    let gate = member(&dir, "gate", "kotlin-file = \"{name}.gen.kt\"\nswift-file = \"Gen{name}.swift\"", "Gate");
    // What Rexc wrote under the default template, the hand-written code beside the generated files, and what is not
    // this crate's to remove.
    let old = dir.join("door/kotlin/generated/a/DoorSpec.kt");
    let stale = dir.join("door/kotlin/a/-Old.kt");
    let hand_written = dir.join("door/kotlin/a/Door.kt");
    let hand_written_swift = dir.join("door/swift/Door.swift");
    let unmarked = dir.join("door/kotlin/a/-Mine.kt");
    let foreign = dir.join("door/kotlin/a/-Other.kt");
    let nested = dir.join("door/kotlin/b/-Nested.kt");
    let header = "// Generated by Rexc from door::Door (src/lib.rs). Do not edit.\n";
    for path in [&old, &stale, &nested] {
        write(path, header);
    }
    write(&foreign, "// Generated by Rexc from gate::Gate (src/lib.rs). Do not edit.\n");
    write(&hand_written, "package a\n");
    write(&hand_written_swift, "// Hand-written Swift.\n");
    write(&unmarked, "package a\n");
    project::share_metadata();
    project::generate(&door, false).unwrap();
    for file in [
        "kotlin/a/-DoorSpec.kt",
        "kotlin/a/-DoorModules.kt",
        "kotlin/a/-Types.kt",
        "swift/-DoorSpec.swift",
        "swift/-DoorModules.swift",
        "swift/-DoorTypes.swift",
    ] {
        let text = std::fs::read_to_string(dir.join("door").join(file)).unwrap_or_else(|_| panic!("{file}"));
        assert!(text.starts_with("// Generated by Rexc from door"), "{file}: {text}");
    }
    // The class names inside do not change.
    let spec = std::fs::read_to_string(dir.join("door/kotlin/a/-DoorSpec.kt")).unwrap();
    assert!(spec.contains("DoorSpec"), "{spec}");
    assert!(!old.exists() && !stale.exists());
    assert!(hand_written.exists() && hand_written_swift.exists() && unmarked.exists());
    assert!(foreign.exists() && nested.exists(), "cleanup stays in the directories Rexc writes to");
    // Rexc does not generate `.gitattributes`.
    assert!(!dir.join("door/kotlin/.gitattributes").exists() && !dir.join("door/kotlin/a/.gitattributes").exists());
    assert!(!dir.join("door/generated/.gitattributes").exists());
    project::generate(&door, true).unwrap();
    project::generate(&gate, false).unwrap();
    assert!(dir.join("gate/kotlin/a/GateSpec.gen.kt").is_file());
    assert!(dir.join("gate/swift/GenGateSpec.swift").is_file());
    project::generate(&gate, true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_native_directory_keeps_its_generated_subfolder_until_the_template_marks_the_files() {
    let dir = scratch("native-dir-template-switch");
    let manifest = door(&dir, "kotlin-dir = \"../kotlin\"\nswift-dir = \"../swift\"", DOOR_SOURCE);
    project::generate(&manifest, false).unwrap();
    assert!(dir.join("kotlin/generated/a/DoorSpec.kt").is_file());
    assert!(dir.join("swift/generated/DoorSpec.swift").is_file());
    write(&dir.join("kotlin/a/Door.kt"), "package a\n");
    // Marking the files by name moves them out beside the hand-written code, and the old ones go.
    door(
        &dir,
        "kotlin-dir = \"../kotlin\"\nkotlin-file = \"-{name}.kt\"\nswift-dir = \"../swift\"\nswift-file = \"-{name}.swift\"",
        DOOR_SOURCE,
    );
    project::generate(&manifest, false).unwrap();
    assert!(dir.join("kotlin/a/-DoorSpec.kt").is_file() && dir.join("swift/-DoorSpec.swift").is_file());
    assert!(
        !dir.join("kotlin/generated/a/DoorSpec.kt").exists() && !dir.join("swift/generated/DoorSpec.swift").exists()
    );
    assert!(dir.join("kotlin/a/Door.kt").is_file());
    project::generate(&manifest, true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_marked_file_that_rexc_did_not_write_is_not_overwritten_and_two_crates_may_not_share_a_name() {
    let dir = scratch("native-file-collisions");
    let metadata = "kotlin-dir = \"../kotlin\"\nkotlin-file = \"-{name}.kt\"";
    let left = member(&dir, "left", metadata, "Door");
    let hand_written = dir.join("kotlin/a/-DoorSpec.kt");
    write(&hand_written, "package a\n// mine\n");
    let error = project::generate(&left, false).unwrap_err();
    assert!(
        error.contains("REXC0404") && error.contains("-DoorSpec.kt") && error.contains("did not generate"),
        "{error}"
    );
    assert_eq!(std::fs::read_to_string(&hand_written).unwrap(), "package a\n// mine\n");
    std::fs::remove_file(&hand_written).unwrap();
    project::generate(&left, false).unwrap();
    // Another crate that would write the same marked name.
    let right = member(&dir, "right", metadata, "Door");
    for check in [true, false] {
        let error = project::generate(&right, check).unwrap_err();
        assert!(error.contains("REXC0404") && error.contains("`left`") && error.contains("`right`"), "{error}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn kotlin_and_swift_file_templates_are_checked_like_typescript_s() {
    // `share_metadata()` keeps each manifest as first read, so each case has its own crate.
    for (case, (metadata, expected)) in [
        ("kotlin-file = \"{name}.java\"", "`kotlin-file = \"{name}.java\"` must end in `.kt`"),
        ("kotlin-file = \"{name}{name}.kt\"", "must hold `{name}` exactly once"),
        ("kotlin-file = \"Counter.kt\"", "must hold `{name}` exactly once"),
        ("kotlin-file = \"kt/{name}.kt\"", "names a file, not a path: put the directory in `kotlin-dir`"),
        ("kotlin-file = \"{name}.swift\"", "must end in `.kt`"),
        ("swift-file = \"{name}.kt\"", "must end in `.swift`"),
        ("swift-file = \"{name}{name}.swift\"", "must hold `{name}` exactly once"),
        ("swift-file = \"Counter.swift\"", "must hold `{name}` exactly once"),
        ("swift-file = \"sw/{name}.swift\"", "names a file, not a path: put the directory in `swift-dir`"),
        ("kotlin-file = 1", "`kotlin-file` is not a string"),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = scratch(&format!("native-file-error-{case}"));
        let manifest = door(&dir, metadata, DOOR_SOURCE);
        let error = project::generate(&manifest, true).unwrap_err();
        assert!(error.starts_with("error[REXC0403]: ") && error.contains(expected), "{metadata}: {error}");
        assert!(error.contains("[package.metadata.rexc]") && error.contains("\n   = help: "), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    // The workspace's value is checked too, where it is set.
    let dir = scratch("native-file-error-workspace");
    write(
        &dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"door\"]\n\n[workspace.metadata.rexc]\nswift-file = \"{name}.kt\"\n",
    );
    let manifest = member(&dir, "door", "", "Door");
    let error = project::generate(&manifest, true).unwrap_err();
    assert!(
        error.contains("REXC0403")
            && error.contains("[workspace.metadata.rexc]")
            && error.contains("must end in `.swift`"),
        "{error}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_crate_with_a_swift_only_module_writes_its_types_for_kotlin_when_it_names_a_kotlin_package() {
    let dir = scratch("swift-only-kotlin-types");
    let source = "#[derive(rexc::Enum)]\npub enum Stage {\n    Setup,\n    Sharing,\n}\n\n\
                  #[rexc::module(swift = \"Door\")]\npub trait Door {\n    fn ready(&self) -> bool;\n}\n";
    let manifest = door(&dir, "", source);
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(!files.keys().any(|path| path.starts_with("kotlin/")), "no Kotlin without a Kotlin package");
    let manifest = door(&dir, "kotlin-package = \"a\"", source);
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(files["kotlin/a/Types.kt"].contains("enum class Stage"), "{:?}", files.keys().collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_type_only_rust_modules_reach_is_written_for_the_crates_that_use_it_in_kotlin() {
    let dir = scratch("rust-module-kotlin-types");
    write(
        &dir.join("hands/Cargo.toml"),
        "[package]\nname = \"hands\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [package.metadata.rexc]\nkotlin-package = \"a\"\n\n[dependencies]\nrexc = \"*\"\n\n[workspace]\n",
    );
    write(
        &dir.join("hands/src/lib.rs"),
        "#[derive(rexc::Enum)]\npub enum Palm {\n    Left,\n    Right,\n}\n\n\
         pub struct Hands;\n\n#[rexc::module]\nimpl Hands {\n    pub fn set_up(palm: Palm) {}\n}\n",
    );
    write(
        &dir.join("door/Cargo.toml"),
        "[package]\nname = \"door\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [dependencies]\nhands = { path = \"../hands\" }\n\n[workspace]\n",
    );
    write(
        &dir.join("door/src/lib.rs"),
        "use hands::Palm;\n\n#[rexc::module(kotlin = \"b.DoorModule\")]\npub trait Door {\n    \
         fn push(&self, palm: Palm);\n}\n",
    );
    let generate =
        |name: &str| project::files(&project::read(&dir.join(format!("{name}/Cargo.toml"))).unwrap()).unwrap();
    let hands = generate("hands");
    assert!(hands["kotlin/a/Types.kt"].contains("enum class Palm"), "{:?}", hands.keys().collect::<Vec<_>>());
    let door = generate("door");
    assert!(door["kotlin/b/DoorSpec.kt"].contains("import a.Palm"), "{}", door["kotlin/b/DoorSpec.kt"]);
    assert!(!door.values().any(|text| text.contains("enum class Palm")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_type_kotlin_and_swift_can_represent_is_written_whatever_uses_it() {
    let dir = scratch("every-type");
    write(
        &dir.join("Cargo.toml"),
        "[package]\nname = \"hands\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [package.metadata.rexc]\nkotlin-package = \"a\"\n\n[workspace]\n",
    );
    write(
        &dir.join("src/lib.rs"),
        "pub struct Watch;\n\n#[rexc::object]\nimpl Watch {}\n\n\
         #[derive(rexc::Record)]\npub struct Held {\n    pub watch: std::sync::Arc<Watch>,\n}\n\n\
         #[derive(rexc::Record)]\npub struct Outer {\n    pub held: Held,\n}\n\n\
         #[derive(rexc::Enum)]\npub enum Palm {\n    Left,\n}\n\n\
         #[derive(rexc::Enum)]\npub enum Quiet {\n    On,\n}\n\n\
         pub struct Hands;\n\n#[rexc::module]\nimpl Hands {\n    \
         pub fn hold(palm: Palm) -> Outer {\n        todo!()\n    }\n}\n\n\
         #[rexc::module(kotlin = \"a.DoorModule\", swift = \"Door\")]\npub trait Door {\n    \
         #[rexc(rs)]\n    fn push(&self);\n    #[rexc(apple)]\n    fn hush(&self, quiet: Quiet);\n}\n",
    );
    let files = project::files(&project::read(&dir.join("Cargo.toml")).unwrap()).unwrap();
    let kotlin = &files["kotlin/a/Types.kt"];
    let swift = files.iter().find(|(path, _)| path.ends_with("Types.swift")).unwrap().1;
    for text in [kotlin, swift] {
        assert!(text.contains("Palm") && text.contains("Quiet"), "{text}");
        // Neither language has a class for a Rust object, nor for a record that holds one, at any depth.
        assert!(!text.contains("Held") && !text.contains("Outer"), "{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_union_case_named_as_a_kotlin_type_does_not_hide_it() {
    let dir = scratch("hidden-kotlin-names");
    write(
        &dir.join("Cargo.toml"),
        "[package]\nname = \"screens\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [package.metadata.rexc]\nkotlin-package = \"a\"\n\n[workspace]\n",
    );
    write(
        &dir.join("src/lib.rs"),
        "#[derive(rexc::Union)]\npub enum Change {\n    List { names: Vec<String> },\n    String(String),\n    \
         Record { x: i32, y: i32 },\n    Tag,\n}\n\n\
         #[derive(rexc::Union)]\npub enum Plain {\n    Names { names: Vec<String> },\n    Off,\n}\n\n\
         #[derive(rexc::Record)]\npub struct Loose {\n    pub option: rexc::JsOption<i32>,\n    \
         pub order: rexc::OrderedMap<String>,\n    pub value: rexc::JsonValue,\n}\n",
    );
    let files = project::files(&project::read(&dir.join("Cargo.toml")).unwrap()).unwrap();
    let kotlin = &files["kotlin/a/Types.kt"];
    // Inside the sealed interface the bare name is the case, so only the names a case hides are written in full.
    for line in [
        "value class List(val names: kotlin.collections.List<kotlin.String>) : Change",
        "value class String(val value: kotlin.String) : Change",
        "@io.github.expo.modules.v2.Record\n  data class Record(\n    val x: Int,",
        "@io.github.expo.modules.v2.Tag(\"tag\")\n  data object Tag : Change",
        "@JvmInline\n  value class Names(val names: List<String>) : Plain",
        "@Tag(\"off\")\n  data object Off : Plain",
    ] {
        assert!(kotlin.contains(line), "{line}\n{kotlin}");
    }
    for name in ["JsOption", "JsonValue", "OrderedMap"] {
        assert!(kotlin.contains(&format!("import dev.improve.rexc.{name}\n")), "{kotlin}");
    }
    assert!(!kotlin.contains("import dev.improve.rexc.ActivityId"), "{kotlin}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_record_that_holds_a_dependency_s_type_no_one_writes_is_not_written() {
    let dir = scratch("unwritten-dependency-type");
    write(
        &dir.join("base/Cargo.toml"),
        "[package]\nname = \"base\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [package.metadata.rexc]\nkotlin-package = \"base\"\n\n[dependencies]\nrexc = \"*\"\n\n[workspace]\n",
    );
    write(
        &dir.join("base/src/lib.rs"),
        "/// Kotlin has no unsigned 64-bit integer, and Swift does.\n\
         #[derive(rexc::Record)]\npub struct Huge {\n    pub count: u64,\n}\n\n\
         #[derive(rexc::Record)]\npub struct Small {\n    pub count: i32,\n}\n\n\
         #[rexc::module(kotlin = \"base.BaseModule\", swift = \"Base\")]\npub trait Base {\n    \
         fn ready(&self) -> bool;\n}\n",
    );
    write(
        &dir.join("top/Cargo.toml"),
        "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [package.metadata.rexc]\nkotlin-package = \"top\"\n\n\
         [dependencies]\nbase = { path = \"../base\" }\nrexc = \"*\"\n\n[workspace]\n",
    );
    write(
        &dir.join("top/src/lib.rs"),
        "use base::{Huge, Small};\n\n\
         #[derive(rexc::Record)]\npub struct HoldsHuge {\n    pub huge: Huge,\n}\n\n\
         #[derive(rexc::Record)]\npub struct HoldsSmall {\n    pub small: Small,\n}\n\n\
         #[rexc::module(kotlin = \"top.TopModule\", swift = \"Top\")]\npub trait Top {\n    \
         fn ready(&self) -> bool;\n}\n",
    );
    let files = project::files(&project::read(&dir.join("top/Cargo.toml")).unwrap()).unwrap();
    let kotlin = &files["kotlin/top/Types.kt"];
    assert!(kotlin.contains("import base.Small") && kotlin.contains("class HoldsSmall("), "{kotlin}");
    assert!(!kotlin.contains("Huge"), "{kotlin}");
    let swift = files.iter().find(|(path, _)| path.ends_with("Types.swift")).unwrap().1;
    assert!(swift.contains("struct HoldsHuge") && swift.contains("struct HoldsSmall"), "{swift}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn custom_lib_path_at_crate_root_walks_modules_and_uses_root_headers() {
    let dir = scratch("custom-lib-root");
    write(
        &dir.join("door/Cargo.toml"),
        "[package]\nname = \"door\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [lib]\npath = \"+.rs\"\n\n\
         [package.metadata.rexc]\nmodule-file = \"rexc.rs\"\n\n\
         [workspace]\n",
    );
    write(&dir.join("door/+.rs"), "mod rexc;\npub use rexc::*;\n");
    write(
        &dir.join("door/rexc.rs"),
        "#[derive(rexc::Record)]\npub struct Size {\n    pub width: i32,\n}\n\n\
         #[rexc::module(kotlin = \"a.DoorModule\", swift = \"Door\")]\npub trait Door {\n    \
         fn open(&self, size: Size) -> bool;\n}\n",
    );
    let project = project::read(&dir.join("door/Cargo.toml")).unwrap();
    assert_eq!(project.lib_file, "+.rs");
    assert_eq!(project.source_dir, ".");
    let files = project::files(&project).unwrap();
    assert!(
        files["rexc.json"].lines().nth(1).unwrap().contains("Generated by Rexc from door (.). Do not edit."),
        "{}",
        files["rexc.json"]
    );
    assert!(
        files["kotlin/a/DoorSpec.kt"].starts_with("// Generated by Rexc from door::Door (rexc.rs). Do not edit."),
        "{}",
        files["kotlin/a/DoorSpec.kt"]
    );
    assert!(
        files["swift/DoorSpec.swift"].starts_with("// Generated by Rexc from door::Door (rexc.rs). Do not edit."),
        "{}",
        files["swift/DoorSpec.swift"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn custom_lib_path_in_subdirectory_walks_modules_and_uses_subdir_headers() {
    let dir = scratch("custom-lib-subdir");
    write(
        &dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"door\"]\n\n[workspace.metadata.rexc]\nmodule-file = \"bindings.rs\"\n",
    );
    write(
        &dir.join("door/Cargo.toml"),
        "[package]\nname = \"door\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\npath = \"rust/entry.rs\"\n",
    );
    write(&dir.join("door/rust/entry.rs"), "mod bindings;\npub use bindings::*;\n");
    write(
        &dir.join("door/rust/bindings.rs"),
        "#[rexc::module(kotlin = \"a.DoorModule\", swift = \"Door\")]\npub trait Door {\n    \
         fn open(&self) -> bool;\n}\n",
    );
    let project = project::read(&dir.join("door/Cargo.toml")).unwrap();
    assert_eq!(project.lib_file, "rust/entry.rs");
    assert_eq!(project.source_dir, "rust");
    let files = project::files(&project).unwrap();
    assert!(
        files["rexc.json"].lines().nth(1).unwrap().contains("Generated by Rexc from door (rust). Do not edit."),
        "{}",
        files["rexc.json"]
    );
    assert!(
        files["kotlin/a/DoorSpec.kt"]
            .starts_with("// Generated by Rexc from door::Door (rust/bindings.rs). Do not edit."),
        "{}",
        files["kotlin/a/DoorSpec.kt"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifest_dir_and_manifest_file_configure_rexc_json_and_omit_empty_generated_folder() {
    let dir = scratch("manifest-config");
    write(
        &dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"models\", \"door\", \"web\"]\n\n[workspace.metadata.rexc]\n\
         typescript-dir = \".\"\ntypescript-file = \"-{name}.ts\"\n\
         manifest-dir = \".\"\nmanifest-file = \"-rexc.json\"\n",
    );
    // A types-only crate (like mobile-models): nothing lands in `generated/`, so `generated/` is removed on migrate.
    let models = dir.join("models/Cargo.toml");
    write(&models, "[package]\nname = \"models\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    write(&dir.join("models/src/lib.rs"), "#[derive(rexc::Record)]\npub struct Item { pub id: String }\n");
    // Prior `generated/rexc.json` and `generated/.gitattributes` from before the config are cleaned up, along with `generated/`.
    let old_manifest = dir.join("models/generated/rexc.json");
    let old_gitattributes = dir.join("models/generated/.gitattributes");
    write(&old_manifest, "{\n  \"generated\": \"Generated by Rexc from models (src). Do not edit.\",\n}\n");
    write(&old_gitattributes, "# Generated by Rexc from models (src). Do not edit.\n* linguist-generated=true\n");
    // A stale `rexc.json` at the root from Rexc is also removed when `manifest-file` is `-rexc.json`.
    let old_root_manifest = dir.join("models/rexc.json");
    write(&old_root_manifest, "{\n  \"generated\": \"Generated by Rexc from models (src). Do not edit.\",\n}\n");
    // A nested file with Rexc's header is left alone.
    let nested = dir.join("models/src/-rexc.json");
    write(&nested, "{\n  \"generated\": \"Generated by Rexc from models (src). Do not edit.\",\n}\n");

    // A crate that overrides `manifest-dir` and `manifest-file`.
    let door_manifest = member(&dir, "door", "manifest-dir = \"meta\"\nmanifest-file = \"door.json\"", "Door");
    // A crate whose `web` output still lands in `generated/web/` keeps `generated/web/` without `.gitattributes`.
    let web_manifest = dir.join("web/Cargo.toml");
    write(&web_manifest, "[package]\nname = \"web-crate\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    write(
        &dir.join("web/src/lib.rs"),
        "#[rexc::module(web = \"WebPlatform\")]\npub trait Web { fn ping(&self); }\n",
    );

    project::share_metadata();
    // `check` flags stale `generated/` files and missing `-rexc.json`.
    let stale_err = project::generate(&models, true).unwrap_err();
    assert!(stale_err.contains("REXC0402") && stale_err.contains("-rexc.json"), "{stale_err}");

    project::generate(&models, false).unwrap();
    assert!(dir.join("models/-rexc.json").is_file());
    assert!(dir.join("models/-types.ts").is_file());
    assert!(!old_manifest.exists() && !old_gitattributes.exists() && !old_root_manifest.exists());
    assert!(!dir.join("models/generated").exists());
    assert!(nested.is_file());
    let models_json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("models/-rexc.json")).unwrap()).unwrap();
    assert_eq!(models_json["package"], "models");
    project::generate(&models, true).unwrap();

    project::generate(&door_manifest, false).unwrap();
    assert!(dir.join("door/meta/door.json").is_file());
    assert!(!dir.join("door/generated/.gitattributes").exists());
    project::generate(&door_manifest, true).unwrap();

    project::generate(&web_manifest, false).unwrap();
    assert!(dir.join("web/-rexc.json").is_file());
    assert!(dir.join("web/generated/web/WebSpec.ts").is_file());
    assert!(!dir.join("web/generated/.gitattributes").exists());
    project::generate(&web_manifest, true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifest_dir_refuses_to_overwrite_unowned_or_other_crates_manifests_and_checks_manifest_file() {
    let dir = scratch("manifest-collisions");
    let metadata = "manifest-dir = \"../shared\"\nmanifest-file = \"-rexc.json\"";
    let left = member(&dir, "left", metadata, "Door");
    let hand_written = dir.join("shared/-rexc.json");
    write(&hand_written, "{\n  \"hand\": true\n}\n");
    let error = project::generate(&left, false).unwrap_err();
    assert!(
        error.contains("REXC0404") && error.contains("-rexc.json") && error.contains("did not generate"),
        "{error}"
    );
    assert_eq!(std::fs::read_to_string(&hand_written).unwrap(), "{\n  \"hand\": true\n}\n");
    std::fs::remove_file(&hand_written).unwrap();
    project::generate(&left, false).unwrap();

    let right = member(&dir, "right", metadata, "Gate");
    for check in [true, false] {
        let error = project::generate(&right, check).unwrap_err();
        assert!(error.contains("REXC0404") && error.contains("`left`") && error.contains("`right`"), "{error}");
    }
    let _ = std::fs::remove_dir_all(&dir);

    for (case, (metadata, expected)) in [
        ("manifest-file = \"rexc.yaml\"", "must end in `.json`"),
        ("manifest-file = \".json\"", "must end in `.json`"),
        ("manifest-file = \"sub/rexc.json\"", "names a file, not a path: put the directory in `manifest-dir`"),
        ("manifest-file = \"-{name}.json\"", "not a template"),
        ("manifest-file = 1", "`manifest-file` is not a string"),
        ("manifest-dir = 1", "`manifest-dir` is not a string"),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = scratch(&format!("manifest-file-error-{case}"));
        let manifest = door(&dir, metadata, DOOR_SOURCE);
        let error = project::generate(&manifest, true).unwrap_err();
        assert!(error.starts_with("error[REXC0403]: ") && error.contains(expected), "{metadata}: {error}");
        assert!(error.contains("[package.metadata.rexc]") && error.contains("\n   = help: "), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    let dir = scratch("manifest-file-error-workspace");
    write(
        &dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"door\"]\n\n[workspace.metadata.rexc]\nmanifest-file = \"sub/-rexc.json\"\n",
    );
    let manifest = member(&dir, "door", "", "Door");
    let error = project::generate(&manifest, true).unwrap_err();
    assert!(
        error.contains("REXC0403")
            && error.contains("[workspace.metadata.rexc]")
            && error.contains("names a file, not a path"),
        "{error}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn feature_named_module_files_record_actual_source_in_headers_and_manifest() {
    let dir = scratch("feature-named-module-files");
    write(
        &dir.join("door/Cargo.toml"),
        "[package]\nname = \"door\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    write(
        &dir.join("door/src/lib.rs"),
        "mod clipboard_host;\nmod door_controller;\npub use clipboard_host::*;\npub use door_controller::*;\n",
    );
    write(
        &dir.join("door/src/clipboard_host.rs"),
        "#[rexc::module(kotlin = \"a.ClipboardHostModule\", swift = \"ClipboardHost\")]\n\
         pub trait ClipboardHost {\n    fn read(&self) -> String;\n}\n",
    );
    write(
        &dir.join("door/src/door_controller.rs"),
        "pub struct DoorController;\n\n#[rexc::module]\nimpl DoorController {\n    pub fn open() -> bool { true }\n}\n",
    );

    let project = project::read(&dir.join("door/Cargo.toml")).unwrap();
    assert_eq!(project.files["ClipboardHost"], "src/clipboard_host.rs");
    assert_eq!(project.files["DoorController"], "src/door_controller.rs");

    let files = project::files(&project).unwrap();
    assert!(
        files["kotlin/a/ClipboardHostSpec.kt"]
            .starts_with("// Generated by Rexc from door::ClipboardHost (src/clipboard_host.rs). Do not edit."),
        "{}",
        files["kotlin/a/ClipboardHostSpec.kt"]
    );
    assert!(
        files["swift/ClipboardHostSpec.swift"]
            .starts_with("// Generated by Rexc from door::ClipboardHost (src/clipboard_host.rs). Do not edit."),
        "{}",
        files["swift/ClipboardHostSpec.swift"]
    );
    assert!(
        files["typescript/ClipboardHost.gen.ts"]
            .starts_with("// Generated by Rexc from door::ClipboardHost (src/clipboard_host.rs). Do not edit."),
        "{}",
        files["typescript/ClipboardHost.gen.ts"]
    );
    assert!(
        files["typescript/DoorController.gen.ts"]
            .starts_with("// Generated by Rexc from door::DoorController (src/door_controller.rs). Do not edit."),
        "{}",
        files["typescript/DoorController.gen.ts"]
    );

    let manifest: serde_json::Value = serde_json::from_str(&files["rexc.json"]).unwrap();
    let modules = manifest["modules"].as_array().unwrap();
    let clipboard = modules.iter().find(|m| m["name"] == "ClipboardHost").unwrap();
    let controller = modules.iter().find(|m| m["name"] == "DoorController").unwrap();
    assert_eq!(clipboard["source"], "src/clipboard_host.rs");
    assert_eq!(controller["source"], "src/door_controller.rs");
    let _ = std::fs::remove_dir_all(&dir);
}
