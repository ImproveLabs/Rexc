use crate::coded;
use crate::spec::{self, Callbacks, Crate};
use crate::RustTypes;
use rexc_decl::codes::SHARED_PACKAGE;
use rexc_decl::{Declarations, RustType};
use std::collections::{BTreeMap, BTreeSet};

use super::javascript_unions::check_javascript_unions;
use super::types;
use super::types::names;
use super::Project;

fn shared_kotlin_package(project: &Project, what: &str, packages: &BTreeSet<String>) -> Result<String, String> {
    if project.kotlin_package_declared {
        return Ok(project.kotlin_package.clone().unwrap_or_default());
    }
    Err(coded(
        SHARED_PACKAGE,
        what,
        format!(
            "Kotlin modules of several packages use it ({})",
            packages.iter().cloned().collect::<Vec<_>>().join(", ")
        ),
        "name the package it goes to with `kotlin-package = \"...\"` in `[package.metadata.rexc]`",
    ))
}

fn kotlin_type_placements(project: &Project) -> Result<BTreeMap<String, String>, String> {
    type_packages(&project.declarations)
        .into_iter()
        .map(|(name, packages)| {
            let package = match packages.len() {
                0 => project.kotlin_package.clone().unwrap_or_default(),
                1 => packages.into_iter().next().unwrap(),
                _ => shared_kotlin_package(project, &name, &packages)?,
            };
            Ok((name, package))
        })
        .collect()
}

/// Resolve the platform Spec import before either output directory necessarily exists.
fn web_types_import(project: &Project) -> Result<String, String> {
    let web = super::generate::destination(&project.output_root("web"));
    let typescript = super::generate::destination(&project.output_root("typescript"));
    let types = crate::typescript::file_names::import(&project.typescript_file, "types");
    relative_import(&web, &typescript.join(types.trim_start_matches("./")))
}

/// The import of `target` from a file in `dir`.
fn relative_import(dir: &std::path::Path, target: &std::path::Path) -> Result<String, String> {
    for (depth, ancestor) in dir.ancestors().enumerate() {
        if let Ok(rest) = target.strip_prefix(ancestor) {
            let prefix = if depth == 0 { "./".to_string() } else { "../".repeat(depth) };
            let path = rest.iter().map(|part| part.to_string_lossy()).collect::<Vec<_>>().join("/");
            return Ok(format!("{prefix}{path}"));
        }
    }
    Err(format!("cannot import {} relative to {}", target.display(), dir.display()))
}

/// The import of each object wrapper that a dependency writes and this crate's web files use, by the object's name.
fn dependency_web_wrappers(
    project: &Project,
    projects: &BTreeMap<&std::path::Path, &Project>,
    dependencies: &[(&std::path::Path, Declarations)],
) -> Result<BTreeMap<String, String>, String> {
    let own = super::generate::destination(&project.output_root("typescript"));
    let mut out = BTreeMap::new();
    for (root, declarations) in dependencies {
        let theirs = &projects[root];
        let directory = super::generate::destination(&theirs.output_root("typescript"));
        for object in &declarations.rust_objects {
            let file = crate::typescript::file_names::web_file(&theirs.typescript_file, &object.name);
            let wrapper = relative_import(&own, &directory.join(file))?;
            out.insert(object.name.clone(), wrapper);
        }
    }
    Ok(out)
}

