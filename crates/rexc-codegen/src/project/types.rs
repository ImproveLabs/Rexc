//! Resolves each type to its declaring crate before pinning its layout or emitting its name.

use super::{read::shared, Project};
use crate::coded;
use rexc_decl::codes::{DUPLICATE_TYPE, UNKNOWN_TYPE};
use rexc_decl::{Declarations, RustType, TypeRef};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// The names a member's type uses.
pub(super) fn names(ty: &TypeRef, out: &mut Vec<String>) {
    match ty {
        TypeRef::Named(name) => out.push(name.clone()),
        TypeRef::Optional(inner)
        | TypeRef::List(inner)
        | TypeRef::Map(inner)
        | TypeRef::JsOption(inner)
        | TypeRef::OrderedMap(inner) => names(inner, out),
        TypeRef::Closure { parameters, result, .. } => {
            parameters.iter().for_each(|p| names(p, out));
            names(result, out);
        }
        _ => {}
    }
}

pub(super) fn projects_in_scope(project: &Project) -> Result<BTreeMap<&Path, &Project>, String> {
    fn add<'a>(project: &'a Project, projects: &mut BTreeMap<&'a Path, &'a Project>) -> Result<(), String> {
        if projects.insert(&project.root, project).is_some() {
            return Ok(());
        }
        let mut names = BTreeMap::new();
        for (ty, file) in project.declarations.types.iter().zip(&project.type_files) {
            let name = ty.name();
            if let Some(previous) = names.insert(name, file) {
                return Err(coded(
                    DUPLICATE_TYPE,
                    &format!("{}::{name}", project.name),
                    format!("declarations in `{previous}` and `{file}` share this crate's type name"),
                    "give each Rexc type in this crate a distinct name",
                ));
            }
        }
        for dependency in &project.dependencies {
            add(dependency, projects)?;
        }
        Ok(())
    }
    let mut projects = BTreeMap::new();
    add(project, &mut projects)?;
    Ok(projects)
}

/// The Swift output namespace known to the generator. SwiftPM collects the subdirectories of
/// `Sources/<target>` into one module. For other layouts an explicit shared output directory is known.
fn swift_type_scope(project: &Project) -> Option<PathBuf> {
    thread_local! {
        /// Each crate's, which every crate that depends on it asks for.
        static SCOPES: RefCell<HashMap<PathBuf, Option<PathBuf>>> = RefCell::default();
    }
    shared(&SCOPES, &project.root, || find_swift_type_scope(project))
}

fn find_swift_type_scope(project: &Project) -> Option<PathBuf> {
    if !project.output_dirs.contains_key("swift")
        && !project.declarations.modules.iter().any(|module| module.swift.is_some())
    {
        return None;
    }
    let path = project.output_root("swift");
    let path = path.canonicalize().unwrap_or_else(|_| {
        let mut normalized = PathBuf::new();
        for component in path.components() {
            match component {
                std::path::Component::ParentDir => {
                    normalized.pop();
                }
                std::path::Component::CurDir => {}
                component => normalized.push(component),
            }
        }
        normalized
    });
    Some(
        path.ancestors()
            .find(|ancestor| {
                ancestor.parent().is_some_and(|parent| {
                    parent.file_name().is_some_and(|name| name == "Sources")
                        && parent.parent().is_some_and(|root| root.join("Package.swift").is_file())
                })
            })
            .map(Path::to_path_buf)
            .unwrap_or(path),
    )
}

pub(super) fn check_type_collisions(
    projects: &BTreeMap<&Path, &Project>,
    layouts: &BTreeMap<&Path, BTreeMap<String, String>>,
    native_types: &BTreeMap<&Path, (BTreeSet<String>, BTreeSet<String>)>,
) -> Result<(), String> {
    let mut emitted = BTreeMap::new();
    for (root, project) in projects {
        let swift = swift_type_scope(project);
        let (android, apple) = &native_types[root];
        for ty in &project.declarations.types {
            let name = ty.name();
            let package = &layouts[root][name];
            let scopes = [
                (android.contains(name) && !package.is_empty()).then(|| format!("Kotlin package `{package}`")),
                swift
                    .as_ref()
                    .filter(|_| apple.contains(name))
                    .map(|path| format!("Swift module at `{}`", path.display())),
            ];
            for scope in scopes.into_iter().flatten() {
                if let Some(previous) = emitted.insert((scope.clone(), name), project.name.as_str()) {
                    return Err(coded(
                        DUPLICATE_TYPE,
                        name,
                        format!("`{previous}::{name}` and `{}::{name}` both generate into {scope}", project.name),
                        "rename a type or give the crates separate output namespaces",
                    ));
                }
            }
        }
    }
    Ok(())
}

#[derive(Clone)]
struct TypeSelection<'a> {
    root: &'a Project,
    owners: BTreeMap<String, &'a Project>,
}

