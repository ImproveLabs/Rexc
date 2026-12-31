use super::flatcap;
use super::walk::walk;
use crate::coded;
use crate::native_files::Native;
use rexc_decl::codes::PACKAGE;
use rexc_decl::Declarations;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::thread::LocalKey;

/// One crate's declarations.
pub struct Project {
    /// The crate's directory.
    pub root: PathBuf,
    /// The crate's name as Rust spells it.
    pub name: String,
    /// The crate-relative path of the library target (`src/lib.rs` by default, or `[lib].path`).
    pub lib_file: String,
    /// The crate-relative parent directory of `lib_file` (`src` by default, or `.` when at crate root).
    pub source_dir: String,
    pub declarations: Declarations,
    /// Each module's file, relative to the crate.
    pub files: BTreeMap<String, String>,
    pub(super) type_files: Vec<String>,
    /// The Kotlin package of the crate's types: `[package.metadata.rexc] kotlin-package`, else the first module's.
    pub kotlin_package: Option<String>,
    /// Whether `kotlin-package` is set, rather than taken from the first module.
    pub kotlin_package_declared: bool,
    /// The Rexc crates this one depends on (by path), shared with every other crate of the run that depends on them.
    pub dependencies: Vec<Rc<Project>>,
    pub(crate) dependency_imports: BTreeMap<String, Option<PathBuf>>,
    /// Output directories by language (`kotlin`, `swift`, `typescript`), from `[package.metadata.rexc]` or
    /// `[workspace.metadata.rexc]`.
    pub output_dirs: BTreeMap<String, String>,
    /// Where the manifest (`rexc.json` by default) goes (`manifest-dir`), relative to the crate; `generated/` when unset.
    pub manifest_dir: Option<String>,
    /// The manifest file's name (`manifest-file`), `rexc.json` unless set.
    pub manifest_file: String,
    /// The template of the TypeScript files' names (`typescript-file`, [`crate::typescript::file_names`]).
    pub typescript_file: String,
    /// The template of the Kotlin files' names (`kotlin-file`, [`crate::native_files`]).
    pub kotlin_file: String,
    /// The template of the Swift files' names (`swift-file`).
    pub swift_file: String,
    /// Whether `declarations` has those of the crate's tests too ([`read_tests()`]).
    pub(super) reads_tests: bool,
    /// Every file that was read, relative to the crate.
    pub(super) sources: BTreeSet<String>,
    /// For code that uses Flatcap packages, or is one: how it names them.
    pub(super) names: Option<flatcap::Names>,
}

impl Project {
    /// Whether `owner`, the crate a generated file says it is from, is this one. A package that became a module of a
    /// shared crate has files from when it was a crate, whose name could have two underscores in a row.
    pub(super) fn wrote(&self, owner: &str) -> bool {
        owner == self.name
            || self.names.as_ref().is_some_and(|names| names.are_of_a_package())
                && flatcap::module_name(owner) == self.name
    }

    /// The template of `native`'s files' names.
    pub(super) fn template(&self, native: Native) -> &str {
        match native {
            Native::Kotlin => &self.kotlin_file,
            Native::Swift => &self.swift_file,
        }
    }

    /// Where `language`'s files go: `generated/android/kotlin`, `generated/ios/swift` and `generated/typescript`
    /// (Nitro Modules' `<platform>/<language>` layout), or the directory `[package.metadata.rexc]` names. A native
    /// directory with no `generated` component gets a `generated/` subdirectory, unless its file template is not the
    /// default: the files are marked by name then, and sit beside hand-written ones.
    pub(super) fn output_root(&self, language: &str) -> PathBuf {
        let Some(directory) = self.output_dirs.get(language) else {
            let place = match language {
                "kotlin" => "android/kotlin",
                "swift" => "ios/swift",
                other => other,
            };
            return self.root.join("generated").join(place);
        };
        let directory = self.root.join(directory);
        match self.appended_generated(language) {
            "" => directory,
            subdirectory => directory.join(subdirectory),
        }
    }