/// The files of `generated/`, by their path: the language (`kotlin`, `swift`, `typescript`, `web`) and the file, which
/// lands in the language's output directory (`generated/android/kotlin`, `generated/ios/swift`, ...).
pub fn files(project: &Project) -> Result<BTreeMap<String, String>, String> {
    let projects = types::projects_in_scope(project)?;
    let selected = types::select_types(project)?;
    let mut native_types: BTreeMap<_, _> =
        projects.iter().map(|(&root, project)| (root, native_types(project))).collect();
    let (android, apple) = native_types.get_mut(project.root.as_path()).unwrap();
    android.retain(|name| !selected.omitted.contains(name));
    apple.retain(|name| !selected.omitted.contains(name));
    let layouts = projects
        .values()
        .map(|owner| kotlin_type_placements(owner).map(|packages| (owner.root.as_path(), packages)))
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    types::check_type_collisions(&projects, &layouts, &native_types)?;
    let dependencies: Vec<_> =
        selected.dependencies.iter().map(|(owner, declarations)| (declarations, &layouts[owner])).collect();
    let mut own = project.declarations.clone();
    own.types.retain(|ty| !selected.omitted.contains(ty.name()));
    let kotlin_package = project.kotlin_package.clone().unwrap_or_default();
    let mut types = RustTypes::from_declarations(&own, &dependencies);
    let unplaced = BTreeMap::new();
    let mut type_sources: BTreeMap<_, _> = project
        .declarations
        .types
        .iter()
        .zip(&project.type_files)
        .map(|(ty, file)| (ty.name(), file.as_str()))
        .collect();
    for (root, declarations) in &selected.dependencies {
        let owner = projects[root];
        for (ty, file) in owner.declarations.types.iter().zip(&owner.type_files) {
            if declarations.find(ty.name()).is_some() {
                type_sources.insert(ty.name(), file.as_str());
            }
        }
    }
    let web_wrappers = dependency_web_wrappers(project, &projects, &selected.dependencies)?;
    let krate = Crate {
        name: &project.name,
        lib_file: &project.lib_file,
        declarations: &own,
        files: &project.files,
        type_sources: &type_sources,
        kotlin_types_package: &kotlin_package,
        dependencies: &dependencies,
        placed: &unplaced,
        web_wrappers: &web_wrappers,
        typescript_file: &project.typescript_file,
    };
    let exports = super::rust_exports::read_rust_exports(project, &projects, &krate)?;
    check_javascript_unions(&own, &types)?;
    let header = format!("Generated by Rexc from {} ({}). Do not edit.", project.name, project.source_dir);
    let mut out = BTreeMap::new();
    out.insert(project.manifest_file.clone(), crate::rexc_json::file(&krate, &header, &exports)?);
    let mut callbacks = Callbacks::default();
    let mut bodies = Vec::new();
    for module in &project.declarations.modules {
        if module.kotlin_package().is_some() {
            bodies.push((module, spec::kotlin_spec(&krate, module, &mut callbacks)?));
        }
        if module.swift.is_some() {
            out.insert(format!("swift/{}Spec.swift", module.name), spec::swift_spec(&krate, module));
        }
    }

    // Each type and callback goes to the package of the modules that use it; one that modules of several packages use
    // goes to `kotlin-package`, as does one no module uses.
    let mut placed = layouts[project.root.as_path()].clone();
    types.place(placed.clone());
    for (name, packages) in callbacks.uses() {
        let package = if packages.len() == 1 {
            packages.first().unwrap().clone()
        } else {
            shared_kotlin_package(project, name, packages)?
        };
        placed.insert(name.to_string(), package);
    }
    let krate = Crate { placed: &placed, ..krate };
    for (module, body) in &bodies {
        let package = module.kotlin_package().unwrap();
        out.insert(
            format!("kotlin/{}/{}Spec.kt", package.replace('.', "/"), module.name),
            spec::kotlin_spec_file(&krate, module, body)?,
        );
    }
    // Registration (REXC.md 6.6): Kotlin's list per package, as Gradle may compile each package's folder on its own;
    // Swift's in one file, as a Swift target is one module.
    let mut by_package: BTreeMap<&str, Vec<&rexc_decl::ModuleDecl>> = BTreeMap::new();
    for (module, _) in &bodies {
        by_package.entry(module.kotlin_package().unwrap()).or_default().push(module);
    }
    let object = spec::modules_object(&project.name);
    for (package, modules) in by_package {
        out.insert(
            format!("kotlin/{}/{object}.kt", package.replace('.', "/")),
            spec::kotlin_modules(&header, &project.name, package, &modules),
        );
    }
    let apple: Vec<&rexc_decl::ModuleDecl> =
        project.declarations.modules.iter().filter(|m| m.swift.is_some()).collect();
    if !apple.is_empty() {
        out.insert(format!("swift/{object}.swift"), spec::swift_modules(&header, &project.name, &apple));
    }
    let callback_packages: BTreeSet<&String> = callbacks.uses().filter_map(|(name, _)| placed.get(name)).collect();
    for package in callback_packages {
        let body = callbacks.kotlin(&header, package, &[], &placed);
        let imports = spec::kotlin_imports(&krate, package, &body);
        out.insert(
            format!("kotlin/{}/Callbacks.kt", package.replace('.', "/")),
            callbacks.kotlin(&header, package, &imports, &placed),
        );
    }
    for (path, text) in crate::typescript::files(&krate, &header, &types, &exports)? {
        out.insert(format!("typescript/{path}"), text);
    }
    let web_modules: Vec<&rexc_decl::ModuleDecl> =
        project.declarations.modules.iter().filter(|m| m.audience != rexc_decl::Audience::Rs).collect();
    for (path, text) in crate::typescript::web_files(&krate, &header, &web_modules)? {
        out.insert(format!("typescript/{path}"), text);
    }
    if !project.declarations.rust_objects.is_empty() {
        let objects: Vec<&rexc_decl::RustModuleDecl> = project.declarations.rust_objects.iter().collect();
        for (path, text) in crate::typescript::web_object_files(&krate, &header, &objects, &exports)? {
            out.insert(format!("typescript/{path}"), text);
        }
    }
    if !project.declarations.rust_modules.is_empty() || !project.declarations.rust_objects.is_empty() {
        let mut carried = crate::typescript::reachable_types(&krate, {
            let mut pending = Vec::new();
            for module in &project.declarations.rust_modules {
                for function in &module.functions {
                    for p in &function.parameters {
                        crate::typescript::type_names(&p.ty, &mut pending);
                    }
                    crate::typescript::type_names(&function.returns, &mut pending);
                }
            }
            pending
        });
        carried.extend(exports.reachable.iter().cloned());
        let inputs = crate::typescript::input_namespace(&krate, &carried);
        let rust_modules: Vec<&rexc_decl::RustModuleDecl> = project.declarations.rust_modules.iter().collect();
        for (path, text) in crate::typescript::web_rust_files(&krate, &header, &rust_modules, &exports, &inputs)? {
            out.insert(format!("typescript/{path}"), text);
        }
    }
    for module in &project.declarations.modules {
        if module.web.is_some() {
            out.insert(
                format!("web/{}Spec.ts", module.name),
                spec::typescript_web_spec(&krate, module, &web_types_import(project)?),
            );
        }
    }
    // The crate that declares a type writes it, whether or not its own members reach it: a crate that uses it only
    // imports it, and two crates writing one type would define a class twice. This crate can't see which crates use
    // its types, so it writes every one that Kotlin or Swift can represent.
    let (mut android, mut apple) = native_types[project.root.as_path()].clone();
    // Only a crate with a native module writes native types its own members don't reach. A crate that names its
    // `kotlin-package` also writes them for Kotlin, whatever its modules are: its module may be Swift-only while the
    // crate that uses its types needs them in Kotlin, and Kotlin has no other place to get them from.
    let wants_swift = |project: &Project| project.declarations.modules.iter().any(|m| m.swift.is_some());
    let wants_kotlin =
        project.kotlin_package_declared || project.declarations.modules.iter().any(|m| m.kotlin.is_some());
    // This crate's types and those of its dependencies that they use, as if one crate declared them all.
    let mut every = own.clone();
    dependencies.iter().for_each(|(declarations, _)| every.types.extend(declarations.types.iter().cloned()));
    let every_type = RustTypes::from_declarations(&every, &[]);
    let mentions = |name: &str| {
        let mut named = Vec::new();
        match every.find(name) {
            Some(RustType::Record { fields, .. }) => fields.iter().for_each(|(_, s)| s.names(&mut named)),
            Some(RustType::Union { cases, .. }) => {
                cases.iter().flat_map(|c| &c.values).for_each(|(_, s)| s.names(&mut named))
            }
            _ => {}
        }
        named
    };
    // The types of this crate to write beside `have`. `writes` says whether a type's own crate can write it, leaving
    // out the types it mentions. One that mentions a type nobody writes can't be written either: a dependency's type
    // without a form in the language, or a Rust object, which has no class in Kotlin or Swift.
    let rest = |have: &BTreeSet<String>, writes: &dyn Fn(&str) -> bool| {
        let mut rest: BTreeSet<String> = every
            .types
            .iter()
            .map(|t| t.name().to_string())
            .filter(|n| !have.contains(n) && mentions(n).iter().all(|m| every.find(m).is_some()) && writes(n))
            .collect();
        loop {
            let blocked: Vec<String> = rest
                .iter()
                .filter(|name| mentions(name).iter().any(|n| !have.contains(n) && !rest.contains(n)))
                .cloned()
                .collect();
            if blocked.is_empty() {
                rest.retain(|name| own.find(name).is_some());
                return rest;
            }
            blocked.iter().for_each(|n| {
                rest.remove(n);
            });
        }
    };
    if wants_kotlin && !kotlin_package.is_empty() {
        let more = rest(&android, &|name| {
            let placed = own.find(name).is_some()
                || dependencies
                    .iter()
                    .any(|(_, packages)| packages.get(name).is_some_and(|package| !package.is_empty()));
            placed
                && every_type.kotlin_in(&kotlin_package, &kotlin_package, &BTreeSet::from([name.to_string()])).is_ok()
        });
        android.extend(more);
    }
    if wants_swift(project) {
        // An `ActivityId` is an Android activity: Swift has no form of it.
        fn activity(shape: &rexc_decl::Shape) -> bool {
            match shape {
                rexc_decl::Shape::Activity => true,
                rexc_decl::Shape::Optional(inner)
                | rexc_decl::Shape::Array(inner)
                | rexc_decl::Shape::Dictionary(inner) => activity(inner),
                _ => false,
            }
        }
        let more = rest(&apple, &|name| {
            let holds_activity = match every.find(name) {
                Some(RustType::Record { fields, .. }) => fields.iter().any(|(_, s)| activity(s)),
                Some(RustType::Union { cases, .. }) => cases.iter().flat_map(|c| &c.values).any(|(_, s)| activity(s)),
                _ => false,
            };
            let placed = own.find(name).is_some()
                || selected.dependencies.iter().any(|(owner, declarations)| {
                    declarations.find(name).is_some()
                        && (wants_swift(projects[owner]) || native_types[owner].1.contains(name))
                });
            placed && !holds_activity && every_type.swift(&BTreeSet::from([name.to_string()])).is_ok()
        });
        apple.extend(more);
    }
    let (android, apple) = (&android, &apple);
    if !android.is_empty() || !apple.is_empty() {
        let own_header = |text: String| match text.split_once('\n') {
            Some((_, rest)) => format!("// {header}\n{rest}"),
            None => text,
        };
        let packages: BTreeSet<_> = android.iter().map(|name| &placed[name]).collect();
        for package in packages {
            out.insert(
                format!("kotlin/{}/Types.kt", package.replace('.', "/")),
                own_header(types.kotlin_in(package, &kotlin_package, android)?),
            );
        }
        if !apple.is_empty() {
            out.insert(
                format!("swift/{}.swift", spec::swift_types_file(&project.name)),
                own_header(types.swift(apple)?),
            );
        }
    }
    write_native_errors(project, &krate, &types, &header, &mut out)?;
    for (path, text) in
        crate::constants::files(&own, project, &kotlin_package, &header, &project.typescript_file, &placed)?
    {
        if out.insert(path.clone(), text).is_some() {
            return Err(coded(
                rexc_decl::codes::OUTPUT_COLLISION,
                &path,
                "constants and another declaration would share this output filename",
                "rename the declaration that shares the constants filename",
            ));
        }
    }
    for (name, text) in crate::json::files(project, &projects, &header)? {
        let path = format!("typescript/{}", crate::typescript::file_names::file(&project.typescript_file, name));
        if out.insert(path.clone(), text).is_some() {
            return Err(coded(
                rexc_decl::codes::OUTPUT_COLLISION,
                &path,
                "JSON types or commands and another declaration would share this output filename",
                "rename the declaration that shares the filename",
            ));
        }
    }
    out.extend(crate::layouts::files(project, &header)?);
    // Every Kotlin and Swift file goes through the file templates (`kotlin-file`, `swift-file`).
    Ok(out
        .into_iter()
        .map(|(path, text)| (crate::native_files::apply(&path, &project.kotlin_file, &project.swift_file), text))
        .collect())
}

