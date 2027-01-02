//! `generate --tests`: the clients of what only a crate's tests declare, beside the Rust of each.

use rexc_codegen::project;
use std::collections::BTreeMap;
use std::path::PathBuf;

struct Crate(PathBuf);

impl Drop for Crate {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Crate {
    fn new(files: &[(&str, &str)]) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = format!("rexc-codegen-tests-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let made = Self(std::env::temp_dir().join(id));
        let manifest = "[package]\nname = \"focus\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nrexc = \"*\"\n\n[workspace]\n";
        made.write("Cargo.toml", manifest);
        files.iter().for_each(|(file, text)| made.write(file, text));
        made
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn tests(&self, check: bool) -> Result<Vec<String>, String> {
        project::plan_tests(&self.0.join("Cargo.toml"), check)?.apply(&mut BTreeMap::new())
    }

    fn production(&self) -> Vec<String> {
        project::generate(&self.0.join("Cargo.toml"), false).unwrap()
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.0.join(file)).unwrap_or_else(|error| panic!("{file}: {error}"))
    }
}

const LIB: &str =
    "mod keeper;\nmod other { #[derive(serde::Serialize, rexc::Json)] pub struct Place { pub far: bool } }\n";
const KEEPER: &str = r#"
#[derive(serde::Serialize, serde::Deserialize, rexc::Json)]
struct Window { id: u32 }

#[cfg(all(test, unix))]
#[path = "tests/keeper_probe.rs"]
mod probe;

#[cfg(test)]
#[path = "tests/second.rs"]
mod second;
"#;
const PROBE: &str = r#"
use super::Window;
use crate::other::Place;
pub struct KeeperProbe;
#[derive(serde::Deserialize, rexc::Json)]
pub struct Setup { pub at: u8 }
#[rexc::commands]
impl KeeperProbe {
    fn focus(&self, setup: Setup, window: Window) -> Option<Window> { None }
    fn place(&self) -> Place { Place { far: true } }
}
"#;
/// With a type of the first one's name.
const SECOND: &str = r#"
use super::*;
pub struct SecondProbe;
#[derive(serde::Deserialize, rexc::Json)]
pub struct Setup { pub name: String }
#[rexc::commands]
impl SecondProbe { fn start(&self, setup: Setup) -> Window { Window { id: 1 } } }
"#;

fn focus() -> Crate {
    Crate::new(&[
        ("src/lib.rs", LIB),
        ("src/keeper.rs", KEEPER),
        ("src/tests/keeper_probe.rs", PROBE),
        ("src/tests/second.rs", SECOND),
    ])
}

#[test]
fn each_file_of_tests_has_a_client_beside_it_with_the_types_of_the_crate() {
    let made = focus();
    let written = made.tests(false).unwrap();
    let expected = ["keeper-probe-commands", "keeper-probe-json", "second-commands", "second-json"];
    assert_eq!(written, expected.map(|name| format!("src/tests/{name}.gen.ts")));
    let client = made.read("src/tests/keeper-probe-commands.gen.ts");
    assert!(
        client.contains("focus: (setup: Json.Setup, window: Json.Window) => Promise<Json.Window | null>;"),
        "{client}"
    );
    assert!(client.contains("import type * as Json from \"./keeper-probe-json.gen\";"), "{client}");
    let types = made.read("src/tests/keeper-probe-json.gen.ts");
    assert!(types.contains("far: boolean") && types.contains("id: number") && types.contains("at: number"), "{types}");
    assert!(!types.contains("name: string"), "{types}");
    let types = made.read("src/tests/second-json.gen.ts");
    assert!(types.contains("name: string") && types.contains("id: number") && !types.contains("at: number"), "{types}");
    assert_eq!(made.tests(true), Ok(Vec::new()));
    assert_eq!(made.tests(false), Ok(Vec::new()));
}

#[test]
fn an_app_gets_nothing_of_the_tests() {
    let made = focus();
    made.production();
    let types = made.read("generated/typescript/json.gen.ts");
    assert!(types.contains("Window") && !types.contains("Setup"), "{types}");
    assert!(!made.0.join("generated/typescript/commands.gen.ts").exists());
    // Neither removes what the other wrote.
    made.tests(false).unwrap();
    assert_eq!(made.production(), Vec::<String>::new());
    assert_eq!(made.tests(true), Ok(Vec::new()));
}

#[test]
fn tests_in_the_file_that_they_test_have_a_client_too() {
    let source = r#"
        pub struct App;
        #[rexc::commands]
        impl App { fn open(&self) {} }
        #[cfg(test)]
        struct Alone;
        #[cfg(test)]
        #[rexc::commands]
        impl Alone { fn alone(&self) -> u8 { 1 } }
        #[cfg(test)]
        mod tests {
            pub struct Probe;
            #[rexc::commands]
            impl Probe { fn count(&self) -> u8 { 1 } }
        }
    "#;
    let made = Crate::new(&[("src/lib.rs", source)]);
    assert_eq!(made.tests(false).unwrap(), ["src/lib-commands.gen.ts"]);
    let client = made.read("src/lib-commands.gen.ts");
    assert!(
        client.contains("createProbe") && client.contains("createAlone") && !client.contains("createApp"),
        "{client}"
    );
    made.production();
    let client = made.read("generated/typescript/commands.gen.ts");
    assert!(
        client.contains("createApp") && !client.contains("createProbe") && !client.contains("createAlone"),
        "{client}"
    );
}

#[test]
fn a_client_goes_with_its_rust_and_never_replaces_another_file() {
    let made = focus();
    made.tests(false).unwrap();
    made.write(
        "src/keeper.rs",
        &KEEPER.replace("mod second;", "mod second_one;").replace("second.rs", "second_one.rs"),
    );
    made.write("src/tests/second_one.rs", SECOND);
    assert!(made.tests(true).unwrap_err().contains("src/tests/second-commands.gen.ts"));
    made.tests(false).unwrap();
    assert!(!made.0.join("src/tests/second-commands.gen.ts").exists());
    assert!(made.0.join("src/tests/second-one-commands.gen.ts").exists());

    made.write("src/tests/second-one-commands.gen.ts", "export const mine = 1;\n");
    assert!(made.tests(false).unwrap_err().contains("REXC"));
    assert_eq!(made.read("src/tests/second-one-commands.gen.ts"), "export const mine = 1;\n");
}

#[test]
fn programs_and_integration_tests_have_clients_too() {
    let probe = |name: &str| {
        format!("pub struct {name};\n#[rexc::commands]\nimpl {name} {{ fn run(&self) -> Vec<Result<u8, String>> {{ vec![] }} }}\n")
    };
    let made = Crate::new(&[
        ("src/lib.rs", "pub type Result<T> = std::result::Result<T, String>;"),
        ("src/main.rs", "#[cfg(test)]\n#[path = \"tests/program_probe.rs\"]\nmod probe;\nfn main() {}\n"),
        ("src/tests/program_probe.rs", &probe("ProgramProbe")),
        ("tests/whole.rs", &probe("WholeProbe")),
    ]);
    assert_eq!(made.tests(false).unwrap(), ["src/tests/program-probe-commands.gen.ts", "tests/whole-commands.gen.ts"]);
    let client = made.read("tests/whole-commands.gen.ts");
    assert!(client.contains("Ok: number") && client.contains("Err: string"), "{client}");
    assert_eq!(made.tests(true), Ok(Vec::new()));
}

#[test]
fn a_file_that_a_library_and_a_program_share_has_one_client() {
    let tests = |path: &str| format!("#[cfg(test)]\n#[path = \"{path}\"]\nmod probe;\n");
    let made = Crate::new(&[
        ("src/lib.rs", &tests("tests/shared.rs")),
        ("src/bin/tool.rs", &format!("{}fn main() {{}}\n", tests("../tests/shared.rs"))),
        ("src/tests/shared.rs", "pub struct Shared;\n#[rexc::commands]\nimpl Shared { fn run(&self) {} }\n"),
    ]);
    assert_eq!(made.tests(false).unwrap(), ["src/tests/shared-commands.gen.ts"]);
    assert!(made
        .read("src/tests/shared-commands.gen.ts")
        .starts_with("// Generated by Rexc from the tests of focus (src/tests/shared.rs). Do not edit.\n"));
    assert_eq!(made.tests(true), Ok(Vec::new()));
}

/// `Result<T, E>` is Rust's, whatever alias another module has.
#[test]
fn an_alias_with_fewer_parameters_is_not_meant() {
    let source = "mod errors { pub type Result<T> = std::result::Result<T, String>; }\n#[cfg(test)]\nmod tests {\n    pub struct Probe;\n    #[rexc::commands]\n    impl Probe { fn all(&self) -> Vec<Result<u8, String>> { vec![] } }\n}\n";
    let made = Crate::new(&[("src/lib.rs", source)]);
    assert_eq!(made.tests(false).unwrap(), ["src/lib-commands.gen.ts"]);
}

#[test]
fn an_exported_function_needs_no_commands_of_its_own() {
    let typing = r#"
        use crate::keys::Key;
        /// What to press for `text`.
        #[cfg_attr(test, rexc::test_export)]
        fn strokes(text: &str, after: Option<&Key>) -> Option<Vec<Key>> { None }
        #[cfg_attr(test, rexc::test_export)]
        async fn send_all(keys: &[Key]) -> Result<(), String> { Ok(()) }
        fn hidden() {}
    "#;
    let keys = "#[derive(serde::Serialize, serde::Deserialize, rexc::Json)] pub struct Key { pub usage: u16 }";
    let made =
        Crate::new(&[("src/lib.rs", "mod keys;\nmod typing;\n"), ("src/keys.rs", keys), ("src/typing.rs", typing)]);
    assert_eq!(made.tests(false).unwrap(), ["src/typing-commands.gen.ts", "src/typing-json.gen.ts"]);
    let client = made.read("src/typing-commands.gen.ts");
    for part in [
        "export interface Typing {",
        "/** What to press for `text`. */",
        "strokes: (text: string, after: Json.Key | null) => Promise<Json.Key[] | null>;",
        "sendAll: (keys: Json.Key[]) => Promise<void>;",
        "export function createTyping(call: RexcCall): Typing {",
        "export const servesTyping = \"typing::__rexc_serve_strokes\";",
    ] {
        assert!(client.contains(part), "{part} is not in {client}");
    }
    assert!(!client.contains("hidden"), "{client}");
    made.production();
    assert!(!made.0.join("generated/typescript/commands.gen.ts").exists());
}

#[test]
fn commands_that_a_test_is_served_name_the_test_that_serves_them() {
    let source = r#"
        pub struct App;
        #[rexc::commands(test = App::with(&[1, 2], "a"))]
        impl App { fn open(&self) {} }
        #[cfg(test)]
        mod tests {
            #[derive(Default)]
            pub struct Probe;
            #[rexc::commands(test)]
            impl Probe { fn count(&self) -> u8 { 1 } }
            pub struct ByHand;
            #[rexc::commands]
            impl ByHand { fn count(&self) -> u8 { 1 } }
            pub struct Guarded;
            #[rexc::commands(test_entry = serve)]
            impl Guarded { fn count(&self) -> u8 { 1 } }
        }
    "#;
    let made = Crate::new(&[("src/lib.rs", source)]);
    assert_eq!(made.tests(false).unwrap(), ["src/lib-commands.gen.ts"]);
    let client = made.read("src/lib-commands.gen.ts");
    for part in [
        "export const servesApp = \"__rexc_serve_App\";",
        "export const servesProbe = \"tests::__rexc_serve_Probe\";",
        "createByHand",
        "export const servesGuarded = \"tests::serve\";",
        "export const Guarded = { crate: \"focus\", serves: servesGuarded, create: createGuarded };",
    ] {
        assert!(client.contains(part), "{part} is not in {client}");
    }
    assert!(!client.contains("servesByHand"), "{client}");
    made.production();
    let client = made.read("generated/typescript/commands.gen.ts");
    assert!(client.contains("createApp") && !client.contains("serves") && !client.contains("Probe"), "{client}");
}

#[test]
fn commands_take_no_other_argument() {
    for wrong in ["tests", "test = ", "test_entry", "test_entry = a::b", "name = \"a\"", "test = A, test"] {
        let source = format!(
            "#[cfg(test)]\nmod tests {{ struct A; #[rexc::commands({wrong})] impl A {{ fn run(&self) {{}} }} }}\n"
        );
        let error = Crate::new(&[("src/lib.rs", &source)]).tests(false).unwrap_err();
        assert!(error.contains("REXC0103") && error.contains("#[rexc::commands(test = Probe)]"), "{wrong}: {error}");
    }
}