impl<'a> TypeSelection<'a> {
    fn owner(
        scope: &'a Project,
        site: &str,
        name: &str,
        imports: Option<&rexc_decl::TypeImports>,
    ) -> Result<&'a Project, String> {
        let has_name = |project: &Project| {
            project.declarations.find(name).is_some()
                || project.declarations.conditional_types.contains_key(name)
                || object(project, name).is_some()
                || listener(project, name).is_some()
        };
        let unknown = || {
            coded(
                UNKNOWN_TYPE,
                site,
                format!("no Rexc type is named `{name}` in `{}` or its path dependencies", scope.name),
                "declare it with a Rexc derive in the crate or a Rexc crate it depends on by path",
            )
        };
        if let Some(path) =
            imports.and_then(|imports| imports.get(name)).and_then(|import| scope.dependency_imports.get(import))
        {
            return scope
                .dependencies
                .iter()
                .find(|dependency| Some(&dependency.root) == path.as_ref() && has_name(dependency))
                .map(|dependency| &**dependency)
                .ok_or_else(unknown);
        }
        if has_name(scope) {
            return Ok(scope);
        }
        let mut matches = scope.dependencies.iter().map(|dependency| &**dependency).filter(|dep| has_name(dep));
        let owner = matches.next().ok_or_else(unknown)?;
        if let Some(other) = matches.next() {
            return Err(coded(
                DUPLICATE_TYPE,
                site,
                format!("`{}::{name}` and `{}::{name}` are both candidates for `{name}`", owner.name, other.name),
                "import the type from its declaring crate with `use`",
            ));
        }
        Ok(owner)
    }

    fn require(
        &mut self,
        scope: &'a Project,
        site: &str,
        name: &str,
        imports: Option<&rexc_decl::TypeImports>,
    ) -> Result<Option<String>, String> {
        let owner = Self::owner(scope, site, name, imports)?;
        if let Some(first) = self.owners.get(name) {
            if first.root == owner.root {
                return Ok(None);
            }
            return Err(coded(
                DUPLICATE_TYPE,
                site,
                format!(
                    "`{}::{name}` and `{}::{name}` both reach the generated types of `{}`",
                    first.name, owner.name, self.root.name
                ),
                "give one of the referenced types a distinct Rexc name",
            ));
        }
        if let Some(functions) = object(owner, name)
            .map(|value| &value.functions)
            .or_else(|| listener(owner, name).map(|value| &value.functions))
        {
            self.owners.insert(name.to_string(), owner);
            return self.require_functions(owner, name, functions);
        }
        let Some(declaration) = owner.declarations.find(name) else {
            let conditional = &owner.declarations.conditional_types[name];
            return Ok(Some(conditional.diagnostic.in_file(conditional.file.as_deref().unwrap_or(&owner.source_dir))));
        };
        self.owners.insert(name.to_string(), owner);
        let imports = owner.declarations.type_imports.get(declaration.name());
        for (field, shape) in type_fields(declaration) {
            let mut nested = Vec::new();
            shape.names(&mut nested);
            for name in nested {
                if let Some(conditional) = self.require(owner, &field, &name, imports)? {
                    return Ok(Some(conditional));
                }
            }
        }
        Ok(None)
    }

    fn require_error(
        &mut self,
        project: &'a Project,
        module: &str,
        site: &str,
        ty: &syn::TypePath,
        imports: Option<&rexc_decl::TypeImports>,
    ) -> Result<Option<String>, String> {
        let (owner, error) = super::rust_exports::error_codes(project, module, ty, site, imports)?;
        let imports = owner.declarations.type_imports.get(&error.name);
        for variant in &error.variants {
            for (field, shape) in &variant.fields {
                let site = format!("{}::{}.{field}", error.name, variant.name);
                let mut named = Vec::new();
                shape.names(&mut named);
                for name in named {
                    if let Some(conditional) = self.require(owner, &site, &name, imports)? {
                        return Ok(Some(conditional));
                    }
                }
            }
        }
        Ok(None)
    }

    fn require_functions(
        &mut self,
        project: &'a Project,
        owner: &str,
        functions: &[rexc_decl::RustFunction],
    ) -> Result<Option<String>, String> {
        for function in functions {
            let site = format!("{owner}::{}", function.name);
            let imports = project.declarations.rust_module_imports.get(owner);
            if let Some(ty) = &function.error {
                if let Some(conditional) = self.require_error(project, owner, &site, ty, imports)? {
                    return Ok(Some(conditional));
                }
            }
            for name in function_names(function) {
                if let Some(error) = self.require(project, &site, &name, imports)? {
                    return Ok(Some(error));
                }
            }
        }
        Ok(None)
    }
}

