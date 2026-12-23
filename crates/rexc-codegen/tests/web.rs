use rexc_codegen::project;
use std::collections::BTreeMap;

fn generated(test: &str, source: &str) -> BTreeMap<String, String> {
    let dir = std::env::temp_dir().join(format!("rexc-web-{test}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = dir.join("Cargo.toml");
    std::fs::write(&manifest, "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n")
        .unwrap();
    std::fs::write(dir.join("src/lib.rs"), source).unwrap();
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    files
}

#[test]
fn containers_cast_to_the_declared_output_type() {
    let files = generated(
        "containers",
        r#"
        #[derive(rexc::Record)]
        struct OwnerUsageRow { count: Option<i32> }
        #[rexc::module]
        impl Usage {
            pub fn extension_usage() -> HashMap<String, OwnerUsageRow> { todo!() }
            pub fn owners() -> Vec<Option<OwnerUsageRow>> { todo!() }
            pub fn nested() -> Option<HashMap<String, Vec<Option<OwnerUsageRow>>>> { todo!() }
        }
    "#,
    );
    let web = &files["typescript/Usage.gen.web.ts"];
    for expected in
        ["Record<string, OwnerUsageRow>", "(OwnerUsageRow | null)[]", "Record<string, (OwnerUsageRow | null)[]> | null"]
    {
        assert!(web.contains(&format!("return (__out as {expected});")), "{web}");
    }
}

#[test]
fn a_listener_is_retained_for_the_call_and_dispatched_by_method() {
    let files = generated(
        "listener",
        r#"
        #[rexc::listener]
        trait LiveMountListener: Send + Sync { fn changed(&self); }
        #[rexc::object]
        impl View { pub fn mount(&self, owner: i32, listener: Arc<dyn LiveMountListener>) {} }
        #[rexc::module]
        impl Views { pub fn view() -> Arc<View> { todo!() } }
    "#,
    );
    let web = &files["typescript/View.gen.web.ts"];
    let mount = web.lines().find(|line| line.contains("mount(")).unwrap();
    for snippet in [
        "const __rexc_l1 = rexcWebRetainClosure((__call) =>",
        r#"case "changed": return listener();"#,
        r#"try { __call_mount(__self(), owner, __rexc_l1); } finally { rexcWebReleaseClosure(__rexc_l1); }"#,
    ] {
        assert!(mount.contains(snippet), "{mount}");
    }
    assert!(web.contains("import { rexcWebBind, rexcWebRetainClosure, rexcWebReleaseClosure, "), "{web}");
}

#[test]
fn imports_types_used_only_in_casts() {
    let files = generated(
        "casts",
        r#"
        #[derive(rexc::Record)]
        struct LiveViewOwner { id: String }
        #[rexc::object]
        impl View { pub fn placement(&self) -> LiveViewOwner { todo!() } }
        #[rexc::module]
        impl Views { pub fn view() -> Arc<View> { todo!() } }
        #[rexc::module(web = "Platform")]
        trait Owners { fn placement(&self) -> Option<LiveViewOwner>; }
    "#,
    );
    for name in ["View", "Owners"] {
        let web = &files[&format!("typescript/{name}.gen.web.ts")];
        assert!(web.lines().any(|line| line.starts_with("import type {") && line.contains("LiveViewOwner")), "{web}");
    }
}

#[test]
fn typescript_files_have_one_final_newline() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rexc-web-fixture/Cargo.toml");
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    for (name, text) in files.iter().filter(|(name, _)| name.ends_with(".ts")) {
        assert_eq!(text, &format!("{}\n", text.trim_end()), "{name}");
    }
    project::generate(&manifest, true).unwrap();
}

#[test]
fn nested_handles_import_their_object_wrappers() {
    let files = generated(
        "nested",
        r#"
        #[rexc::object]
        impl View { pub fn show(&self) {} }
        #[derive(rexc::Record)]
        struct Row { view: Arc<View> }
        #[derive(rexc::Union)]
        enum State { Empty, Visible { rows: Vec<Option<Row>> } }
        #[rexc::module]
        impl Views { pub fn echo(state: State) -> State { todo!() } }
    "#,
    );
    let web = &files["typescript/Views.gen.web.ts"];
    for snippet in [
        "import { encodeView, decodeView }",
        "encodeView(value.view)",
        "decodeView(value.view)",
        "encodeRow(item)",
        "decodeRow(item)",
    ] {
        assert!(web.contains(snippet), "{web}");
    }
}

/// The two checked-in crates of a split module: `rexc-dependency-fixture` declares a listener, an object and a record
/// that holds the object; `rexc-dependent-fixture` declares the `#[rexc::module]` that uses them.
fn split_module() -> (std::path::PathBuf, std::path::PathBuf) {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/crates");
    (crates.join("rexc-dependency-fixture"), crates.join("rexc-dependent-fixture"))
}

#[test]
fn a_dependency_s_listeners_and_objects_behave_as_the_crate_s_own_on_web() {
    let (dependency, dependent) = split_module();
    for crate_dir in [&dependency, &dependent] {
        project::generate(&crate_dir.join("Cargo.toml"), true).unwrap();
    }
    // The declaring crate's types declare the object and listener its wrapper names, though no module of its own hands
    // them out; its rexc.json lists none, so the host registers them only under the crate whose module does.
    let types = std::fs::read_to_string(dependency.join("generated/typescript/types.gen.ts")).unwrap();
    for declaration in
        ["export interface Watch extends Disposable {", "export type Progress = (bytes: bigint) => void;"]
    {
        assert!(types.contains(declaration), "{types}");
    }
    let manifest = std::fs::read_to_string(dependency.join("generated/rexc.json")).unwrap();
    assert!(!manifest.contains("\"objects\"") && !manifest.contains("\"listeners\""), "{manifest}");
    // The wrapper of a dependency's object is that crate's, imported from where it writes it.
    let wrapper = r#"import { encodeWatch, decodeWatch } from "../../../rexc-dependency-fixture/generated/typescript/Watch.gen.web.ts";"#;
    let web = std::fs::read_to_string(dependent.join("generated/typescript/Streams.gen.web.ts")).unwrap();
    let line = |member: &str| {
        web.lines()
            .find(|line| line.trim_start().trim_start_matches("async ").starts_with(member))
            .unwrap_or_else(|| panic!("{web}"))
    };
    // A dependency's listener is retained and dispatched as the crate's own.
    for member in ["watch(", "settle("] {
        assert!(
            line(member).contains("rexcWebRetainClosure") && line(member).contains("__call_"),
            "{}",
            line(member)
        );
    }
    assert!(line("open(").contains("return decodeWatch(__out);"), "{}", line("open("));
    assert!(line("cancel(").contains("encodeWatch(watch)"), "{}", line("cancel("));
    let group = line("group(");
    assert!(
        group.contains("rexcWebEncode.list(items, (item) => encodeWatch(item))")
            && group.contains("decodeWatchGroup(__out)"),
        "{group}"
    );
    assert!(web.contains(wrapper), "{web}");
    assert!(web.contains("return { ...value, items: value.items.map((item) => decodeWatch(item)) };"), "{web}");

    let bundle = std::fs::read_to_string(dependent.join("generated/typescript/Bundle.gen.web.ts")).unwrap();
    for expected in [
        wrapper,
        r#"add(watch: RexcInputs.Watch) { __call_add(__self(), encodeWatch(watch)); },"#,
        r#"first() { const __out = __call_first(__self()); return (__out == null ? null : decodeWatch(__out)); },"#,
    ] {
        assert!(bundle.contains(expected), "{bundle}");
    }
    let listen = bundle.lines().find(|line| line.contains("listen(")).unwrap();
    assert!(listen.contains("rexcWebRetainClosure") && listen.contains("__call_listen(__self(), __rexc_l0)"), "{listen}");
}

#[test]
fn web_spec_resolves_custom_typescript_output() {
    let dir = std::env::temp_dir().join(format!("rexc-web-layout-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = dir.join("Cargo.toml");
    std::fs::write(
        &manifest,
        r#"
        [package]
        name = "layout"
        version = "0.1.0"
        edition = "2021"
        [package.metadata.rexc]
        typescript-dir = "src/generated"
        [workspace]
    "#,
    )
    .unwrap();
    std::fs::write(
        dir.join("src/lib.rs"),
        r#"
        #[derive(rexc::Record)]
        struct Location { x: i32 }
        #[rexc::module(web = "Platform")]
        trait MapView { fn move_to(&self, point: &Location) -> Location; }
    "#,
    )
    .unwrap();
    project::generate(&manifest, false).unwrap();
    project::generate(&manifest, true).unwrap();
    let check = std::process::Command::new(std::env::var_os("TSC").unwrap_or_else(|| "tsc".into()))
        .current_dir(&dir)
        .args([
            "--noEmit",
            "--strict",
            "--module",
            "ESNext",
            "--moduleResolution",
            "bundler",
            "generated/web/MapViewSpec.ts",
        ])
        .output()
        .expect("run tsc");
    std::fs::remove_dir_all(dir).unwrap();
    assert!(
        check.status.success(),
        "{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
}