    /// Whether a configured native directory gets a `generated/` subdirectory.
    fn appended_generated(&self, language: &str) -> &'static str {
        let Some(native) = Native::of(language) else { return "" };
        let configured = self.output_dirs.get(language).map(Path::new);
        let has = configured.is_some_and(|d| d.components().any(|part| part.as_os_str() == "generated"));
        if has || self.template(native) != native.default_template() {
            ""
        } else {
            "generated"
        }
    }

    /// Whether Rexc owns the directory `language`'s files go in: its own `generated/` folder, so that it may delete
    /// any file it wrote there. A native directory that holds hand-written files too (a file template that is not the
    /// default, in a directory with no `generated` component) is not.
    pub(super) fn owns(&self, language: &str) -> bool {
        let Some(native) = Native::of(language) else {
            return language != "typescript" || !self.output_dirs.contains_key(language);
        };
        match self.output_dirs.get(language) {
            None => true,
            Some(directory) => {
                Path::new(directory).components().any(|part| part.as_os_str() == "generated")
                    || self.template(native) == native.default_template()
            }
        }
    }

    /// Where the manifest (`rexc.json` by default) goes: `generated/` unless `manifest-dir` is set.
    pub(super) fn manifest_root(&self) -> PathBuf {
        match &self.manifest_dir {
            Some(directory) => self.root.join(directory),
            None => self.root.join("generated"),
        }
    }

    /// Whether Rexc owns the manifest directory (its own `generated/` folder), so that it may overwrite a file there
    /// that lacks Rexc's header.
    pub(super) fn owns_manifest(&self) -> bool {
        match &self.manifest_dir {
            None => true,
            Some(directory) => Path::new(directory).components().any(|part| part.as_os_str() == "generated"),
        }
    }

    fn has_declarations(&self) -> bool {
        !self.declarations.types.is_empty()
            || !self.declarations.modules.is_empty()
            || !self.declarations.rust_modules.is_empty()
            || !self.declarations.rust_objects.is_empty()
            || !self.declarations.rust_listeners.is_empty()
            || !self.declarations.error_codes.is_empty()
            || !self.declarations.conditional_types.is_empty()
            || !self.declarations.services.is_empty()
            || !self.declarations.providers.is_empty()
            || !self.declarations.starts.is_empty()
            || !self.declarations.json_types.is_empty()
            || !self.declarations.commands.is_empty()
            || self.declarations.constants.iter().any(|c| !c.export.languages.is_empty())
            || self.declarations.layouts.iter().any(|layout| !layout.languages.is_empty())
    }
}

/// The keys `[package.metadata.rexc]` may hold, each a string.
const METADATA_KEYS: &[&str] = &[
    "kotlin-package",
    "kotlin-dir",
    "kotlin-file",
    "swift-dir",
    "swift-file",
    "typescript-dir",
    "typescript-file",
    "module-file",
    "manifest-dir",
    "manifest-file",
];

/// The keys `[workspace.metadata.rexc]` may hold: defaults for every crate of the workspace, which a crate's own
/// `[package.metadata.rexc]` overrides. Directories stay relative to each crate.
const WORKSPACE_KEYS: &[&str] = &[
    "kotlin-dir",
    "kotlin-file",
    "swift-dir",
    "swift-file",
    "typescript-dir",
    "typescript-file",
    "module-file",
    "manifest-dir",
    "manifest-file",
];

const MANIFEST_DEFAULT: &str = "rexc.json";

fn check_manifest_file(file: &str, place: &str) -> Result<(), String> {
    let problem = if !file.ends_with(".json") || file.len() <= ".json".len() {
        Some("must end in `.json` with a file name before it")
    } else if file.contains(['/', '\\']) {
        Some("names a file, not a path: put the directory in `manifest-dir`")
    } else if file.contains(['{', '}']) {
        Some("names a file such as `rexc.json` or `-rexc.json`, not a template")
    } else {
        None
    };
    match problem {
        Some(problem) => Err(coded(
            PACKAGE,
            place,
            format!("`manifest-file = {file:?}` {problem}"),
            "write a file name such as `manifest-file = \"rexc.json\"` or `\"-rexc.json\"`",
        )),
        None => Ok(()),
    }
}

fn check_settings(settings: &serde_json::Value, keys: &[&str], place: &str) -> Result<(), String> {
    for (key, value) in settings.as_object().into_iter().flatten() {
        if !keys.contains(&key.as_str()) {
            return Err(coded(
                PACKAGE,
                place,
                format!("Rexc has no setting `{key}` here"),
                format!("the settings are {}", keys.join(", ")),
            ));
        }
        if !value.is_string() {
            return Err(coded(PACKAGE, place, format!("`{key}` is not a string"), format!("write `{key} = \"...\"`")));
        }
    }
    Ok(())
}