pub(super) fn object<'a>(project: &'a Project, name: &str) -> Option<&'a rexc_decl::RustModuleDecl> {
    project.declarations.rust_objects.iter().find(|value| value.name == name)
}

pub(super) fn listener<'a>(project: &'a Project, name: &str) -> Option<&'a rexc_decl::ListenerDecl> {
    project.declarations.rust_listeners.iter().find(|value| value.name == name)
}

pub(super) fn function_names(function: &rexc_decl::RustFunction) -> Vec<String> {
    let mut out = Vec::new();
    for parameter in &function.parameters {
        names(&parameter.ty, &mut out);
    }
    names(&function.returns, &mut out);
    out
}

fn type_fields(ty: &RustType) -> Vec<(String, &rexc_decl::Shape)> {
    let name = ty.name();
    match ty {
        RustType::Record { fields, .. } => {
            fields.iter().map(|(field, shape)| (format!("{name}.{field}"), shape)).collect()
        }
        RustType::Union { cases, .. } => cases
            .iter()
            .flat_map(|case| {
                case.values.iter().map(move |(field, shape)| (format!("{name}::{}.{field}", case.name), shape))
            })
            .collect(),
        RustType::Enum { .. } => Vec::new(),
    }
}

pub(super) struct SelectedTypes<'a> {
    pub(super) dependencies: Vec<(&'a Path, Declarations)>,
    pub(super) omitted: BTreeSet<String>,
}

pub(super) fn select_types(project: &Project) -> Result<SelectedTypes<'_>, String> {
    let mut selection = TypeSelection { root: project, owners: BTreeMap::new() };
    for module in &project.declarations.modules {
        for member in &module.members {
            let mut named = Vec::new();
            member.parameters.iter().for_each(|p| names(&p.ty, &mut named));
            names(&member.returns, &mut named);
            let site = format!("{}::{}", module.name, member.name);
            let imports = project.declarations.module_imports.get(&module.name);
            if let Some(ty) = &member.throws {
                if let Some(conditional) = selection.require_error(project, &module.name, &site, ty, imports)? {
                    return Err(conditional);
                }
            }
            for name in named {
                if let Some(conditional) = selection.require(project, &site, &name, imports)? {
                    return Err(conditional);
                }
            }
        }
    }
    for module in project.declarations.rust_modules.iter().chain(&project.declarations.rust_objects) {
        if let Some(error) = selection.require_functions(project, &module.name, &module.functions)? {
            return Err(error);
        }
    }
    for listener in &project.declarations.rust_listeners {
        if let Some(error) = selection.require_functions(project, &listener.name, &listener.functions)? {
            return Err(error);
        }
    }
    let mut omitted = BTreeSet::new();
    for ty in &project.declarations.types {
        let mut candidate = selection.clone();
        if candidate.require(project, ty.name(), ty.name(), None)?.is_some() {
            omitted.insert(ty.name().to_string());
        } else {
            selection = candidate;
        }
    }

    let mut by_owner = BTreeMap::new();
    for owner in selection.owners.values().filter(|owner| owner.root != project.root) {
        by_owner.insert(owner.root.as_path(), *owner);
    }
    let dependencies = by_owner
        .into_iter()
        .map(|(path, owner)| {
            let types: Vec<_> = owner
                .declarations
                .types
                .iter()
                .filter(|ty| selection.owners.get(ty.name()).is_some_and(|selected| selected.root == owner.root))
                .cloned()
                .collect();
            let docs = owner
                .declarations
                .docs
                .iter()
                .filter(|(key, _)| {
                    let name = key.split(['.', ':']).next().unwrap_or_default();
                    selection.owners.get(name).is_some_and(|selected| selected.root == owner.root)
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            let union_tags = types
                .iter()
                .filter_map(|ty| {
                    owner.declarations.union_tags.get(ty.name()).map(|tag| (ty.name().to_string(), tag.clone()))
                })
                .collect();
            // The objects and listeners this crate uses from the owner, so that generators treat them as the owner does.
            let selected = |name: &str| selection.owners.get(name).is_some_and(|selected| selected.root == owner.root);
            let rust_objects =
                owner.declarations.rust_objects.iter().filter(|value| selected(&value.name)).cloned().collect();
            let rust_listeners =
                owner.declarations.rust_listeners.iter().filter(|value| selected(&value.name)).cloned().collect();
            (path, Declarations { types, docs, union_tags, rust_objects, rust_listeners, ..Declarations::default() })
        })
        .collect();
    Ok(SelectedTypes { dependencies, omitted })
}

/// The owner of a JavaScript-facing type, before types from different crates are combined for output.
pub(super) fn declaring_project<'a>(
    scope: &'a Project,
    site: &str,
    name: &str,
    imports: Option<&rexc_decl::TypeImports>,
) -> Result<&'a Project, String> {
    TypeSelection::owner(scope, site, name, imports)
}
