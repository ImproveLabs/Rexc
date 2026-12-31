//! What a name in a type stands for: a type with `rexc::Json`, an alias, a type parameter, or none of the crate's.

use crate::project::Project;
use rexc_decl::{codes, AliasDecl, Diagnostic, JsonDecl, TypeImports, UseDecl};
use std::collections::BTreeMap;
use std::path::Path;
use syn::spanned::Spanned;

/// Where a type is written.
pub(super) struct Scope<'a, 's> {
    pub owner: &'a Project,
    pub module: &'s str,
    pub imports: &'s TypeImports,
    pub parameters: &'s [String],
}

pub(super) enum Found<'a> {
    Parameter,
    Type(&'a Project, &'a JsonDecl),
    Alias(&'a Project, &'a AliasDecl),
    /// Something of a crate that Rexc does not read, which a `use` gives another name: its own path.
    Renamed(syn::Path),
    /// Nothing that Rexc reads declares it.
    Elsewhere,
}

/// Where a path leads.
enum Trail<'a> {
    Found(Found<'a>),
    /// Into a crate that Rexc does not read, or that declares nothing.
    Outside,
    /// No further than into this crate: a `*`, a macro or a `cfg` has the rest.
    Lost(&'a Project),
}

type Projects<'a> = BTreeMap<&'a Path, &'a Project>;

fn declared<'a>(project: &'a Project, module: &str, name: &str) -> Option<Found<'a>> {
    let types = project.declarations.json_types.iter().filter(|decl| decl.module == module && decl.item.ident == name);
    let aliases =
        project.declarations.aliases.iter().filter(|alias| alias.module == module && alias.item.ident == name);
    let mut found =
        types.map(|decl| Found::Type(project, decl)).chain(aliases.map(|alias| Found::Alias(project, alias)));
    // Of several, each is under a `cfg`.
    found.next().filter(|_| found.next().is_none())
}

fn has_module(project: &Project, module: &str) -> bool {
    let declarations = &project.declarations;
    let types = declarations.json_types.iter().map(|decl| &decl.module);
    let aliases = declarations.aliases.iter().map(|alias| &alias.module);
    types.chain(aliases).chain(declarations.uses.iter().map(|import| &import.module)).any(|it| it.starts_with(module))
}

/// Follows `path`, written in `module` of `project`, through modules, `use` items and crates. `by` is the item that it is
/// written in, which does not name its own beginning.
fn follow<'a>(
    projects: &Projects<'a>,
    project: &'a Project,
    module: &str,
    path: &[String],
    by: Option<&UseDecl>,
    steps: usize,
) -> Trail<'a> {
    let (mut module, mut rest, mut inside) = (module.to_string(), path, false);
    while let Some((first, after)) = rest.split_first() {
        match first.as_str() {
            "crate" => module.clear(),
            "self" => {}
            "super" => {
                let Some(parent) = module.strip_suffix("::") else { return Trail::Lost(project) };
                module = parent.rfind("::").map(|end| parent[..end + 2].to_string()).unwrap_or_default();
            }
            _ => break,
        }
        (rest, inside) = (after, true);
    }
    while let Some((first, after)) = rest.split_first() {
        if after.is_empty() {
            if let Some(found) = declared(project, &module, first) {
                return Trail::Found(found);
            }
        } else {
            let inner = format!("{module}{first}::");
            if has_module(project, &inner) {
                (module, rest, inside) = (inner, after, true);
                continue;
            }
        }
        let mut uses = project.declarations.uses.iter();
        let names = |import: &&UseDecl| {
            import.name == *first && import.module == module && !by.is_some_and(|by| std::ptr::eq(by, *import))
        };
        if let Some(import) = uses.find(names).filter(|_| steps > 0) {
            let path = [&import.path, after].concat();
            return follow(projects, project, &module, &path, Some(import), steps - 1);
        }
        if inside {
            break;
        }
        return match project.dependency_imports.get(first) {
            Some(directory) => {
                let dependency = directory.as_ref().and_then(|directory| projects.get(directory.as_path()));
                match dependency.filter(|_| steps > 0) {
                    Some(dependency) => {
                        let path = [&["crate".to_string()], after].concat();
                        follow(projects, dependency, "", &path, None, steps - 1)
                    }
                    None => Trail::Outside,
                }
            }
            None if matches!(first.as_str(), "std" | "core" | "alloc") => Trail::Outside,
            None => Trail::Lost(project),
        };
    }
    Trail::Lost(project)
}

