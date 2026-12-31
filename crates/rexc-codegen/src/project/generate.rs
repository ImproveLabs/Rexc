use crate::coded;
use rexc_decl::codes::{OUTPUT_COLLISION, STALE};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use super::read::{read_declared, shared};
use super::{files, read, Project};
use crate::native_files::Native;

/// How cleanup searches a directory.
#[derive(Clone, Copy)]
enum Scan<'a> {
    /// Every file below it.
    Deep,
    /// Its own files only, and with a template only those it names.
    Flat(Option<&'a str>),
}

/// The file a path of [`files()`] is written to: in `generated/android/kotlin`, `generated/ios/swift` or
/// `generated/typescript`, or in the directory `[package.metadata.rexc]` names (`kotlin-dir`, `swift-dir`,
/// `typescript-dir`, `manifest-dir`, relative to the crate).
pub(super) fn target(project: &Project, path: &str) -> PathBuf {
    if let Some((language, file)) = path.split_once('/') {
        project.output_root(language).join(file)
    } else if path == project.manifest_file {
        project.manifest_root().join(path)
    } else {
        project.root.join("generated").join(path)
    }
}

/// Writes the crate's generated files, removing those Rexc wrote before and writes no longer; with `check`, writes
/// nothing and fails naming every file that differs. Returns the files that changed (or would), relative to the crate.
pub fn generate(manifest_path: &Path, check: bool) -> Result<Vec<String>, String> {
    plan(manifest_path, check)?.apply(&mut BTreeMap::new())
}

/// [`generate()`] for a crate that declares something, and nothing (`None`) for one with no library or nothing
/// declared in it (`--declared-only`).
pub fn generate_declared(manifest_path: &Path, check: bool) -> Result<Option<Vec<String>>, String> {
    plan_declared(manifest_path, check)?.map(|plan| plan.apply(&mut BTreeMap::new())).transpose()
}

pub(super) struct Removal {
    pub file: PathBuf,
    pub directory: PathBuf,
    pub deep: bool,
    pub remove_root: bool,
}

/// What [`generate()`] does to one crate's files, worked out without writing anything: the part that reads and
/// renders, which may run on any thread. [`Plan::apply()`] then writes, on one thread, in the crates' order.
pub struct Plan {
    pub(super) name: String,
    /// The files to write, with their text. Empty with `check`.
    pub(super) writes: Vec<(PathBuf, String)>,
    /// The files Rex wrote before and writes no longer, each with the directory searched and whether deeply: the
    /// folders a removal empties inside a deep one are removed too. Empty with `check`.
    pub(super) removals: Vec<Removal>,
    /// Every file that differs (or would), relative to the crate.
    pub(super) changed: Vec<String>,
}

/// [`generate()`]'s plan for a crate.
pub fn plan(manifest_path: &Path, check: bool) -> Result<Plan, String> {
    plan_project(&*read(manifest_path)?, manifest_path, check)
}

/// [`generate_declared()`]'s plan for a crate.
pub fn plan_declared(manifest_path: &Path, check: bool) -> Result<Option<Plan>, String> {
    read_declared(manifest_path)?.map(|project| plan_project(&project, manifest_path, check)).transpose()
}

impl Plan {
    /// Writes and removes the plan's files. `written` names, by crate, each file the run wrote so far: two crates
    /// that generate one file are an error, as one crate finding the other's file there is.
    pub fn apply(self, written: &mut BTreeMap<PathBuf, String>) -> Result<Vec<String>, String> {
        for (target, _) in &self.writes {
            if let Some(owner) = written.get(target).filter(|owner| **owner != self.name) {
                return Err(coded(
                    OUTPUT_COLLISION,
                    &target.display().to_string(),
                    format!("crates `{owner}` and `{}` both generate this file", self.name),
                    "choose distinct output directories for these files",
                ));
            }
        }
        for (target, text) in &self.writes {
            std::fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
            std::fs::write(target, text).map_err(|e| format!("{}: {e}", target.display()))?;
            written.insert(target.clone(), self.name.clone());
        }
        for removal in &self.removals {
            std::fs::remove_file(&removal.file).map_err(|e| e.to_string())?;
            // The folders the removal emptied inside the searched directory, such as an old `generated/kotlin`, and
            // `<crate>/generated` itself when all of its generated files have moved elsewhere.
            if removal.deep {
                for parent in removal.file.ancestors().skip(1).take_while(|parent| *parent != removal.directory) {
                    if std::fs::remove_dir(parent).is_err() {
                        break;
                    }
                }
                if removal.remove_root {
                    let _ = std::fs::remove_dir(&removal.directory);
                }
            }
        }
        Ok(self.changed)
    }
}

