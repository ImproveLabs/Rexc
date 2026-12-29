//! `#[rexc::commands]`: the fixture is compiled and called, and TypeScript checks the client generated from its source.

use rexc_codegen::project;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[path = "fixtures/commands.rs"]
mod commands;
#[path = "fixtures/json_shared.rs"]
#[allow(dead_code)]
mod json_shared;

use commands::{Bell, Desk};

struct Crate(PathBuf);

impl Drop for Crate {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Generates a crate of `source` that depends on the shared fixture, and gives the folder of its TypeScript.
fn generate(source: &str) -> Result<(Crate, PathBuf), String> {
    generate_from("lib.rs", source)
}

fn generate_from(file: &str, source: &str) -> Result<(Crate, PathBuf), String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = format!("rexc-codegen-commands-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let root = Crate(std::env::temp_dir().join(id));
    let shared = include_str!("fixtures/json_shared.rs");
    for (name, dependency, source) in
        [("json-shared", "", shared), ("desk", "json-shared = { path = \"../json-shared\" }\n", source)]
    {
        let dir = root.0.join(name);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let manifest = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nrexc = \"*\"\nserde_json = \"*\"\n{dependency}\n[workspace]\n"
        );
        std::fs::write(dir.join("Cargo.toml"), manifest).unwrap();
        std::fs::write(dir.join("src").join(if name == "desk" { file } else { "lib.rs" }), source).unwrap();
    }
    project::generate(&root.0.join("desk/Cargo.toml"), false)?;
    let typescript = root.0.join("desk/generated/typescript");
    Ok((root, typescript))
}

fn call(desk: &Desk, command: &str, arguments: Value) -> Result<Value, Value> {
    rexc::block_on(desk.call(command, arguments))
}

#[test]
fn a_command_is_called_with_json() {
    let desk = Desk { user: "Ada".into() };
    assert_eq!(Desk::COMMANDS, ["addNote", "notes", "close", "refuse", "raw"]);
    assert_eq!(call(&desk, "addNote", json!({ "note": { "theText": "abc" }, "at": 1 })), Ok(json!(3)));
    // An `Option` may be left out.
    assert_eq!(call(&desk, "addNote", json!({ "note": { "theText": "" } })), Err(json!("Ada wrote nothing")));
    assert_eq!(call(&desk, "notes", json!({})), Ok(json!([{ "theText": "a" }])));
    assert_eq!(call(&desk, "close", Value::Null), Ok(Value::Null));
    assert_eq!(call(&desk, "refuse", json!({})), Err(json!({ "theText": "no" })));
    assert_eq!(call(&desk, "raw", json!({ "value": [1], "type": true })), Ok(json!([1])));
    assert_eq!(rexc::block_on(Bell.call("ring", json!({ "times": 2 }))), Ok(json!(2)));
}

#[test]
fn what_a_client_got_wrong_rejects_the_call() {
    let desk = Desk { user: "Ada".into() };
    let error = |command, arguments| call(&desk, command, arguments).unwrap_err().as_str().unwrap().to_string();
    assert_eq!(error("rawJson", json!({})), "Desk has no command `rawJson`");
    assert_eq!(error("addNote", json!({})), "addNote: `note` is missing");
    assert_eq!(error("addNote", json!([])), "addNote: the arguments are not an object");
    let wrong = error("addNote", json!({ "note": { "theText": 1 } }));
    assert!(wrong.starts_with("addNote: `note` is wrong: invalid type"), "{wrong}");
}

/// A host such as Tauri runs a call on another thread.
#[test]
fn a_call_can_move_to_another_thread() {
    fn moves(_: impl Send) {}
    moves(Desk { user: String::new() }.call("notes", Value::Null));
}

#[test]
fn the_client_reads_as_expected_and_has_the_types_of_the_commands() {
    let (_crate, typescript) = generate(include_str!("fixtures/commands.rs")).unwrap();
    let client = std::fs::read_to_string(typescript.join("commands.gen.ts")).unwrap();
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/commands.gen.ts");
    if std::env::var_os("REXC_UPDATE_FIXTURES").is_some() {
        std::fs::write(&expected, &client).unwrap();
    }
    assert_eq!(client, std::fs::read_to_string(expected).unwrap_or_default());

    let check = typescript.join("check.ts");
    std::fs::write(
        &check,
        r#"import { createBell, createDesk, type Desk } from "./commands.gen";
import type { Note, RexcInputs } from "./json.gen";
const desk: Desk = createDesk(async (command, args) => [command, args]);
export const length: Promise<number> = desk.addNote({ theText: "a", color: null } satisfies RexcInputs.Note, null);
export const notes: Promise<Note[]> = desk.notes();
export const closed: Promise<void> = desk.close();
export const raw = desk.raw({ any: [1, "json"] }, true);
export const rung: Promise<number> = createBell(async () => 1).ring(1);
// @ts-expect-error
desk.addNote({ text: "a" }, null);
// @ts-expect-error
desk.raw(undefined, true);
// @ts-expect-error
desk.rawJson(1, true);
"#,
    )
    .unwrap();
    let local = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../hosts/node/node_modules/.bin/tsc");
    let tsc = std::env::var_os("TSC").unwrap_or_else(|| if local.is_file() { local.into() } else { "tsc".into() });
    let output = std::process::Command::new(tsc)
        .args(["--ignoreConfig", "--noEmit", "--strict", "--target", "ES2022", "--module", "ESNext"])
        .args(["--moduleResolution", "bundler", "--noUnusedLocals"])
        .arg(&check)
        .output()
        .expect("TypeScript is required for this test: install the Node host dependencies or set TSC");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}

