//! Flatcap packages: the modules of one generated crate, each read as the crate it would be alone.

use rexc_codegen::project;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rexc-codegen-flatcap-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// A package of the fixture: its folder under `packages/`, its name as a crate, `[package.metadata.rexc]`'s one line,
/// the names of the packages it lists, and its files. The files are as they are in a crate, with `{root}` for the path
/// to the crate's root, `{packages}` for what leads to another crate and `{all}` for what does from any module.
struct Package {
    path: &'static str,
    name: &'static str,
    metadata: Option<(&'static str, &'static str)>,
    uses: &'static [&'static str],
    files: &'static [(&'static str, &'static str)],
}

const PACKAGES: &[Package] = &[
    Package {
        path: "acme/shapes",
        name: "acme_shapes",
        metadata: None,
        uses: &["acme_shapes__lib_units"],
        files: &[
            (
                "+.rs",
                r#"
mod solids;
pub use solids::Solid;
use acme_shapes__lib_units::Metres;
#[derive(rexc::Record)]
pub struct Point { pub x: f64, pub at: Metres }
#[rexc::export(typescript)]
pub const SIDES: u32 = acme_shapes__lib_units::HALF * 2;
"#,
            ),
            (
                "solids.rs",
                r#"
use {root}::Point;
#[derive(rexc::Record)]
pub struct Solid { pub corner: Point }
"#,
            ),
        ],
    },
    Package {
        path: "acme/shapes/_lib/units",
        name: "acme_shapes__lib_units",
        metadata: None,
        uses: &[],
        files: &[(
            "+.rs",
            r#"
#[derive(rexc::Record)]
pub struct Metres { pub value: f64 }
pub const HALF: u32 = 2;
#[rexc::service]
pub trait Lock: Send + Sync {}
#[rexc::service]
pub trait Bolt: Send + Sync {}
"#,
        )],
    },
    Package {
        path: "acme/door",
        name: "acme_door",
        metadata: Some(("swift-dir", "swift")),
        uses: &["acme_shapes", "acme_shapes__lib_units"],
        files: &[
            (
                "+.rs",
                r#"
mod hinge;
mod door;
pub use door::Key;
use acme_shapes::Point;
#[derive(rexc::Union)]
pub enum Side { Left { at: Point }, Right }
"#,
            ),
            (
                "door.rs",
                r#"
use {packages}{acme_shapes::{Point, Solid}, acme_shapes__lib_units::Metres};
use {root}::{hinge::pin::Pin, Side};
#[rexc::module(kotlin = "com.acme.DoorModule", swift = "DoorModule")]
pub trait Door {
    fn corner(&self, of: Solid) -> Point;
    fn side(&self, pin: Pin) -> Side;
    fn width(&self) -> Metres;
}
#[derive(Default)]
pub struct Key;
#[rexc::provide]
impl {packages}acme_shapes__lib_units::Lock for Key {}
#[rexc::provide]
impl {all}acme_shapes__lib_units::Bolt for Key {}
"#,
            ),
            ("hinge.rs", "pub mod pin;\n"),
            (
                "hinge/pin.rs",
                r#"
use {packages}acme_shapes__lib_units::Metres;
use {root}::Side;
#[derive(rexc::Record)]
pub struct Pin { pub length: Metres, pub side: Side }
"#,
            ),
        ],
    },
];

const SETTINGS: &str = "[workspace.metadata.rexc]\ntypescript-dir = \".\"\ntypescript-file = \"-{name}.ts\"\nmanifest-dir = \".\"\nmanifest-file = \"-rexc.json\"\n";