fn write_native_errors(
    project: &Project,
    krate: &Crate<'_>,
    types: &RustTypes,
    header: &str,
    out: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let mut kotlin = BTreeMap::new();
    let mut swift = BTreeMap::new();
    for module in &project.declarations.modules {
        let imports = project.declarations.module_imports.get(&module.name);
        for member in &module.members {
            let Some(ty) = &member.throws else { continue };
            let site = format!("{}::{}", module.name, member.name);
            let (_, error) = super::rust_exports::error_codes(project, &module.name, ty, &site, imports)?;
            if member.on_android() {
                if let Some(package) = module.kotlin_package() {
                    kotlin.insert((package, error.name.as_str()), error);
                }
            }
            if member.on_apple() && module.swift.is_some() {
                swift.insert(error.name.as_str(), error);
            }
        }
    }
    for ((package, name), error) in kotlin {
        let body = crate::error_types::kotlin(types, error).map_err(|message| format!("{name}: {message}"))?;
        let imports = spec::kotlin_imports(krate, package, &body);
        let imports = imports.iter().map(|import| format!("import {import}\n")).collect::<String>();
        out.insert(
            format!("kotlin/{}/{name}.kt", package.replace('.', "/")),
            format!("// {header}\npackage {package}\n\n{imports}\n{body}"),
        );
    }
    for (name, error) in swift {
        out.insert(format!("swift/{name}.swift"), crate::error_types::swift(header, error));
    }
    Ok(())
}