/// `cargo metadata` by manifest, for every package each run listed, kept for the threads that called
/// [`share_metadata()`]. One store for the process, so that the threads of one `rexc-codegen` run share each run.
static METADATA: LazyLock<Mutex<HashMap<PathBuf, Arc<serde_json::Value>>>> = LazyLock::new(Mutex::default);

/// The directory and the manifest of each dependency, by the path `cargo metadata` gives it, for the same threads. Many
/// crates depend on the same ones, and finding out where a path leads asks the file system about each of its parts.
static DEPENDENCIES: PerPath<(PathBuf, PathBuf)> = LazyLock::new(Mutex::default);

/// What was read for each path, once per process. A thread that needs what another is reading waits for it.
pub(super) type PerPath<T> = LazyLock<Mutex<HashMap<PathBuf, Arc<OnceLock<Result<T, String>>>>>>;

/// `make()`, kept for `path` in `known` when this thread called [`share_metadata()`], and made each time on another.
pub(super) fn once<T: Clone>(
    known: &'static PerPath<T>,
    path: &Path,
    make: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if !SHARING.get() {
        return make();
    }
    let entry = {
        let mut known = known.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match known.get(path) {
            Some(entry) => entry.clone(),
            None => known.entry(path.to_path_buf()).or_default().clone(),
        }
    };
    entry.get_or_init(make).clone()
}

/// A crate read, by its canonical manifest.
#[derive(Clone)]
struct CachedRead {
    project: Rc<Project>,
    has_lib: bool,
    was_fully_read: bool,
}

thread_local! {
    /// Whether this thread called [`share_metadata()`].
    static SHARING: Cell<bool> = const { Cell::new(false) };
    /// Each crate this thread read, once it shares: a crate that many crates depend on is read once per thread, not
    /// once per crate that reaches it. Per thread because declarations hold `syn` values, which cannot be sent.
    static READS: RefCell<HashMap<PathBuf, CachedRead>> = RefCell::default();
    /// Memoized `Path::canonicalize()` results for the current thread.
    static CANONICAL: RefCell<HashMap<PathBuf, PathBuf>> = RefCell::default();
}

pub(super) fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    if let Some(cached) = CANONICAL.with_borrow(|cache| cache.get(path).cloned()) {
        return Ok(cached);
    }
    let canonical = path.canonicalize()?;
    CANONICAL.with_borrow_mut(|cache| {
        cache.insert(path.to_path_buf(), canonical.clone());
    });
    Ok(canonical)
}