/// The packages as crates, each with a `Cargo.toml`.
fn crates(dir: &Path) {
    let members: Vec<_> = PACKAGES.iter().map(|package| format!("packages/{}", package.path)).collect();
    write(&dir.join("Cargo.toml"), &format!("[workspace]\nresolver = \"2\"\nmembers = {members:?}\n\n{SETTINGS}"));
    for package in PACKAGES {
        let folder = dir.join("packages").join(package.path);
        let dependencies: String = package
            .uses
            .iter()
            .map(|name| {
                let path = PACKAGES.iter().find(|other| other.name == *name).unwrap().path;
                format!("{name} = {{ path = {:?} }}\n", dir.join("packages").join(path))
            })
            .collect();
        let metadata = package
            .metadata
            .map_or(String::new(), |(key, value)| format!("[package.metadata.rexc]\n{key} = {value:?}\n"));
        write(
            &folder.join("Cargo.toml"),
            &format!(
                "[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\npath = \"+.rs\"\n\n{metadata}\n[dependencies]\nrexc = \"*\"\n{dependencies}",
                package.name
            ),
        );
        for (file, source) in package.files {
            let source = source.replace("{root}", "crate");
            write(&folder.join(file), &source.replace("{packages}", "").replace("{all}", ""));
        }
    }
}

/// A crate outside `packages/`, which says `{shared}` for what leads to a package.
const APP: &str = r#"
mod keys;
pub use keys::Key;
use {shared}{acme_shapes::Point, {units}::{Lock, Metres}};
#[rexc::module(kotlin = "com.acme.AppModule")]
pub trait App {
    fn go(&self, at: Point) -> Metres;
}
#[rexc::export(typescript)]
pub const QUARTER: u32 = {shared}{units}::HALF / 2;
"#;
const APP_KEYS: &str = r#"
use {shared}{units};
#[derive(Default)]
pub struct Key;
#[rexc::provide]
impl {units}::Lock for Key {}
#[rexc::provide]
impl {shared}{units}::Bolt for Key {}
"#;

fn app(dir: &Path, dependencies: &str, shared: &str, units: &str) {
    write(
        &dir.join("app/Cargo.toml"),
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nrexc = \"*\"\n{dependencies}\n\n[package.metadata.rexc]\nmanifest-file = \"-rexc.json\"\n"
        ),
    );
    for (file, source) in [("lib.rs", APP), ("keys.rs", APP_KEYS)] {
        write(&dir.join("app/src").join(file), &source.replace("{shared}", shared).replace("{units}", units));
    }
}

fn module(name: &str) -> String {
    name.replace("__", "_")
}

/// The same packages as Flatcap has them: modules of the crate `acme`.
fn shared(dir: &Path) {
    write(&dir.join("Cargo.toml"), &format!("[workspace]\nresolver = \"2\"\nmembers = [\"packages\"]\n\n{SETTINGS}"));
    let npm = |package: &Package| format!("@-/{}", package.path.replace('/', "."));
    let (mut listed, mut modules) = (String::new(), String::new());
    for package in PACKAGES {
        let (name, path) = (module(package.name), package.path);
        let metadata = package
            .metadata
            .map_or(String::new(), |(key, value)| format!(", metadata = {{ rexc = {{ {key} = {value:?} }} }}"));
        listed += &format!("{name} = {{ name = {:?}, path = {path:?}{metadata} }}\n", npm(package));
        modules += &format!("#[path = \"{path}/+.rs\"]\npub mod {name};\n");
        let folder = dir.join("packages").join(path);
        let uses = package.uses.iter().map(|name| PACKAGES.iter().find(|other| other.name == *name).unwrap());
        let dependencies: BTreeMap<_, _> =
            uses.map(|used| (npm(used), "workspace:*")).chain([("rexc".to_string(), "catalog:")]).collect();
        write(
            &folder.join("package.json"),
            &serde_json::json!({ "name": npm(package), "cargo": { "dependencies": dependencies } }).to_string(),
        );
        // `pub use`, so that these lines would be found if Rexc read them.
        let lines: String = package
            .uses
            .iter()
            .map(|used| match module(used) {
                name if name == *used => format!("pub use crate::{name};\n"),
                name => format!("pub use crate::{name} as {used};\n"),
            })
            .collect();
        write(
            &folder.join("-packages.rs"),
            &format!("{lines}#[derive(rexc::Record)]\npub struct Unread {{ pub x: f64 }}\n"),
        );
        for (file, source) in package.files {
            // `super` as often as the file is deep: `door.rs` is one module below the entry file, `hinge/pin.rs` two.
            let up = "super::".repeat(file.matches('/').count() + 1);
            let source = source.replace("{root}", up.trim_end_matches("::"));
            let source = source.replace("{packages}", &up);
            // `crate` is the shared crate, which has the modules' own names.
            let source = source.replace("{all}acme_shapes__lib_units", "crate::acme_shapes_lib_units");
            let include = if *file == "+.rs" { "include!(\"-packages.rs\");\n" } else { "" };
            write(&folder.join(file), &format!("{include}{source}"));
        }
    }
    write(&dir.join("packages/-lib.rs"), &modules);
    write(
        &dir.join("packages/Cargo.toml"),
        &format!(
            "[package]\nname = \"acme\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.flatcap]\n{listed}\n[lib]\npath = \"-lib.rs\"\n\n[dependencies]\nrexc = {{ version = \"*\", optional = true }}\n"
        ),
    );
}