fn plan_project(project: &Project, manifest_path: &Path, check: bool) -> Result<Plan, String> {
    let files = files(project)?;
    let mut targets = BTreeMap::new();
    for (path, text) in &files {
        let target = destination(&target(project, path));
        let old = std::fs::read_to_string(&target).ok();
        // A directory that holds hand-written files too: a file that is not Rexc's is theirs.
        let (language, owns) = match path.split_once('/') {
            Some((language, _)) => (language, project.owns(language)),
            None if *path == project.manifest_file => ("", project.owns_manifest()),
            None => ("", true),
        };
        if old.is_some() && old.as_deref().and_then(generated_owner).is_none() && !owns {
            let help = if language.is_empty() {
                "rename the file or choose a `manifest-file` that does not name it"
            } else {
                "rename the file or choose a `kotlin-file` / `swift-file` template that does not name it"
            };
            return Err(coded(
                OUTPUT_COLLISION,
                &target.display().to_string(),
                format!("`{path}` would overwrite a file that Rexc did not generate"),
                help,
            ));
        }
        if let Some(owner) = old.as_deref().and_then(generated_owner).filter(|owner| !project.wrote(owner)) {
            return Err(coded(
                OUTPUT_COLLISION,
                &target.display().to_string(),
                format!("crates `{owner}` and `{}` both generate this file", project.name),
                "choose distinct output directories for these files",
            ));
        }
        if let Some((previous, _, _)) = targets.insert(target.clone(), (path, text, old)) {
            return Err(coded(
                OUTPUT_COLLISION,
                &target.display().to_string(),
                format!("crate `{}` generates both `{previous}` and `{path}` here", project.name),
                "choose distinct output directories for these files",
            ));
        }
    }
    let (mut writes, mut removals) = (Vec::new(), Vec::new());
    let mut changed = Vec::new();
    // Each stale file with the declarations whose text differs in it.
    let mut stale_files = Vec::new();
    let relative = |path: &Path| path.strip_prefix(&project.root).unwrap_or(path).display().to_string();
    for (target, (_, text, old)) in &targets {
        if old.as_deref() != Some(text.as_str()) {
            changed.push(relative(&target));
            if check {
                stale_files
                    .push((relative(&target), changed_declarations(project, old.as_deref().unwrap_or(""), text)));
            } else {
                writes.push((target.clone(), text.to_string()));
            }
        }
    }
    // Only files Rexc wrote are removed: an output directory may be a source folder with other files in it.
    // Include the configured roots to find outputs written before native files moved into generated/. TypeScript
    // files are written flat, so its directory, which may be the crate's own (`typescript-dir = "."`), is not
    // searched below its top level. Neither is a native directory that holds hand-written files (its files are
    // marked by their names): Rexc looks only in the directories it writes to, for files the template names.
    let mut directories: Vec<(PathBuf, Scan)> = Vec::new();
    for (language, directory) in &project.output_dirs {
        let configured = project.root.join(directory);
        if language == "typescript" {
            directories.push((configured, Scan::Flat(None)));
        } else if project.owns(language) {
            directories.push((configured, Scan::Deep));
        } else {
            // Where the default template wrote before the files were marked by name.
            directories.push((configured.join("generated"), Scan::Deep));
            let native = Native::of(language).unwrap();
            let template = project.template(native);
            let written: BTreeSet<PathBuf> = targets
                .keys()
                .filter(|target| target.starts_with(destination(&configured)))
                .filter_map(|target| target.parent().map(Path::to_path_buf))
                .collect();
            directories.extend(written.into_iter().map(|directory| (directory, Scan::Flat(Some(template)))));
        }
    }
    if let Some(directory) = &project.manifest_dir {
        directories.push((project.root.join(directory), Scan::Flat(None)));
    }
    let generated_dir = destination(&project.root.join("generated"));
    directories.push((project.root.join("generated"), Scan::Deep));
    let mut visited = BTreeSet::new();
    for (directory, scan) in directories.into_iter().map(|(p, scan)| (destination(&p), scan)) {
        for stale in existing(&directory, matches!(scan, Scan::Deep)) {
            if targets.contains_key(&stale) || !visited.insert(stale.clone()) {
                continue;
            }
            if let Scan::Flat(Some(template)) = scan {
                let name = stale.file_name().and_then(|name| name.to_str()).unwrap_or_default();
                if !crate::native_files::matches(template, name) {
                    continue;
                }
            }
            let Ok(old) = std::fs::read_to_string(&stale) else { continue };
            if !generated_owner(&old).is_some_and(|owner| project.wrote(owner)) {
                continue;
            }
            changed.push(relative(&stale));
            if check {
                stale_files.push((relative(&stale), changed_declarations(project, &old, "")));
            }
            if !check {
                let deep = matches!(scan, Scan::Deep);
                removals.push(Removal {
                    file: stale,
                    remove_root: deep && directory == generated_dir,
                    directory: directory.clone(),
                    deep,
                });
            }
        }
    }
    changed.sort();
    changed.dedup();
    if check && !changed.is_empty() {
        stale_files.sort();
        stale_files.dedup();
        let list: Vec<String> = stale_files
            .iter()
            .map(|(file, names)| match names.is_empty() {
                true => format!("\n  {file}"),
                false => format!("\n  {file} ({})", names.join(", ")),
            })
            .collect();
        return Err(coded(
            STALE,
            &project.name,
            format!("these generated files differ from what the declarations produce:{}", list.concat()),
            format!("run `rexc-codegen generate --manifest-path {}` and commit the result", manifest_path.display()),
        ));
    }
    Ok(Plan { name: project.name.clone(), writes, removals, changed })
}

