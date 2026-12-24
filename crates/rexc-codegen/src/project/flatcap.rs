//! Flatcap's shared crate (docs/AUTOLINKING.md, "Flatcap packages"): a workspace whose Rust packages are the modules of
//! one generated crate. Each is read as the crate it would be alone. [`expand()`] puts them in the crate's place in what
//! `cargo metadata` prints, each with its `package.json` for a manifest, and [`Names`] gives the packages in their code
//! the names that crates have. The rest of the reader knows of crates only.

use crate::coded;
use proc_macro2::Ident;
use rexc_decl::codes::PACKAGE;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use syn::visit_mut::{self, VisitMut};
use syn::UseTree;

/// What stands for `Cargo.toml` in a package that is a module: its `cargo` field holds Cargo's tables.
const MANIFEST: &str = "package.json";
/// A package's library.
const ENTRY: &str = "+.rs";
/// The crate beside the shared one that crates outside the packages' folder depend on: each package is a feature of it.
const APPS: &str = "-apps";
/// What the feature for a package's default features adds to its name.
const DEFAULT: &str = "+default";

/// The manifest of the crate or package in `dir`.
pub fn manifest_in(dir: &Path) -> PathBuf {
    let (own, package) = (dir.join("Cargo.toml"), dir.join(MANIFEST));
    if !own.is_file() && package.is_file() {
        package
    } else {
        own
    }
}

/// Whether `manifest` is that of a package rather than of a crate.
pub(super) fn is_package(manifest: &Path) -> bool {
    manifest.file_name().is_some_and(|name| name == MANIFEST)
}

/// The `Cargo.toml` that `cargo metadata` reads for `manifest`: for a package, its shared crate's.
pub(super) fn cargo_manifest(manifest: &Path) -> Result<PathBuf, String> {
    if !is_package(manifest) {
        return Ok(manifest.to_path_buf());
    }
    let mut above = manifest.ancestors().skip(1).map(|dir| dir.join("Cargo.toml"));
    above.find(|path| path.is_file()).ok_or_else(|| missing(manifest))
}

/// The error for a package that no crate has as a module.
pub(super) fn missing(manifest: &Path) -> String {
    coded(
        PACKAGE,
        &manifest.display().to_string(),
        "no crate above the package lists it in `[package.metadata.flatcap]`",
        "run `flatcap generate`, or give the `Cargo.toml` of a crate",
    )
}

/// Puts the packages of each shared crate in its place, in `cargo metadata`'s own terms.
pub(super) fn expand(metadata: &mut Value) -> Result<(), String> {
    let Some(listed) = metadata["packages"].as_array_mut().map(std::mem::take) else { return Ok(()) };
    let mut packages = Vec::with_capacity(listed.len());
    for krate in listed {
        let Some(modules) = krate["metadata"]["flatcap"].as_object() else {
            packages.push(krate);
            continue;
        };
        let modules = read_modules(&krate, modules)?;
        if let Some(members) = metadata["workspace_members"].as_array_mut().filter(|all| all.contains(&krate["id"])) {
            members.extend(modules.iter().map(|module| module["id"].clone()));
        }
        packages.extend(modules);
    }
    metadata["packages"] = Value::Array(packages);
    Ok(())
}

fn read_modules(krate: &Value, listed: &serde_json::Map<String, Value>) -> Result<Vec<Value>, String> {
    let place = krate["manifest_path"].as_str().unwrap_or_default();
    let root = Path::new(place).parent().unwrap_or(Path::new(""));
    let mut dirs = BTreeMap::new();
    for (module, entry) in listed {
        let (Some(name), Some(path)) = (entry["name"].as_str(), entry["path"].as_str()) else {
            return Err(coded(
                PACKAGE,
                place,
                format!("`[package.metadata.flatcap]` does not say the name and path of `{module}`"),
                "generate the crate with a Flatcap that writes both for every package (newer than 0.9.0)",
            ));
        };
        dirs.insert(name, (module, root.join(path)));
    }
    // The shared crate lists every library its packages use, under the names they use.
    let key = |dependency: &Value| dependency["rename"].as_str().or(dependency["name"].as_str()).map(str::to_string);
    let libraries: BTreeMap<String, &Value> =
        krate["dependencies"].as_array().into_iter().flatten().filter_map(|d| Some((key(d)?, d))).collect();
    let modules = dirs.values().map(|(module, dir)| {
        let manifest = dir.join(MANIFEST);
        let failed = |error: &dyn std::fmt::Display| {
            let place = manifest.display().to_string();
            coded(PACKAGE, &place, format!("the package was not read: {error}"), "run `flatcap generate`")
        };
        let text = std::fs::read_to_string(&manifest).map_err(|error| failed(&error))?;
        let package: Value = serde_json::from_str(&text).map_err(|error| failed(&error))?;
        let entry = dir.join(ENTRY);
        let targets = if entry.is_file() { json!([{ "kind": ["lib"], "src_path": entry }]) } else { json!([]) };
        Ok(json!({
            "id": format!("{}::{module}", krate["id"].as_str().unwrap_or_default()),
            "name": module,
            "manifest_path": manifest,
            "metadata": listed[module.as_str()]["metadata"],
            "targets": targets,
            "apps": root.join(APPS),
            "dependencies": read_dependencies(&package["cargo"], &dirs, &libraries),
        }))
    });
    modules.collect()
}

