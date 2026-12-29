//! The TypeScript of types with `rexc::Json`, checked against serde: the fixture is compiled, its values are written and
//! read by serde, and TypeScript checks the same JSON against what is generated from the fixture's source.

use rexc_codegen::project;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[path = "fixtures/json_shared.rs"]
#[allow(dead_code)]
mod json_shared;
#[path = "fixtures/json_types.rs"]
#[allow(dead_code)]
mod json_types;

use json_shared::Color;
use json_types::*;

struct Crates(PathBuf);

impl Crates {
    fn new(name: &str) -> Crates {
        let dir = std::env::temp_dir().join(format!("rexc-codegen-json-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Crates(dir)
    }

    fn add(self, name: &str, dependencies: &[&str], source: &str) -> Crates {
        let dir = self.0.join(name);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let paths: String = dependencies.iter().map(|it| format!("{it} = {{ path = \"../{it}\" }}\n")).collect();
        let manifest = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nrexc = \"*\"\n{paths}\n[workspace]\n"
        );
        std::fs::write(dir.join("Cargo.toml"), manifest).unwrap();
        std::fs::write(dir.join("src/lib.rs"), source).unwrap();
        self
    }

    fn generate(&self, name: &str) -> Result<String, String> {
        project::generate(&self.0.join(name).join("Cargo.toml"), false)?;
        Ok(std::fs::read_to_string(self.0.join(name).join("generated/typescript/json.gen.ts")).unwrap_or_default())
    }
}

impl Drop for Crates {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn generate(source: &str) -> Result<String, String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    Crates::new(&format!("one-{}", NEXT.fetch_add(1, Ordering::Relaxed))).add("one", &[], source).generate("one")
}

fn fixture(name: &str) -> Crates {
    Crates::new(name).add("json-shared", &[], include_str!("fixtures/json_shared.rs")).add(
        "json-types",
        &["json-shared"],
        include_str!("fixtures/json_types.rs"),
    )
}

/// What a TypeScript compiler says of `file`: nothing when it is right.
fn typescript(file: &Path) -> String {
    let local = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../hosts/node/node_modules/.bin/tsc");
    let tsc = std::env::var_os("TSC").unwrap_or_else(|| if local.is_file() { local.into() } else { "tsc".into() });
    let output = std::process::Command::new(tsc)
        .args(["--ignoreConfig", "--noEmit", "--strict", "--target", "ES2022"])
        .arg(file)
        .output()
        .expect("TypeScript is required for this test: install the Node host dependencies or set TSC");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[derive(Default)]
struct Checks(String);

impl Checks {
    fn push(&mut self, ty: &str, value: &Value, wrong: bool) {
        let expected = if wrong { "// @ts-expect-error\n" } else { "" };
        self.0.push_str(&format!("{expected}check<{ty}>({value});\n"));
    }

    /// Rust writes `value`: it is of the type `ty`.
    fn writes(&mut self, ty: &str, value: impl serde::Serialize) {
        self.push(ty, &serde_json::to_value(value).unwrap(), false);
    }

    /// Serde accepts `value` as a `T`, and so does TypeScript as a `ty`.
    fn accepts<T: serde::de::DeserializeOwned>(&mut self, ty: &str, value: Value) {
        serde_json::from_value::<T>(value.clone()).map(|_| ()).unwrap_or_else(|e| panic!("{ty} {value}: {e}"));
        self.push(ty, &value, false);
    }

    /// Neither does.
    fn refuses<T: serde::de::DeserializeOwned>(&mut self, ty: &str, value: Value) {
        assert!(serde_json::from_value::<T>(value.clone()).is_err(), "{ty} {value}");
        self.push(ty, &value, true);
    }
}

fn window(maybe: Option<Color>, list: Vec<(String, f64)>) -> Window {
    Window {
        window_title: "a".into(),
        renamed: 1,
        both: 2,
        always: None,
        maybe,
        list,
        hidden: Hidden,
        only_written: true,
        point: [1.0, 2.0],
        bytes: [0; 32],
        names: [("a".to_string(), vec!["b".to_string()])].into(),
        alias: None,
        r#type: 'x',
        unit: (),
    }
}

#[test]
fn typescript_agrees_with_serde() {
    let mut checks = Checks::default();
    let c = &mut checks;
    c.writes("T.Window", window(None, vec![]));
    c.writes("T.Window", window(Some(Color(255)), vec![("a".into(), 1.5)]));
    let bytes = vec![0; 32];
    let read = json!({ "windowTitle": "", "kebab-name": 1, "read": 1, "point": [1, 2], "bytes": bytes, "names": {}, "type": "x", "unit": null });
    c.accepts::<Window>("T.RexcInputs.Window", read.clone());
    let with = |key: &str, value: Value| {
        let mut all = read.clone();
        all[key] = value;
        all
    };
    let without = |key: &str| {
        let mut all = read.clone();
        all.as_object_mut().unwrap().remove(key);
        all
    };
    c.accepts::<Window>("T.RexcInputs.Window", with("maybe", json!(null)));
    c.accepts::<Window>("T.RexcInputs.Window", with("list", json!([["a", 1]])));
    c.refuses::<Window>("T.RexcInputs.Window", with("list", json!(null)));
    c.refuses::<Window>("T.RexcInputs.Window", with("written", json!(1)));
    c.refuses::<Window>("T.RexcInputs.Window", with("hidden", json!(1)));
    c.refuses::<Window>("T.RexcInputs.Window", with("point", json!([1])));
    for key in ["windowTitle", "read", "names", "unit"] {
        c.refuses::<Window>("T.RexcInputs.Window", without(key));
    }

    c.writes("T.Meters", Meters(1.0));
    c.writes("T.Pair", Pair("a".into(), Hidden, None));
    c.refuses::<Pair>("T.Pair", json!(["a"]));
    c.writes("T.Marker", Marker);
    c.writes("T.Wrapper", Wrapper { inner: Meters(1.0) });
    c.writes("T.Side", Side::FarLeft);
    c.writes("T.Side", Side::Right);
    c.refuses::<Side>("T.Side", json!("Right"));

    for value in [
        External::NoValue,
        External::OneValue(Meters(1.0)),
        External::TwoValues(1, "a".into()),
        External::NamedValues { first_value: 1, second_value: 2 },
        External::Anything(true),
    ] {
        c.writes("T.External", value);
    }
    c.accepts::<External>("T.RexcInputs.External", json!({ "named_values": { "firstValue": 1 } }));
    c.refuses::<External>("T.RexcInputs.External", json!({ "named_values": {} }));
    c.refuses::<External>("T.RexcInputs.External", json!("one_value"));
    for value in [Internal::Empty, Internal::Point(Position { x: 1.0 }), Internal::Named { x: 1 }] {
        c.writes("T.Internal", value);
    }
    c.refuses::<Internal>("T.Internal", json!({ "kind": "Point" }));
    for value in [Adjacent::Empty, Adjacent::One(1), Adjacent::Two(1, 2), Adjacent::Named { x: 1 }] {
        c.writes("T.Adjacent", value);
    }
    c.refuses::<Adjacent>("T.Adjacent", json!({ "t": "One" }));
    let nested = Untagged::Map { entries: [("a".to_string(), Untagged::Nothing)].into() };
    c.writes("T.Untagged", Untagged::List(vec![Untagged::Text("a".into()), nested]));
    c.refuses::<Untagged>("T.Untagged", json!(1));

    c.writes("T.Choice", Choice::Value { value: "a".into(), more: 1 });
    c.writes("T.Choice", Choice::Preset { values: vec![] });
    c.accepts::<Choice>("T.RexcInputs.Choice", json!({ "value": "a" }));
    c.refuses::<Choice>("T.RexcInputs.Choice", json!({ "more": 1 }));
    // Any case's key can be read, and tells which it is.
    c.0.push_str(
        "export const choice = (it: T.Choice): string[] => (it.value === undefined ? it.values : [it.value]);\n",
    );

    for maybe in [None, Some(Extra { extra: 1 })] {
        c.writes("T.Flat", Flat { own: 1, position: Position { x: 1.0 }, maybe });
    }
    c.accepts::<Flat>("T.RexcInputs.Flat", json!({ "own": 1, "x": 1 }));
    c.refuses::<Flat>("T.RexcInputs.Flat", json!({ "own": 1 }));

    let last = Page { items: vec!["a".to_string()], next: None };
    let windows = Page { items: vec![Defaults::default()], next: None };
    c.writes("T.Pages", Pages { windows, text: Page { items: vec![], next: Some(Box::new(last)) } });
    c.accepts::<Pages>("T.RexcInputs.Pages", json!({ "windows": { "items": [{}] }, "text": { "items": ["a"] } }));
    c.refuses::<Pages>("T.RexcInputs.Pages", json!({ "windows": { "items": [{}] }, "text": { "items": [1] } }));
    c.accepts::<Defaults>("T.RexcInputs.Defaults", json!({ "b": "a" }));

    let object = json!({ "a": [1, null, { "b": true }] });
    for result in [Ok(1), Err("a".to_string())] {
        c.writes(
            "T.Maps",
            Maps {
                by_side: [(Side::Right, 1)].into(),
                by_number: [(1, true)].into(),
                by_flag: [(true, 1)].into(),
                anything: object.clone(),
                object: object.as_object().unwrap().clone(),
                result,
            },
        );
    }
    let maps = json!({ "by_side": { "left": 1 }, "by_number": {}, "by_flag": {}, "anything": 1, "object": {}, "result": { "Ok": 1 } });
    c.refuses::<Maps>("T.Maps", maps);

    c.writes("T.Functions", Functions { required: None, optional: None });
    c.writes("T.Functions", Functions { required: Some(255), optional: Some(255) });
    c.accepts::<Functions>("T.RexcInputs.Functions", json!({ "required": null, "optional": null }));
    c.refuses::<Functions>("T.RexcInputs.Functions", json!({}));
    c.writes("T.Borrowed", Borrowed { text: "a", cow: "b".into(), slice: &[1] });
    c.accepts::<Request>("T.Request", json!({ "defaults": {} }));
    c.refuses::<Request>("T.Request", json!({ "id": 1 }));
    c.writes("T.Converted", Converted(vec!['a']));
    c.writes("T.ByHand", ByHand { a: None });
    c.writes("T.ByHand", ByHand { a: Some(1) });
    c.writes("T.InCalls", InCalls { total_bytes: 1, other_bytes: 1 });

    let crates = fixture("serde");
    let text = crates.generate("json-types").unwrap();
    let file = crates.0.join("json-types/generated/typescript/check.ts");
    let start = "import type * as T from \"./json.gen\";\ndeclare function check<T>(value: T): void;\n";
    std::fs::write(&file, format!("{start}{}", checks.0)).unwrap();
    let errors = typescript(&file);
    assert!(errors.is_empty(), "{errors}\n{text}\n{}", checks.0);
}

#[test]
fn the_fixture_reads_as_expected() {
    let crates = fixture("text");
    let text = crates.generate("json-types").unwrap();
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/json_types.gen.ts");
    if std::env::var_os("REXC_UPDATE_FIXTURES").is_some() {
        std::fs::write(&expected, &text).unwrap();
    }
    assert_eq!(text, std::fs::read_to_string(&expected).unwrap_or_default(), "set REXC_UPDATE_FIXTURES to write it");
    assert!(!text.contains("Unused"), "a dependency's type that nothing names");
    // A second run has nothing to do, and one with a stale file says which type changed.
    let manifest = crates.0.join("json-types/Cargo.toml");
    assert_eq!(project::generate(&manifest, true).unwrap(), Vec::<String>::new());
    let source = include_str!("fixtures/json_types.rs").replace("pub own: u8", "pub own: String");
    std::fs::write(crates.0.join("json-types/src/lib.rs"), source).unwrap();
    let error = project::generate(&manifest, true).unwrap_err();
    assert!(error.contains("json.gen.ts"), "{error}");
}

#[test]
fn a_crate_with_nothing_else_is_found_and_its_file_follows_the_template() {
    let crates =
        Crates::new("template").add("one", &[], "#[derive(serde::Serialize, rexc::Json)]\npub struct A { a: u8 }\n");
    let manifest = crates.0.join("one/Cargo.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let setting = "[package.metadata.rexc]\ntypescript-dir = \".\"\ntypescript-file = \"-{name}.ts\"\n";
    std::fs::write(&manifest, format!("{text}{setting}")).unwrap();
    assert!(project::generate_declared(&manifest, false).unwrap().unwrap().contains(&"-json.ts".to_string()));
    // It goes when the last type does.
    std::fs::write(crates.0.join("one/src/lib.rs"), "").unwrap();
    project::generate(&manifest, false).unwrap();
    assert!(!crates.0.join("one/-json.ts").exists());
}

#[test]
fn names_are_found_where_rust_finds_them() {
    let shape = "#[derive(serde::Serialize, rexc::Json)] pub struct Shape { pub SIDE: u8 }\n";
    let crates = Crates::new("names")
        .add("left", &[], &shape.replace("SIDE", "left"))
        .add("right", &[], &shape.replace("SIDE", "right"))
        .add(
            "both",
            &["left", "right"],
            "mod a { pub type Id = u8; #[derive(serde::Serialize, rexc::Json)] pub struct A { id: Id, shape: right::Shape } }\n\
             mod b { pub type Id = String; use right::Shape; #[derive(serde::Serialize, rexc::Json)] pub struct B { id: Id, shape: Shape } }\n",
        )
        .add("neither", &["left", "right"], "#[derive(serde::Serialize, rexc::Json)] pub struct A { shape: Shape }\n")
        .add(
            "clash",
            &["left", "right"],
            "#[derive(serde::Serialize, rexc::Json)] pub struct A { l: left::Shape, r: right::Shape }\n",
        );
    let text = crates.generate("both").unwrap();
    assert!(text.contains("id: number;") && text.contains("id: string;"), "{text}");
    assert!(text.contains("right: number;") && !text.contains("left"), "{text}");
    for name in ["neither", "clash"] {
        let error = crates.generate(name).unwrap_err();
        assert!(error.contains("error[REXC0301]") && error.contains("Shape"), "{error}");
    }
}

#[test]
fn a_type_of_the_crate_wins_over_a_known_one_and_std_over_it() {
    let source = "#[derive(serde::Serialize, rexc::Json)] pub struct Path { own: u8 }\n\
         #[derive(serde::Serialize, rexc::Json)] pub struct A { mine: Path, theirs: std::path::PathBuf, std: Box<std::path::Path> }\n";
    let text = generate(source).unwrap();
    assert!(
        text.contains("mine: Path;") && text.contains("theirs: string;") && text.contains("std: string;"),
        "{text}"
    );
}

#[test]
fn what_it_cannot_tell_is_an_error_at_the_declaration() {
    let ser = "#[derive(serde::Serialize, rexc::Json)] pub struct A";
    for (source, code, message) in [
        (format!("{ser} {{ a: Instant }}"), "REXC0221", "field `a`: Rexc knows no JSON for `Instant`"),
        (
            format!("{ser} {{ #[serde(with = \"hex\")] a: u8 }}"),
            "REXC0221",
            "can't see what JSON `hex::serialize` is for",
        ),
        (format!("{ser} {{ #[serde(serialize_with = \"f\")] a: u8 }}"), "REXC0221", "JSON `f` is for"),
        (format!("{ser} {{ #[serde(renam = \"b\")] a: u8 }}"), "REXC0221", "unknown serde field attribute `renam`"),
        (format!("{ser} {{ #[cfg(unix)] a: u8 }}"), "REXC0105", "depend on how the crate is built"),
        (format!("{ser} {{ #[cfg_attr(unix, serde(skip))] a: u8 }}"), "REXC0105", "`A.a`"),
        (format!("{ser} {{ #[rexc(json = \"<\")] a: u8 }}"), "REXC0103", "is not a Rust type"),
        (format!("{ser} {{ #[rexc(json)] a: u8 }}"), "REXC0103", "for a whole struct or enum"),
        (format!("{ser} {{ a: std::collections::HashMap<Vec<u8>, u8> }}"), "REXC0221", "are not strings in JSON"),
        (format!("{ser}<const N: usize> {{ a: [u8; N] }}"), "REXC0109", "no const parameters"),
        ("#[derive(rexc::Json)] pub struct A { a: u8 }".into(), "REXC0221", "neither `Serialize` nor `Deserialize`"),
        ("#[cfg_attr(unix, derive(rexc::Json))] pub struct A { a: u8 }".into(), "REXC0105", "conditional"),
        (format!("{ser} {{ a: u8 }}\nmod b {{ {ser} {{ b: u8 }} }}"), "REXC0301", "both declare it"),
        (
            format!("{ser} {{ a: serde_json::Value, b: JsonValue }}\n{}", ser.replace("struct A", "struct JsonValue;")),
            "REXC0303",
            "a type named `JsonValue`",
        ),
    ] {
        let error = generate(&source).expect_err(&source);
        assert!(error.contains(&format!("error[{code}]")) && error.contains(message), "{source}\n{error}");
        assert!(error.contains("help: "), "{error}");
    }
}

#[test]
fn what_does_not_change_the_json_may_be_conditional() {
    let source = "#[cfg(unix)] mod a { #[derive(serde::Serialize, rexc::Json)] #[cfg_attr(test, derive(Debug))] pub struct A { a: u8 } }\n\
         #[cfg(test)] #[derive(serde::Serialize, rexc::Json)] pub struct OnlyTests { a: u8 }\n";
    let text = generate(source).unwrap();
    assert!(text.contains("type A") && !text.contains("OnlyTests"), "{text}");
}