/// The crate's modules and types (its own and its dependencies') named on a line that is in one of `old` and `new`
/// and not the other: the declarations whose change made a file stale.
fn changed_declarations(project: &Project, old: &str, new: &str) -> Vec<String> {
    let (old_lines, new_lines): (BTreeSet<&str>, BTreeSet<&str>) = (old.lines().collect(), new.lines().collect());
    let words: BTreeSet<&str> = old_lines
        .symmetric_difference(&new_lines)
        .flat_map(|line| line.split(|c: char| !c.is_alphanumeric() && c != '_'))
        .collect();
    let projects = std::iter::once(project).chain(project.dependencies.iter().map(|dependency| &**dependency));
    let mut names: Vec<String> = Vec::new();
    for declarations in projects.map(|p| &p.declarations) {
        let modules = declarations.modules.iter().map(|m| (m.name.as_str(), &m.members));
        for (module, members) in modules {
            let spec = format!("{module}Spec");
            if words.contains(module) || words.contains(spec.as_str()) {
                names.push(module.to_string());
            } else if let Some(member) = members.iter().find(|m| words.contains(m.js_name.as_str())) {
                names.push(format!("{module}::{}", member.name));
            }
        }
        names.extend(declarations.types.iter().map(|t| t.name()).filter(|n| words.contains(n)).map(str::to_string));
        let json = declarations.json_types.iter().map(|ty| ty.item.ident.to_string());
        names.extend(json.filter(|name| words.contains(name.as_str())));
        for commands in &declarations.commands {
            let changed = commands.commands.iter().filter(|command| words.contains(command.js_name.as_str()));
            names.extend(changed.map(|command| format!("{}::{}", commands.name, command.name)));
        }
        names.extend(
            declarations
                .constants
                .iter()
                .filter(|entry| !entry.export.languages.is_empty())
                .flat_map(|entry| {
                    std::iter::once(entry.item.ident.to_string()).chain(entry.export.typescript_name.iter().cloned())
                })
                .filter(|name| words.contains(name.as_str())),
        );
        let layouts = declarations.layouts.iter().filter(|layout| words.contains(layout.view.as_str()));
        names.extend(layouts.map(|layout| layout.name.to_string()));
    }
    names.dedup();
    names
}

thread_local! {
    /// Where each directory of the run resolves to ([`destination()`]).
    static DIRECTORIES: RefCell<HashMap<PathBuf, PathBuf>> = RefCell::default();
}

/// Resolve aliases even when the output file or its directory has yet to be created.
pub(super) fn destination(path: &Path) -> PathBuf {
    // Resolving a path asks the system about each directory above it, so a file that is no link takes its directory's.
    if let (Some(parent), Some(std::path::Component::Normal(name))) = (path.parent(), path.components().next_back()) {
        if path.symlink_metadata().is_ok_and(|file| file.is_file()) {
            return shared(&DIRECTORIES, parent, || resolved(parent)).join(name);
        }
    }
    shared(&DIRECTORIES, path, || resolved(path))
}

fn resolved(path: &Path) -> PathBuf {
    if let Ok(full) = path.canonicalize() {
        return full;
    }
    let Some(parent) = path.parent() else { return path.to_path_buf() };
    let mut parent = destination(parent);
    match path.components().next_back() {
        Some(std::path::Component::ParentDir) => {
            parent.pop();
        }
        Some(std::path::Component::Normal(name)) => parent.push(name),
        _ => {}
    }
    parent
}

pub(super) fn generated_owner(text: &str) -> Option<&str> {
    let mut lines = text.lines();
    let first = lines.next()?;
    let header = if first == "{" {
        lines.next()?.trim().strip_prefix("\"generated\": \"")?.strip_suffix("\",")?
    } else {
        first.strip_prefix("// ").or_else(|| first.strip_prefix("# "))?
    };
    let (source, _) =
        header.strip_prefix("Generated by Rexc from ")?.strip_suffix("). Do not edit.")?.split_once(" (")?;
    Some(source.split("::").next()?)
}

pub(super) fn existing(directory: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(directory) else { return out };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if recursive {
                out.extend(existing(&path, true));
            }
        } else if kind.is_file() {
            out.push(path);
        }
    }
    out
}