/// The dependencies in a package's `cargo` field: another package by its folder, as a crate taken by path, and a
/// library as the shared crate takes it.
fn read_dependencies(
    cargo: &Value,
    packages: &BTreeMap<&str, (&String, PathBuf)>,
    libraries: &BTreeMap<String, &Value>,
) -> Vec<Value> {
    let targets = cargo["target"].as_object().into_iter().flat_map(|targets| targets.values());
    let mut out = Vec::new();
    for tables in std::iter::once(cargo).chain(targets) {
        for (table, kind) in
            [("dependencies", Value::Null), ("dev-dependencies", json!("dev")), ("build-dependencies", json!("build"))]
        {
            for name in tables[table].as_object().into_iter().flat_map(|entries| entries.keys()) {
                let mut dependency = match packages.get(name.as_str()) {
                    Some((module, dir)) => json!({ "name": module, "path": dir }),
                    None => libraries.get(name).map_or_else(|| json!({ "name": name }), |known| (*known).clone()),
                };
                dependency["kind"] = kind.clone();
                out.push(dependency);
            }
        }
    }
    out
}

/// The dependencies of `package`. A crate outside the packages' folder takes packages as the features of one crate,
/// `-apps`: each is a dependency in its place, as a crate taken by path. `read` gives the metadata of another workspace.
pub(super) fn dependencies(
    package: &Value,
    metadata: &Value,
    read: impl Fn(&Path) -> Result<Arc<Value>, String>,
) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for dependency in package["dependencies"].as_array().into_iter().flatten() {
        let shared =
            dependency["path"].as_str().map(Path::new).filter(|path| path.ends_with(APPS)).and_then(Path::parent);
        let Some(shared) = shared.map(|dir| dir.join("Cargo.toml")).filter(|manifest| manifest.is_file()) else {
            out.push(dependency.clone());
            continue;
        };
        let through = dependency["rename"].as_str().or(dependency["name"].as_str()).unwrap_or_default();
        let listed = dependency["features"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let own = package["features"].as_object().into_iter().flat_map(|features| features.values());
        let own = own.filter_map(Value::as_array).flatten().filter_map(Value::as_str);
        let own =
            own.filter_map(|feature| feature.split_once('/').filter(|(name, _)| *name == through)).map(|(_, on)| on);
        let features: BTreeSet<_> = listed.chain(own).map(|feature| feature.trim_end_matches(DEFAULT)).collect();
        let mut add = |metadata: &Value| {
            let packages = metadata["packages"].as_array().into_iter().flatten();
            let mut packages = packages.filter(|package| package["apps"] == dependency["path"]).peekable();
            let found = packages.peek().is_some();
            for package in packages.filter(|p| p["name"].as_str().is_some_and(|name| features.contains(name))) {
                let dir = Path::new(package["manifest_path"].as_str().unwrap_or_default()).parent();
                out.push(json!({
                    "name": package["name"], "path": dir, "kind": dependency["kind"], "through": through.replace('-', "_"),
                }));
            }
            found
        };
        if !add(metadata) {
            add(&*read(&shared)?);
        }
    }
    Ok(out)
}

/// The module of a package that Rust code calls `name`: Flatcap makes it from the crate name with each run of
/// underscores as one, and `-packages.rs` gives it the crate name back.
pub(super) fn module_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c != '_' || !out.ends_with('_') {
            out.push(c);
        }
    }
    out
}

/// What code calls the packages it uses. In a package, `-packages.rs`, which its entry file includes, has a `use` line for
/// each of them, so its other files say `super::clock::Time` (`super` as often as it takes to reach the entry file), and
/// any may say `crate::clock::Time`, since `crate` is the shared one. A crate that takes packages from `-apps` says
/// `acme::clock::Time`.
pub(super) struct Names {
    /// The module that the code is, in a package.
    own: Option<String>,
    /// What a crate that is not a package calls the shared crate.
    through: Option<String>,
    others: BTreeSet<String>,
}