#[test]
fn a_package_generates_the_files_it_did_as_a_crate() {
    let (before, after) = (scratch("before"), scratch("after"));
    crates(&before);
    shared(&after);
    for package in PACKAGES {
        let folder = Path::new("packages").join(package.path);
        let files = |manifest: PathBuf| project::files(&project::read(&manifest).unwrap()).unwrap();
        let old = files(before.join(&folder).join("Cargo.toml"));
        let new = files(after.join(&folder).join("package.json"));
        // Two underscores in a row are one in the name of a module.
        let old: BTreeMap<_, _> =
            old.into_iter().map(|(file, text)| (file, text.replace("shapes__lib", "shapes_lib"))).collect();
        assert!(old["-rexc.json"].contains("\"modules\""));
        assert!(!new["-rexc.json"].contains("Unread"));
        assert_eq!(old.keys().collect::<Vec<_>>(), new.keys().collect::<Vec<_>>());
        for (file, text) in &old {
            assert_eq!(text, &new[file], "{}: {file}", package.name);
        }
    }
    // Its own `[package.metadata.rexc]`, then the workspace's, say where they go.
    let written = project::generate(&after.join("packages/acme/door/package.json"), false).unwrap();
    for start in ["swift/generated/", "generated/android/kotlin/", "-Door.ts", "-rexc.json"] {
        assert!(written.iter().any(|file| file.starts_with(start)), "{start}: {written:?}");
    }
    let _ = (std::fs::remove_dir_all(&before), std::fs::remove_dir_all(&after));
}

#[test]
fn a_crate_that_uses_packages_generates_the_files_it_did_when_they_were_crates() {
    let (before, after) = (scratch("app-before"), scratch("app-after"));
    crates(&before);
    let path = |name: &str| PACKAGES.iter().find(|package| package.name == name).unwrap().path;
    let (shapes, units) = (path("acme_shapes"), path("acme_shapes__lib_units"));
    let dependencies = format!(
        "acme_shapes = {{ path = \"../packages/{shapes}\" }}\nacme_shapes__lib_units = {{ path = \"../packages/{units}\" }}"
    );
    app(&before, &dependencies, "", "acme_shapes__lib_units");
    shared(&after);
    write(
        &after.join("packages/-apps/Cargo.toml"),
        "[package]\nname = \"acme-apps\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nacme_shapes = []\nacme_shapes_lib_units = []\nacme_door = []\n",
    );
    write(&after.join("packages/-apps/src/lib.rs"), "");
    // A package is taken as a feature, or as the feature for its default features, or by a feature of the crate.
    let dependencies = "acme = { package = \"acme-apps\", path = \"../packages/-apps\", features = [\"acme_shapes+default\"] }\n\n[features]\nunits = [\"acme/acme_shapes_lib_units\"]";
    app(&after, dependencies, "acme::", "acme_shapes_lib_units");
    let files = |dir: &Path| project::files(&project::read(&dir.join("app/Cargo.toml")).unwrap()).unwrap();
    let member = |dir: &Path| {
        let workspace = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        write(&dir.join("Cargo.toml"), &workspace.replace("members = [", "members = [\"app\", "));
    };
    member(&before);
    let old: BTreeMap<_, _> =
        files(&before).into_iter().map(|(file, text)| (file, text.replace("shapes__lib", "shapes_lib"))).collect();
    assert!(old["-rexc.json"].contains("acme_shapes_lib_units::Lock"), "{}", old["-rexc.json"]);
    // The packages can be in another workspace than the crate, or in the same one.
    let manifest = std::fs::read_to_string(after.join("app/Cargo.toml")).unwrap();
    write(&after.join("app/Cargo.toml"), &format!("{manifest}\n[workspace]\n\n{SETTINGS}"));
    assert_eq!(old, files(&after));
    write(&after.join("app/Cargo.toml"), &manifest);
    member(&after);
    assert_eq!(old, files(&after));
    let _ = (std::fs::remove_dir_all(&before), std::fs::remove_dir_all(&after));
}