impl<'a> Scope<'a, '_> {
    /// The crate that `path` is from, as far as the path or a `use` says it.
    pub fn root(&self, path: &syn::Path) -> Option<String> {
        let first = path.segments.first()?.ident.to_string();
        if path.segments.len() == 1 {
            return self.imports.get(&first).cloned();
        }
        // `io::Error` after `use std::io;`.
        Some(self.imports.get(&first).cloned().unwrap_or(first))
    }

    /// `path` with what its first name stands for, where a `use` in the module gives that another name.
    fn renamed(&self, path: &syn::Path) -> Option<syn::Path> {
        let first = path.segments.first().filter(|_| path.leading_colon.is_none())?;
        let mut uses = self.owner.declarations.uses.iter();
        let import = uses.find(|import| first.ident == import.name && import.module == self.module)?;
        if import.path.last() == Some(&import.name) {
            return None;
        }
        let mut own: syn::Path = syn::parse_str(&format!("::{}", import.path.join("::"))).ok()?;
        own.segments.last_mut()?.arguments = first.arguments.clone();
        own.segments.extend(path.segments.iter().skip(1).cloned());
        Some(own)
    }

    pub fn find(&self, projects: &Projects<'a>, path: &syn::Path) -> Result<Found<'a>, Diagnostic> {
        let name = &path.segments.last().expect("a path has a segment").ident;
        if path.segments.len() == 1 && self.parameters.iter().any(|parameter| name == parameter) {
            return Ok(Found::Parameter);
        }
        let parts: Vec<String> = path.segments.iter().map(|segment| segment.ident.to_string()).collect();
        let last = match follow(projects, self.owner, self.module, &parts, None, 32) {
            Trail::Found(found) => return Ok(found),
            Trail::Outside => return Ok(self.renamed(path).map_or(Found::Elsewhere, Found::Renamed)),
            Trail::Lost(project) => project,
        };
        // The crates it can be from: the one where the trail ends, before those that it depends on.
        // An alias `Result<T>` somewhere is not what `Result<T, E>` means.
        let given = match &path.segments.last().expect("a path has a segment").arguments {
            syn::PathArguments::AngleBracketed(given) => given.args.len(),
            _ => 0,
        };
        let takes = |alias: &&AliasDecl| given <= alias.item.generics.params.len();
        // The types of its tests count last, as every file of tests can have its own of a name.
        let dependencies = last.dependencies.iter().map(|project| &**project).collect();
        for (step, tests) in [(vec![last], false), (dependencies, false), (vec![last], true)] {
            let mut found = Vec::new();
            for project in step {
                let types = project.declarations.json_types.iter();
                let types = types.filter(|decl| decl.item.ident == *name && decl.test == tests);
                found.extend(types.map(|decl| (&decl.module, Found::Type(project, decl))));
                let aliases = project.declarations.aliases.iter();
                let aliases = aliases.filter(|alias| alias.item.ident == *name && !tests && takes(alias));
                found.extend(aliases.map(|alias| (&alias.module, Found::Alias(project, alias))));
            }
            match found.len() {
                0 => {}
                1 => return Ok(found.remove(0).1),
                _ => {
                    return Err(Diagnostic::new(
                        codes::DUPLICATE_TYPE,
                        path.span(),
                        format!("several types Rexc reads are named `{name}`"),
                    )
                    .help("rename one, or say whose JSON the field has: `#[rexc(json = \"...\")]`"))
                }
            }
        }
        Ok(Found::Elsewhere)
    }
}