#[test]
fn a_type_can_be_imported_under_another_name() {
    let source = r#"
        mod sound { #[derive(serde::Serialize, rexc::Json)] pub struct View { pub volume: u8 } }
        mod light { #[derive(serde::Serialize, rexc::Json)] #[serde(rename = "LightView")] pub struct View { pub on: bool } }
        /// Not what `desk` calls `Shade`.
        mod other { #[derive(serde::Serialize, rexc::Json)] pub struct Shade { pub dark: bool } }
        mod lights { pub use super::light as inner; pub use inner::View as Lamp; }
        use json_shared as elsewhere;
        mod desk {
            use crate::{light::View as LightView, sound::{self, View as SoundView}};
            use json_shared::Color as Shade;
            use serde_json as json;
            use serde_json::Value as Any;
            use std::collections::HashMap as Table;
            pub struct Desk;
            #[rexc::commands]
            impl Desk {
                fn light(&self, any: Any) -> LightView {}
                fn sound(&self) -> SoundView {}
                fn again(&self) -> Vec<sound::View> {}
                fn shade(&self, any: json::Value) -> Shade {}
                fn through(&self) -> crate::lights::Lamp {}
                fn color(&self) -> crate::elsewhere::Color {}
                fn table(&self) -> Table<String, SoundView> {}
            }
        }
    "#;
    let (_crate, typescript) = generate(source).unwrap();
    let client = std::fs::read_to_string(typescript.join("commands.gen.ts")).unwrap();
    for line in [
        "light: (any: Json.JsonValue) => Promise<Json.LightView>;",
        "sound: () => Promise<Json.View>;",
        "again: () => Promise<Json.View[]>;",
        "shade: (any: Json.JsonValue) => Promise<Json.Color>;",
        "through: () => Promise<Json.LightView>;",
        "color: () => Promise<Json.Color>;",
        "table: () => Promise<{ [key: string]: Json.View }>;",
    ] {
        assert!(client.contains(line), "{line}: {client}");
    }
}

/// Such as a desktop app, whose window calls it.
/// By its last name alone it would be the wrong one.
#[test]
fn a_type_of_a_crate_that_is_not_read_is_not_taken_for_another() {
    let source = r#"
        mod own { #[derive(serde::Serialize, rexc::Json)] pub struct View { pub on: bool } }
        use rexc as other;
        pub struct Desk;
        #[rexc::commands]
        impl Desk { fn view(&self) -> crate::other::View {} }
    "#;
    let without = generate(source).map(|_| ()).unwrap_err();
    assert!(without.contains("REXC0221") && without.contains("no JSON for `crate :: other :: View`"), "{without}");
}

#[test]
fn a_crate_that_is_only_a_program_has_commands() {
    let source = include_str!("fixtures/commands.rs");
    let client = |file| {
        let (_crate, typescript) = generate_from(file, source).unwrap();
        std::fs::read_to_string(typescript.join("commands.gen.ts")).unwrap()
    };
    assert_eq!(client("main.rs"), client("lib.rs"));
}

#[test]
fn what_no_client_could_call_is_an_error_at_the_declaration() {
    let error = |item: &str| {
        let source = format!(
            "pub struct Desk;\nmod inside {{ pub struct Hidden; }}\n#[rexc::commands]\nimpl Desk {{ {item} }}\n"
        );
        generate(&source).map(|_| ()).unwrap_err()
    };
    for (item, code, says) in [
        ("fn a() {}", "REXC0222", "takes `&self` first"),
        ("fn a(&mut self) {}", "REXC0222", "takes `&self` first"),
        ("fn a(&self, name: &str) {}", "REXC0222", "`name` borrows"),
        ("fn a<T>(&self, it: T) {}", "REXC0222", "no type parameters"),
        ("fn a(&self, (x, y): (u8, u8)) {}", "REXC0222", "is a name"),
        ("const A: u8 = 1;", "REXC0222", "every item of the impl is a command"),
        ("fn a(&self, default: u8) {}", "REXC0303", "parameter `default`"),
        ("fn call(&self) {}", "REXC0303", "adds a `call`"),
        ("fn a_b(&self) {} #[rexc(name = \"aB\")] fn c(&self) {}", "REXC0302", "two commands are named `aB`"),
        ("#[cfg(unix)] fn a(&self) {}", "REXC0105", ""),
        ("#[rexc(hidden)] fn a(&self) {}", "REXC", "no argument `hidden`"),
        ("fn a(&self) -> Hidden { Hidden }", "REXC0221", "no JSON for `Hidden`"),
    ] {
        let text = error(item);
        assert!(text.contains(code) && text.contains(says) && text.contains("Desk"), "{item}: {text}");
    }
}
