//! What a name in a type stands for: a type with `rexc::Json`, an alias, a type parameter, or none of the crate's.

use crate::project::Project;
use rexc_decl::{codes, AliasDecl, Diagnostic, JsonDecl, TypeImports};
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
    /// Nothing that Rexc reads declares it.
    Elsewhere,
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

    pub fn find(&self, projects: &BTreeMap<&'a Path, &'a Project>, path: &syn::Path) -> Result<Found<'a>, Diagnostic> {
        let name = &path.segments.last().expect("a path has a segment").ident;
        if path.segments.len() == 1 && self.parameters.iter().any(|parameter| name == parameter) {
            return Ok(Found::Parameter);
        }
        let root = self.root(path);
        let root = root.as_deref().filter(|root| !["crate", "self", "super"].contains(root));
        if matches!(root, Some("std" | "core" | "alloc")) {
            return Ok(Found::Elsewhere);
        }
        // The crates it can be from: the one that the path names, or this one before those it depends on.
        let named = root.and_then(|root| self.owner.dependency_imports.get(root));
        let steps: Vec<Vec<&'a Project>> = match named {
            Some(None) => return Ok(Found::Elsewhere),
            Some(Some(directory)) => {
                let Some(dependency) = projects.get(directory.as_path()).copied() else { return Ok(Found::Elsewhere) };
                vec![vec![dependency], dependency.dependencies.iter().map(|project| &**project).collect()]
            }
            None => vec![vec![self.owner], self.owner.dependencies.iter().map(|project| &**project).collect()],
        };
        for (step, own) in steps.into_iter().zip([root.is_none(), false]) {
            let mut found = Vec::new();
            for project in step {
                let types = project.declarations.json_types.iter().filter(|decl| decl.item.ident == *name);
                found.extend(types.map(|decl| (&decl.module, Found::Type(project, decl))));
                let aliases = project.declarations.aliases.iter().filter(|alias| alias.item.ident == *name);
                found.extend(aliases.map(|alias| (&alias.module, Found::Alias(project, alias))));
            }
            // Of several, the one beside it.
            if found.len() > 1 && path.segments.len() == 1 && own {
                if let Some(beside) = found.iter().position(|(module, _)| *module == self.module) {
                    return Ok(found.swap_remove(beside).1);
                }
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