/// Types each platform needs, including types inside a member's records, unions and closures.
fn native_types(project: &Project) -> (BTreeSet<String>, BTreeSet<String>) {
    let declarations = &project.declarations;
    let mut android = BTreeSet::new();
    let mut apple = BTreeSet::new();
    if declarations.modules.is_empty() && declarations.rust_modules.is_empty() {
        let all = || declarations.types.iter().map(|ty| ty.name().to_string());
        if project.kotlin_package.is_some() {
            android.extend(all());
        }
        if project.output_dirs.contains_key("swift") {
            apple.extend(all());
        }
    }
    for module in &declarations.modules {
        for member in &module.members {
            if module.kotlin.is_some() && member.on_android() {
                reach_member(declarations, member, &mut android);
            }
            if module.swift.is_some() && member.on_apple() {
                reach_member(declarations, member, &mut apple);
            }
        }
    }
    (android, apple)
}

fn reach_member(declarations: &Declarations, member: &rexc_decl::Member, used: &mut BTreeSet<String>) {
    for name in member_names(declarations, member) {
        reached(declarations, &name, used);
    }
}

/// The type names a member's parameters, result and error mention.
fn member_names(declarations: &Declarations, member: &rexc_decl::Member) -> Vec<String> {
    let mut named = Vec::new();
    member.parameters.iter().for_each(|p| names(&p.ty, &mut named));
    names(&member.returns, &mut named);
    if let Some(ty) = &member.throws {
        let name = ty.path.segments.last().unwrap().ident.to_string();
        if let Some(error) = declarations.error_codes.iter().find(|error| error.name == name) {
            super::rust_exports::error_names(error, &mut named);
        }
    }
    named
}

/// The declared types inside `name`, itself included, of this crate's declarations.
fn reached(declarations: &Declarations, name: &str, out: &mut BTreeSet<String>) {
    let Some(ty) = declarations.find(name) else { return };
    if !out.insert(name.to_string()) {
        return;
    }
    let mut inner = Vec::new();
    match ty {
        RustType::Record { fields, .. } => fields.iter().for_each(|(_, s)| s.names(&mut inner)),
        RustType::Union { cases, .. } => cases.iter().flat_map(|c| &c.values).for_each(|(_, s)| s.names(&mut inner)),
        RustType::Enum { .. } => {}
    }
    for name in inner {
        reached(declarations, &name, out);
    }
}

/// Each of the crate's types, with the Kotlin packages of the modules whose Android members reach it.
fn type_packages(declarations: &Declarations) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> =
        declarations.types.iter().map(|t| (t.name().to_string(), BTreeSet::new())).collect();
    for module in &declarations.modules {
        let Some(package) = module.kotlin_package() else { continue };
        let mut used = BTreeSet::new();
        for member in module.members.iter().filter(|m| m.on_android()) {
            reach_member(declarations, member, &mut used);
        }
        for name in used {
            out.entry(name).or_default().insert(package.to_string());
        }
    }
    out
}