/// Where the dependency that `cargo metadata` says is at `path` is, and its manifest, both canonical.
fn dependency_at(path: &Path) -> Result<(PathBuf, PathBuf), String> {
    let (directory, manifest) = once(&DEPENDENCIES, path, || {
        let directory = canonicalize(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let manifest = flatcap::manifest_in(&directory);
        Ok((directory, manifest))
    })?;
    // In a canonical directory, a file that is not a link is canonical too.
    let known = CANONICAL.with_borrow(|cache| cache.contains_key(&manifest));
    if !known && manifest.symlink_metadata().is_ok_and(|file| file.is_file()) {
        CANONICAL.with_borrow_mut(|cache| cache.insert(manifest.clone(), manifest.clone()));
    }
    Ok((directory, manifest))
}

/// Keeps each `cargo metadata` run for the rest of the process, for every crate it lists, and each crate this thread
/// reads. `--no-deps` lists every member of the workspace, so one run then serves all the crates of a workspace the
/// process reads, and a crate's declarations are read once however many crates depend on it. Only for a process in
/// which no manifest or source changes, such as one run of the `rexc-codegen` command. Call it on every thread that
/// reads.
pub fn share_metadata() {
    SHARING.set(true);
}

/// `make()`, kept for `path` in `cache` on a thread that called [`share_metadata()`], and made each time on another.
pub(super) fn shared<T: Clone>(
    cache: &'static LocalKey<RefCell<HashMap<PathBuf, T>>>,
    path: &Path,
    make: impl FnOnce() -> T,
) -> T {
    if !SHARING.get() {
        return make();
    }
    if let Some(known) = cache.with_borrow(|cache| cache.get(path).cloned()) {
        return known;
    }
    let made = make();
    cache.with_borrow_mut(|cache| cache.insert(path.to_path_buf(), made.clone()));
    made
}

/// What `cargo metadata` prints for `cargo_toml`.
fn run_cargo_metadata(cargo_toml: &Path) -> Result<Vec<u8>, String> {
    let mut command = std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    command.args(["metadata", "--no-deps", "--format-version", "1", "--offline", "--manifest-path"]).arg(cargo_toml);
    // Cargo reads the crate's workspace and its `[patch]` from where it runs.
    if let Some(directory) = cargo_toml.parent().filter(|d| !d.as_os_str().is_empty()) {
        command.current_dir(directory);
    }
    let output = command.output().map_err(|e| format!("`cargo metadata` did not run: {e}"))?;
    if !output.status.success() {
        return Err(format!("`cargo metadata` failed: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(output.stdout)
}

fn metadata(manifest_path: &Path) -> Result<Arc<serde_json::Value>, String> {
    let manifest_path = &canonicalize(manifest_path).unwrap_or_else(|_| manifest_path.to_path_buf());
    // Held while Cargo runs, so threads that need the same workspace wait for one run instead of starting their own.
    let mut shared = SHARING.get().then(|| METADATA.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    if let Some(metadata) = shared.as_ref().and_then(|cache| cache.get(manifest_path)) {
        return Ok(metadata.clone());
    }
    let cargo_toml = &flatcap::cargo_manifest(manifest_path)?;
    let place = cargo_toml.display().to_string();
    let failed =
        |message: String| coded(PACKAGE, &place, message, "fix the manifest so that `cargo metadata` reads it");
    let printed = match std::env::var_os("REXC_CARGO_METADATA") {
        Some(file) => std::fs::read(&file).map_err(|e| failed(format!("{}: {e}", Path::new(&file).display())))?,
        None => run_cargo_metadata(cargo_toml).map_err(failed)?,
    };
    let mut metadata: serde_json::Value =
        serde_json::from_slice(&printed).map_err(|e| failed(format!("`cargo metadata`: {e}")))?;
    flatcap::expand(&mut metadata)?;
    let metadata = Arc::new(metadata);
    if let Some(cache) = shared.as_mut() {
        for package in metadata["packages"].as_array().into_iter().flatten() {
            if let Some(path) = package["manifest_path"].as_str() {
                cache.insert(PathBuf::from(path), metadata.clone());
            }
        }
        cache.insert(manifest_path.clone(), metadata.clone());
    }
    Ok(metadata)
}

/// The manifest of the workspace member `package` in the workspace of `manifest_path` (`--package`).
pub fn manifest_of(manifest_path: &Path, package: &str) -> Result<PathBuf, String> {
    let metadata = metadata(manifest_path)?;
    let members: Vec<&serde_json::Value> = metadata["workspace_members"].as_array().into_iter().flatten().collect();
    metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| members.contains(&&p["id"]))
        .find(|p| p["name"] == package)
        .and_then(|p| p["manifest_path"].as_str())
        .map(PathBuf::from)
        .ok_or_else(|| {
            coded(
                PACKAGE,
                &manifest_path.display().to_string(),
                format!("the workspace has no package `{package}`"),
                "name a workspace member, as `cargo metadata` lists it",
            )
        })
}

/// Whether a package of `cargo metadata` depends on `rexc`, or on `rexc-buffer`, whose layouts have generated views too.
/// `rexc` itself, which depends on `rexc-buffer`, declares none.
fn uses_rexc(package: &serde_json::Value) -> bool {
    let mut dependencies = package["dependencies"].as_array().into_iter().flatten();
    package["name"] != "rexc"
        && dependencies.any(|d| (d["name"] == "rexc" || d["name"] == "rexc-buffer") && d["kind"].is_null())
}

/// The entry files of the crates `manifests` name and of those below them that can declare something, as far as the first
/// one's workspace lists them. What it leaves out is for [`super::ahead`] to do without.
pub(super) fn declaring_crates(manifests: &[PathBuf]) -> Vec<PathBuf> {
    let Some(Ok(metadata)) = manifests.first().map(|manifest| metadata(manifest)) else { return Vec::new() };
    let packages: HashMap<&Path, &serde_json::Value> = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|package| Some((Path::new(package["manifest_path"].as_str()?).parent()?, package)))
        .collect();
    let mut found: Vec<&Path> = manifests.iter().filter_map(|manifest| manifest.parent()).collect();
    let mut seen: std::collections::HashSet<&Path> = found.iter().copied().collect();
    let (mut entries, mut at) = (Vec::new(), 0);
    while let Some(directory) = found.get(at).copied() {
        at += 1;
        let Some(package) = packages.get(directory).filter(|package| uses_rexc(package)) else { continue };
        let targets = package["targets"].as_array().into_iter().flatten();
        entries.extend(
            targets
                .filter(|t| t["kind"][0] == "lib" || t["kind"][0] == "rlib")
                .filter_map(|t| t["src_path"].as_str())
                .map(PathBuf::from),
        );
        for dependency in package["dependencies"].as_array().into_iter().flatten() {
            let Some(path) = dependency["path"].as_str().map(Path::new).filter(|_| dependency["kind"].is_null()) else {
                continue;
            };
            if seen.insert(path) {
                found.push(path);
            }
        }
    }
    entries
}

/// Manifests of all workspace members in `manifest_path`'s workspace that depend on `rexc` or `rexc-buffer`.
pub fn workspace_rexc_manifests(manifest_path: &Path) -> Result<Vec<PathBuf>, String> {
    let metadata = metadata(manifest_path)?;
    let members: Vec<&serde_json::Value> = metadata["workspace_members"].as_array().into_iter().flatten().collect();
    Ok(metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| members.contains(&&p["id"]))
        .filter(|p| uses_rexc(p))
        .filter_map(|p| p["manifest_path"].as_str().map(PathBuf::from))
        .collect())
}

/// Reads the crate of `manifest_path` (a `Cargo.toml`, or the `package.json` of a Flatcap package) and the Rexc crates
/// it depends on by path.
pub fn read(manifest_path: &Path) -> Result<Rc<Project>, String> {
    read_with(manifest_path, &mut Vec::new(), true)
}

/// Like [`read()`], but `None` for a crate with no library or nothing declared in it, which has no generated files:
/// for crates found in a Cargo workspace rather than named (`rexc generate --all`).
pub fn read_declared(manifest_path: &Path) -> Result<Option<Rc<Project>>, String> {
    let project = read_with(manifest_path, &mut Vec::new(), false)?;
    Ok(project.has_declarations().then_some(project))
}

/// A library, program or integration test of a crate, whose tests are read from its root file.
struct TestTarget {
    file: String,
    /// An integration test, which is nothing else.
    only_tests: bool,
}

/// Like [`read()`], with what only the crate's own tests declare: once for each library, program and integration test, as
/// each is a crate to Rust.
pub(super) fn read_tests(manifest_path: &Path) -> Result<Vec<Project>, String> {
    let manifest_path = canonicalize(manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let metadata = metadata(&manifest_path)?;
    let mut packages = metadata["packages"].as_array().into_iter().flatten();
    let package = packages.find(|p| p["manifest_path"].as_str().map(Path::new) == Some(manifest_path.as_path()));
    let targets = package.and_then(|package| package["targets"].as_array()).into_iter().flatten();
    targets
        .filter_map(|target| {
            let kind = target["kind"][0].as_str()?;
            let is_read = ["lib", "rlib", "cdylib", "staticlib", "bin", "test"].contains(&kind);
            let file = target["src_path"].as_str().filter(|_| is_read)?.to_string();
            Some(TestTarget { file, only_tests: kind == "test" })
        })
        // Not kept: a crate that depends on this one gets nothing of its tests.
        .map(|target| Ok(read_uncached(&manifest_path, &mut Vec::new(), true, Some(&target))?.0))
        .collect()
}

fn no_library(manifest_path: &Path) -> String {
    coded(
        PACKAGE,
        &manifest_path.display().to_string(),
        "the package has no library target, where Rexc reads declarations from, nor a program that declares anything",
        "declare the modules and types in the crate's `src/lib.rs` or configure `[lib].path` in `Cargo.toml`",
    )
}

/// `root_project` is a crate generated for: it must have a library or a program that declares something, and its path dependencies are read even when it
/// declares nothing itself.
fn read_with(manifest_path: &Path, ancestors: &mut Vec<PathBuf>, root_project: bool) -> Result<Rc<Project>, String> {
    let manifest_path = canonicalize(manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    if ancestors.contains(&manifest_path) {
        return Err(coded(
            PACKAGE,
            &manifest_path.display().to_string(),
            "cyclic Rexc path dependency",
            "remove the dependency cycle",
        ));
    }
    if let Some(cached) = READS.with_borrow(|reads| reads.get(&manifest_path).cloned()) {
        if root_project && !cached.has_lib {
            return Err(no_library(&manifest_path));
        }
        if cached.was_fully_read || !root_project {
            return Ok(cached.project);
        }
    }
    let (project, has_lib, was_fully_read) = read_uncached(&manifest_path, ancestors, root_project, None)?;
    let project = Rc::new(project);
    if SHARING.get() {
        READS.with_borrow_mut(|reads| {
            reads.insert(manifest_path, CachedRead { project: project.clone(), has_lib, was_fully_read });
        });
    }
    Ok(project)
}

fn read_uncached(
    manifest_path: &Path,
    ancestors: &mut Vec<PathBuf>,
    root_project: bool,
    tests: Option<&TestTarget>,
) -> Result<(Project, bool, bool), String> {
    let manifest_path = manifest_path.to_path_buf();
    let metadata = metadata(&manifest_path)?;
    let package = metadata["packages"]
        .as_array()
        .and_then(|packages| {
            packages.iter().find(|p| p["manifest_path"].as_str().map(Path::new) == Some(manifest_path.as_path()))
        })
        .ok_or_else(|| {
            if flatcap::is_package(&manifest_path) {
                return flatcap::missing(&manifest_path);
            }
            coded(
                PACKAGE,
                &manifest_path.display().to_string(),
                "the manifest is a workspace with no package of its own",
                "give the package with `--package <name>`, or the package's own `--manifest-path`",
            )
        })?;
    let place = format!("{} [package.metadata.rexc]", manifest_path.display());
    let own = &package["metadata"]["rexc"];
    check_settings(own, METADATA_KEYS, &place)?;
    let workspace = &metadata["metadata"]["rexc"];
    let workspace_place = match metadata["workspace_root"].as_str() {
        Some(root) => format!("{}/Cargo.toml [workspace.metadata.rexc]", root),
        None => "[workspace.metadata.rexc]".to_string(),
    };
    check_settings(workspace, WORKSPACE_KEYS, &workspace_place)?;
    let setting = |key: &str| own[key].as_str().or_else(|| workspace[key].as_str());
    let typescript_file = setting("typescript-file").unwrap_or(crate::typescript::file_names::DEFAULT);
    let typescript_file_place = if own["typescript-file"].is_string() { &place } else { &workspace_place };
    crate::typescript::file_names::check(typescript_file, typescript_file_place)?;
    let native_file = |native: Native| -> Result<String, String> {
        let template = setting(native.key()).unwrap_or(native.default_template());
        let template_place = if own[native.key()].is_string() { &place } else { &workspace_place };
        crate::native_files::check(native, template, template_place)?;
        Ok(template.to_string())
    };
    let kotlin_file = native_file(Native::Kotlin)?;
    let swift_file = native_file(Native::Swift)?;
    let manifest_dir = setting("manifest-dir").map(str::to_string);
    let manifest_file = setting("manifest-file").unwrap_or(MANIFEST_DEFAULT);
    let manifest_file_place = if own["manifest-file"].is_string() { &place } else { &workspace_place };
    check_manifest_file(manifest_file, manifest_file_place)?;
    let root = manifest_path.parent().unwrap().to_path_buf();
    let target = |kinds: &[&str]| {
        let mut targets = package["targets"].as_array().into_iter().flatten();
        targets.find(|target| {
            let mut of = target["kind"].as_array().into_iter().flatten();
            of.any(|kind| kind.as_str().is_some_and(|kind| kinds.contains(&kind)))
        })
    };
    // A program can have commands and JSON types of its own, without a library beside it.
    let library = target(&["lib", "rlib", "cdylib", "staticlib"]);
    let is_program = library.is_none() && tests.is_none();
    let lib = library.or_else(|| target(&["bin"])).and_then(|target| target["src_path"].as_str());
    let lib = tests.map(|target| target.file.as_str()).or(lib);
    let (lib_file, source_dir) = lib.map_or_else(
        || ("src/lib.rs".to_string(), "src".to_string()),
        |path| {
            let rel = Path::new(path).strip_prefix(&root).unwrap_or(Path::new(path));
            let clean = |p: &Path| {
                p.components()
                    .filter(|c| !matches!(c, std::path::Component::CurDir))
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/")
            };
            let lib_file = clean(rel);
            let source_dir = rel.parent().map(clean).filter(|s| !s.is_empty()).unwrap_or_else(|| ".".to_string());
            (lib_file, source_dir)
        },
    );
    let dependencies = flatcap::dependencies(package, &metadata, self::metadata)?;
    let mut project = Project {
        name: package["name"].as_str().unwrap_or_default().replace('-', "_"),
        root: root.clone(),
        lib_file,
        source_dir,
        declarations: Declarations::default(),
        files: BTreeMap::new(),
        type_files: Vec::new(),
        kotlin_package: package["metadata"]["rexc"]["kotlin-package"].as_str().map(str::to_string),
        kotlin_package_declared: package["metadata"]["rexc"]["kotlin-package"].is_string(),
        dependencies: Vec::new(),
        dependency_imports: BTreeMap::new(),
        output_dirs: ["kotlin", "swift", "typescript"]
            .into_iter()
            .filter_map(|l| setting(&format!("{l}-dir")).map(|d| (l.to_string(), d.to_string())))
            .collect(),
        manifest_dir,
        manifest_file: manifest_file.to_string(),
        typescript_file: typescript_file.to_string(),
        kotlin_file,
        swift_file,
        reads_tests: tests.is_some(),
        sources: BTreeSet::new(),
        names: flatcap::Names::of(package, &dependencies),
    };
    // A Rexc crate depends on `rexc` or `rexc-buffer`, whose macros are the declarations: a dependency that does not is
    // not read, as Nitrogen reads only `.nitro.ts` files. A crate generated for is read either way.
    let declares = root_project || uses_rexc(package);
    let mut has_lib = lib.is_some();
    match lib {
        Some(_) if !declares => return Ok((project, has_lib, false)),
        Some(lib) => walk(Path::new(lib), true, &root, &mut project, None, "", tests.is_some_and(|target| target.only_tests))?,
        None if root_project => return Err(no_library(&manifest_path)),
        // A dependency with no library, or whose library is a proc-macro crate, can hold no declarations.
        None => return Ok((project, false, false)),
    }
    // A program is read for what it may declare, and is otherwise none of Rexc's.
    has_lib &= !is_program || project.has_declarations();
    if root_project && !has_lib {
        return Err(no_library(&manifest_path));
    }
    if project.kotlin_package.is_none() {
        project.kotlin_package =
            project.declarations.modules.iter().find_map(|m| m.kotlin_package().map(str::to_string));
    }
    if root_project || project.has_declarations() {
        ancestors.push(manifest_path);
        let mut seen = std::collections::BTreeSet::new();
        for dependency in &dependencies {
            let for_tests = dependency["kind"] == "dev";
            if !dependency["kind"].is_null() && !(tests.is_some() && for_tests) {
                continue;
            }
            let import = dependency["rename"]
                .as_str()
                .or_else(|| dependency["name"].as_str())
                .unwrap_or_default()
                .replace('-', "_");
            let Some(path) = dependency["path"].as_str() else {
                project.dependency_imports.insert(import, None);
                continue;
            };
            let (path, manifest) = dependency_at(Path::new(path))?;
            project.dependency_imports.insert(import, Some(path.clone()));
            if !seen.insert(path) {
                continue;
            }
            // One for the tests may depend on this crate itself.
            let ancestors = if for_tests { &mut Vec::new() } else { &mut *ancestors };
            let read = read_with(&manifest, ancestors, false)?;
            if read.has_declarations() {
                project.dependencies.push(read);
            }
        }
        ancestors.pop();
    }
    Ok((project, has_lib, true))
}