#[test]
fn packages_are_found_as_workspace_members() {
    let dir = scratch("members");
    shared(&dir);
    write(
        &dir.join("app/Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nrexc = \"*\"\n",
    );
    write(&dir.join("app/src/lib.rs"), "");
    let workspace = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    write(&dir.join("Cargo.toml"), &workspace.replace("[\"packages\"]", "[\"app\", \"packages\"]"));
    let packages = dir.join("packages/acme");
    let found = project::workspace_rexc_manifests(&dir.join("Cargo.toml")).unwrap();
    let expected = [
        dir.join("app/Cargo.toml"),
        packages.join("door/package.json"),
        packages.join("shapes/_lib/units/package.json"),
        packages.join("shapes/package.json"),
    ];
    assert_eq!(found.into_iter().collect::<std::collections::BTreeSet<_>>(), expected.into_iter().collect());
    // From a package, its shared crate's workspace is read.
    for manifest in [dir.join("Cargo.toml"), packages.join("door/package.json")] {
        let units = project::manifest_of(&manifest, "acme_shapes_lib_units").unwrap();
        assert_eq!(units, packages.join("shapes/_lib/units/package.json"));
    }
    write(&packages.join("window/package.json"), "{ \"name\": \"@-/acme.window\", \"cargo\": {} }");
    let error = project::read(&packages.join("window/package.json")).err().unwrap();
    assert!(error.contains("error[REXC0403]") && error.contains("flatcap generate"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_shared_crate_that_does_not_say_where_its_packages_are_is_an_error() {
    let dir = scratch("no-path");
    shared(&dir);
    let manifest = dir.join("packages/Cargo.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    write(&manifest, &text.replace("name = \"@-/acme.door\", path = \"acme/door\", ", ""));
    let error = project::read(&dir.join("packages/acme/shapes/package.json")).err().unwrap();
    assert!(error.contains("error[REXC0403]") && error.contains("name and path of `acme_door`"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn files_from_when_a_package_was_a_crate_are_its_own() {
    let dir = scratch("takeover");
    shared(&dir);
    let units = dir.join("packages/acme/shapes/_lib/units");
    let manifest = units.join("package.json");
    assert!(!project::generate(&manifest, false).unwrap().is_empty());
    let header = |name: &str| {
        let (file, text) = (units.join("-types.ts"), std::fs::read_to_string(units.join("-types.ts")).unwrap());
        write(&file, &text.replacen("acme_shapes_lib_units", name, 1));
    };
    header("acme_shapes__lib_units");
    assert_eq!(project::generate(&manifest, false).unwrap(), ["-types.ts"]);
    assert!(project::generate(&manifest, true).unwrap().is_empty());
    header("acme_other");
    let error = project::generate(&manifest, false).unwrap_err();
    assert!(error.contains("REXC0404") && error.contains("`acme_other`"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}
