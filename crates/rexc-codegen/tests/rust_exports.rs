use std::path::{Path, PathBuf};
use std::process::Command;

use rexc_codegen::project;
use rexc_decl::codes;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/crates/rexc-rust-exports-fixture")
}

fn write(path: &Path, contents: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rexc-rust-exports-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn project_file(dir: &Path, source: &str) -> PathBuf {
    let manifest = dir.join("Cargo.toml");
    write(&manifest, "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n");
    write(&dir.join("src/lib.rs"), source);
    manifest
}

#[test]
fn both_module_kinds_match_the_checked_in_outputs() {
    let manifest = fixture().join("Cargo.toml");
    project::generate(&manifest, true).unwrap();
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(files.contains_key("kotlin/example/DeviceSpec.kt"));
    assert!(!files.keys().any(|name| name.starts_with("swift/") || name.ends_with("JobsSpec.kt")));
    let data: serde_json::Value = serde_json::from_str(&files["rexc.json"]).unwrap();
    let modules = data["modules"].as_array().unwrap();
    assert_eq!(modules.len(), 2);
    assert_eq!(modules[0]["name"], "Device");
    let jobs = &modules[1];
    assert_eq!(jobs["implementation"], "rust");
    assert_eq!(jobs["source"], "src/rexc.rs");
    assert_eq!(jobs["members"][0]["parameters"][0]["typescriptType"], "bigint");
    assert_eq!(jobs["members"][1]["typescriptReturnType"], "number");
    assert_eq!(jobs["members"][0]["errorCodes"][1]["message"], "The queue is busy.");
    assert_eq!(jobs["members"][0]["errorCodes"][1]["fields"][0]["name"], "retryAfterMs");
    assert_eq!(jobs["members"][1]["minArity"], 1);
    assert!(files["typescript/Jobs.gen.ts"].contains(jobs["fingerprint"].as_str().unwrap()));
    assert_eq!(data["types"][3]["tag"], "state");
    assert_eq!(data["types"][3]["cases"][1]["fields"][0]["name"], "bytes");
}

#[test]
fn the_tagged_union_is_exhaustive_under_strict_typescript() {
    let output = Command::new(std::env::var_os("TSC").unwrap_or_else(|| "tsc".into()))
        .current_dir(fixture())
        .args([
            "--strict",
            "--exactOptionalPropertyTypes",
            "--ignoreConfig",
            "--noEmit",
            "--target",
            "ES2022",
            "--module",
            "ESNext",
            "--moduleResolution",
            "bundler",
            "usage.ts",
        ])
        .output()
        .expect("run tsc (set TSC to its path)");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
}

#[test]
fn lookup_preserves_available_functions_when_fingerprints_differ() {
    let output = Command::new(std::env::var_os("NODE").unwrap_or_else(|| "node".into()))
        .current_dir(fixture())
        .arg("lookup.mjs")
        .output()
        .expect("run Node");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn conflicting_union_shapes_name_the_members_through_nested_types() {
    let dir = scratch("two-shapes");
    let source = r#"
        #[derive(rexc::Union)]
        pub enum State { Idle, Running { done: u32 } }

        #[derive(rexc::Record)]
        pub struct Update { state: State }

        #[rexc::module]
        impl Local { pub fn update() -> Update { todo!() } }

        #[rexc::module(swift = "Remote")]
        pub trait Remote { fn state(&self) -> Option<State>; }
    "#;
    let manifest = project_file(&dir, source);
    let error = project::generate(&manifest, false).unwrap_err();
    for part in [codes::UNION_JS_SHAPES, "sample::State", "Local::update", "Remote::state", "help:"] {
        assert!(error.contains(part), "{error}");
    }
    let manifest = project_file(&dir, &source.replace("fn state(&self)", "#[rexc(rs)] fn state(&self)"));
    project::generate(&manifest, false).unwrap();
    project::generate(&manifest, true).unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_union_imported_from_a_platform_crate_cannot_change_shapes() {
    let dir = scratch("imported-union");
    let native = dir.join("native");
    let remote_manifest = native.join("Cargo.toml");
    write(
        &remote_manifest,
        "[package]\nname = \"native\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nrexc = \"*\"\n\n[workspace]\n",
    );
    write(
        &native.join("src/lib.rs"),
        r#"
        #[derive(rexc::Union)]
        pub enum State { Idle, Running { done: u32 } }
        #[rexc::module(kotlin = "example.RemoteModule")]
        pub trait Remote { fn state(&self) -> State; }
    "#,
    );
    let manifest = project_file(
        &dir.join("app"),
        r#"
        use native::State;
        #[rexc::module]
        impl Local { pub fn state() -> State { todo!() } }
    "#,
    );
    let mut package = std::fs::read_to_string(&manifest).unwrap();
    package.push_str("\n[dependencies]\nnative = { path = \"../native\" }\n");
    write(&manifest, &package);
    let error = project::generate(&manifest, false).unwrap_err();
    assert!(error.contains(codes::UNION_JS_SHAPES), "{error}");
    assert!(error.contains("sample::Local::state") && error.contains("native::Remote::state"), "{error}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn invalid_tags_cases_and_error_types_have_actionable_diagnostics() {
    let dir = scratch("diagnostics");
    let cases = [
        ("#[rexc(tag = \"\")] enum State { Idle }", "State", codes::UNION_TAG, "tag"),
        ("enum State { Value(i32) }", "State", codes::TAGGED_CASE, "name the field"),
        ("enum State { Value { r#type: i32 } }", "State", codes::TAGGED_CASE, "rename the field"),
        ("enum State { Idle }", "Result<State, MissingError>", codes::ERROR_CODES, "rexc::ErrorCodes"),
    ];
    for (union, returns, code, fix) in cases {
        let manifest = project_file(
            &dir,
            &format!(
            "#[derive(rexc::Union)] {union}\n#[rexc::module] impl Local {{ pub fn state() -> {returns} {{ todo!() }} }}"
        ),
        );
        let error = project::generate(&manifest, false).unwrap_err();
        assert!(error.contains(code) && error.contains(fix) && error.contains("help:"), "{error}");
        assert!(!dir.join("generated").exists());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rs_crates_write_no_native_facades_and_their_types_only_to_a_kotlin_package_they_name() {
    let dir = scratch("no-native");
    let manifest = project_file(
        &dir,
        r#"
        #[derive(rexc::Record)] pub struct State { value: u32 }
        #[derive(rexc::Record)] pub struct Huge { count: u64 }
        #[derive(rexc::Record)] pub struct Holder { huge: Huge }
        #[rexc::module] impl Local { pub fn state(holder: Holder) -> State { todo!() } }
    "#,
    );
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(files.keys().all(|path| !path.starts_with("swift/") && !path.starts_with("kotlin/")));
    let mut package = std::fs::read_to_string(&manifest).unwrap();
    package.push_str("\n[package.metadata.rexc]\nswift-dir = \"swift\"\nkotlin-package = \"sample\"\n");
    write(&manifest, &package);
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert!(files.contains_key("typescript/Local.gen.ts"));
    let native: Vec<&String> =
        files.keys().filter(|path| path.starts_with("swift/") || path.starts_with("kotlin/")).collect();
    assert_eq!(native, ["kotlin/sample/Types.kt"]);
    let kotlin = &files["kotlin/sample/Types.kt"];
    assert!(kotlin.contains("class State("), "{kotlin}");
    // Kotlin has no unsigned 64-bit integer, so neither the record with one nor what holds it is written.
    assert!(!kotlin.contains("Huge") && !kotlin.contains("Holder"), "{kotlin}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn crates_done_in_parallel_are_reported_in_the_order_given() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/crates");
    let mut arguments = vec!["check".to_string()];
    for name in ["missing-b", "rexc-rust-exports-fixture", "missing-a", "rexc-lifetimes-fixture", "missing-c"] {
        arguments.extend(["--manifest-path".into(), crates.join(name).join("Cargo.toml").display().to_string()]);
    }
    let check = |jobs: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rexc-codegen"));
        command.args(&arguments).env_remove("REXC_CODEGEN_JOBS");
        if let Some(jobs) = jobs {
            command.args(["--jobs", jobs]);
        }
        let output = command.output().unwrap();
        assert!(!output.status.success());
        (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
    };
    let on_every_core = check(None);
    let place = |name: &str| on_every_core.1.find(name).unwrap_or_else(|| panic!("{}", on_every_core.1));
    assert!(place("missing-b") < place("missing-a") && place("missing-a") < place("missing-c"));
    assert_eq!(on_every_core, check(Some("1")));
    assert_eq!(on_every_core, check(Some("3")));
}

#[test]
fn explain_describes_rust_export_errors() {
    for code in [
        codes::RUST_MODULE,
        codes::RUST_FUNCTION,
        codes::RUST_RESULT,
        codes::UNION_TAG,
        codes::TAGGED_CASE,
        codes::ERROR_CODES,
        codes::UNION_JS_SHAPES,
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_rexc-codegen")).args(["explain", code]).output().unwrap();
        assert!(output.status.success(), "{code}");
        assert!(String::from_utf8_lossy(&output.stdout).contains(codes::describe(code).unwrap()));
    }
}