impl Names {
    /// The names in the code of `package`, whose [`dependencies()`] are given: none when it uses no package.
    pub(super) fn of(package: &Value, dependencies: &[Value]) -> Option<Names> {
        let own = package["apps"].is_string().then(|| package["name"].as_str().unwrap_or_default().to_string());
        let through = dependencies.iter().find_map(|d| d["through"].as_str()).map(str::to_string);
        if own.is_none() && through.is_none() {
            return None;
        }
        let packages =
            dependencies.iter().filter(|d| d["path"].is_string() && (own.is_some() || d["through"].is_string()));
        let others = packages.filter_map(|d| d["name"].as_str()).map(str::to_string).collect();
        Some(Names { own, through, others })
    }

    /// Whether the code is a package, and not a crate that uses some.
    pub(super) fn are_of_a_package(&self) -> bool {
        self.own.is_some()
    }

    /// Rewrites the paths of a file as they would be if each package were a crate: `clock::Time` for another
    /// package's, `crate::Tick` for its own. `depth` is how many modules the file is below the package's entry file.
    pub(super) fn as_crates(&self, file: &mut syn::File, depth: usize) {
        Rewrite { names: self, depth }.visit_file_mut(file);
    }
}

struct Rewrite<'a> {
    names: &'a Names,
    depth: usize,
}

impl Rewrite<'_> {
    /// Whether `ident`, after `lead`, says where a package is and does not name one.
    fn leads(&self, lead: usize, ident: &Ident) -> bool {
        match &self.names.through {
            _ if ident == "super" => true,
            Some(through) if lead == 0 && ident == through => true,
            _ => lead == 0 && (ident == "crate" || ident == "self"),
        }
    }

    /// The package that a path names, as code names a crate, with how many segments lead to it.
    fn package<'i>(&self, path: impl IntoIterator<Item = &'i Ident>) -> Option<(usize, Ident)> {
        let own = self.names.own.as_deref();
        // How many `super` lead to the crate's root, which is above a package's.
        let top = self.depth + usize::from(own.is_some());
        let mut up = 0;
        for (index, ident) in path.into_iter().enumerate() {
            if self.leads(index, ident) {
                match ident.to_string().as_str() {
                    "super" => up += 1,
                    "self" => {}
                    _ => up = top,
                }
                continue;
            }
            // A path that nothing leads starts with a name that a `use` brought in.
            if index > 0 && up != self.depth && up != top {
                return None;
            }
            let module = module_name(&ident.to_string());
            let known = match own {
                Some(own) if up == top && module == own => "crate",
                _ => self.names.others.get(&module)?,
            };
            return Some((index, Ident::new(known, ident.span())));
        }
        None
    }

    /// The trees of a `use` item, taken out of the groups that follow what [`Self::leads`] to a package.
    fn split(&self, lead: &mut Vec<Ident>, tree: UseTree, out: &mut Vec<UseTree>) {
        match tree {
            UseTree::Group(group) => group.items.into_iter().for_each(|tree| self.split(lead, tree, out)),
            UseTree::Path(path) if self.leads(lead.len(), &path.ident) => {
                lead.push(path.ident);
                self.split(lead, *path.tree, out);
                lead.pop();
            }
            mut tree => {
                let first = match &mut tree {
                    UseTree::Path(path) => Some(&mut path.ident),
                    UseTree::Name(name) => Some(&mut name.ident),
                    UseTree::Rename(rename) => Some(&mut rename.ident),
                    _ => None,
                };
                let package = first.and_then(|first| {
                    *first = self.package(lead.iter().chain([&*first]))?.1;
                    Some(())
                });
                if package.is_none() {
                    tree = lead.iter().rev().fold(tree, |tree, ident| {
                        let (colon2_token, tree) = (Default::default(), Box::new(tree));
                        UseTree::Path(syn::UsePath { ident: ident.clone(), colon2_token, tree })
                    });
                }
                out.push(tree);
            }
        }
    }
}

impl VisitMut for Rewrite<'_> {
    fn visit_item_mod_mut(&mut self, module: &mut syn::ItemMod) {
        self.depth += 1;
        visit_mut::visit_item_mod_mut(self, module);
        self.depth -= 1;
    }

    fn visit_item_use_mut(&mut self, item: &mut syn::ItemUse) {
        if item.leading_colon.is_some() {
            return;
        }
        let mut trees = Vec::new();
        self.split(&mut Vec::new(), item.tree.clone(), &mut trees);
        item.tree = match <[UseTree; 1]>::try_from(trees) {
            Ok([tree]) => tree,
            Err(trees) => {
                UseTree::Group(syn::UseGroup { brace_token: Default::default(), items: trees.into_iter().collect() })
            }
        };
    }

    fn visit_path_mut(&mut self, path: &mut syn::Path) {
        visit_mut::visit_path_mut(self, path);
        if path.leading_colon.is_some() || path.segments.len() < 2 {
            return;
        }
        if let Some((lead, name)) = self.package(path.segments.iter().map(|segment| &segment.ident)) {
            path.segments = std::mem::take(&mut path.segments).into_iter().skip(lead).collect();
            path.segments[0].ident = name;
        }
    }
}
