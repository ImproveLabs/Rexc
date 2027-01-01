use crate::types::{derive_in, read_type_input, type_input};
use crate::{
    conditional, conditional_attribute, conditional_contains, derived, docs_of, read_args, read_error_codes,
    read_module, read_rust_module, read_union_tag, ConditionalType, Declarations, Result, RustType, TypeImports,
};

use crate::error_codes::is_error_codes;

fn has_attribute(meta: &syn::Meta, name: &str) -> bool {
    let path = &meta.path().segments;
    meta.path().is_ident(name) || path.len() == 2 && path[0].ident == "rexc" && path[1].ident == name
}

fn is_module_attribute(meta: &syn::Meta) -> bool {
    let segments: Vec<String> = meta.path().segments.iter().map(|s| s.ident.to_string()).collect();
    segments == ["rexc", "module"] || segments == ["module"]
}

/// Reads one source file's declarations, and those of its inline `mod` blocks.
pub fn read_file(source: &str) -> Result<Declarations> {
    read_source(&syn::parse_file(source)?, None)
}

/// Reads an already parsed file with the cfg gate inherited from its module, if any.
pub fn read_source(file: &syn::File, parent: Option<&syn::Attribute>) -> Result<Declarations> {
    let mut out = Declarations::default();
    read_items(&file.items, &mut out, parent.or_else(|| conditional_attribute(&file.attrs)), "")?;
    Ok(out)
}

fn type_imports(items: &[syn::Item]) -> TypeImports {
    fn collect(tree: &syn::UseTree, root: Option<&str>, imports: &mut TypeImports) {
        use syn::UseTree::*;
        match tree {
            Path(path) => {
                let first = path.ident.to_string();
                collect(&path.tree, root.or(Some(first.as_str())), imports);
            }
            Group(group) => group.items.iter().for_each(|item| collect(item, root, imports)),
            Name(name) if !matches!(root, None | Some("self" | "super" | "crate")) => {
                imports.insert(name.ident.to_string(), root.unwrap().to_string());
            }
            _ => {}
        }
    }
    let mut imports = TypeImports::new();
    for item in items {
        if let syn::Item::Use(item) = item {
            if conditional_attribute(&item.attrs).is_none() {
                collect(&item.tree, None, &mut imports);
            }
        }
    }
    imports
}

/// The names that the `use` items among `items` bring into `module`.
fn uses(items: &[syn::Item], module: &str) -> Vec<crate::UseDecl> {
    fn collect(tree: &syn::UseTree, path: &mut Vec<String>, add: &mut impl FnMut(&syn::Ident, Vec<String>)) {
        use syn::UseTree::*;
        // `a::{self}` names `a`.
        let named = |path: &[String], last: &syn::Ident| {
            let last = (path.is_empty() || last != "self").then(|| last.to_string());
            path.iter().cloned().chain(last).collect::<Vec<_>>()
        };
        match tree {
            Path(part) => {
                path.push(part.ident.to_string());
                collect(&part.tree, path, add);
                path.pop();
            }
            Group(group) => group.items.iter().for_each(|item| collect(item, path, add)),
            Name(name) if name.ident == "self" => {
                if let Some(last) = path.last() {
                    add(&syn::Ident::new(last, name.ident.span()), path.clone());
                }
            }
            Name(name) => add(&name.ident, named(path, &name.ident)),
            Rename(renamed) if renamed.rename != "_" => add(&renamed.rename, named(path, &renamed.ident)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for item in items {
        if let syn::Item::Use(item) = item {
            if conditional_attribute(&item.attrs).is_none() {
                collect(&item.tree, &mut Vec::new(), &mut |name, path| {
                    out.push(crate::UseDecl { name: name.to_string(), path, module: module.to_string() });
                });
            }
        }
    }
    out
}

/// The `#[rexc::service]`, `#[rexc::provide]` or `#[rexc::start]` attribute among `attrs`, with its arguments, when it is
/// there: an error when it is conditional (under a `cfg_attr`, or in a module under a `cfg`).
fn linked_attribute(
    attrs: &[syn::Attribute],
    kind: crate::linked::LinkedAttribute,
    parent: Option<&syn::Attribute>,
    place: impl Fn() -> String,
) -> Result<Option<Vec<crate::Arg>>> {
    let is = |meta: &syn::Meta| crate::linked::is_linked_attribute(meta) == Some(kind);
    if let Some(attr) = conditional_contains(attrs, is) {
        return Err(conditional(attr).within(place()));
    }
    let Some(attr) = attrs.iter().find(|attr| is(&attr.meta)) else { return Ok(None) };
    if let Some(gate) = parent {
        return Err(conditional(gate)
            .within(place())
            .help(format!("declare it unconditionally; target a platform with `#[rexc::{}(android)]`", kind.name())));
    }
    Ok(Some(match &attr.meta {
        syn::Meta::List(list) => read_args(list.tokens.clone())?,
        _ => Vec::new(),
    }))
}

/// The commands of `item`, when it is an impl with `#[rexc::commands]`. A `cfg` on it or its module does not change what a
/// client calls.
fn commands_of(item: &syn::ItemImpl, imports: &TypeImports, prefix: &str) -> Result<Option<crate::CommandsDecl>> {
    if let Some(attr) = conditional_contains(&item.attrs, crate::is_commands_attribute) {
        return Err(conditional(attr).within(format!("{prefix}{}", crate::quote_type(&item.self_ty))));
    }
    let Some(attr) = item.attrs.iter().find(|attr| crate::is_commands_attribute(&attr.meta)) else { return Ok(None) };
    let mut commands = crate::read_commands(item)?;
    if let syn::Meta::List(list) = &attr.meta {
        let served = crate::read_commands_args(list.tokens.clone())
            .map_err(|error| error.within(format!("{prefix}{}", commands.name)))?;
        commands.entry = served.map(|_| crate::commands_entry(&commands.name));
    }
    commands.module = prefix.to_string();
    commands.imports = imports.clone();
    Ok(Some(commands))
}

/// Reads what only the tests of a file have, which [`read_source()`] passes over: their commands and types with
/// `rexc::Json`, and the names in scope there. `inside`: the whole file is a module of the tests.
pub fn read_tests(file: &syn::File, inside: bool) -> Result<Declarations> {
    let mut out = Declarations::default();
    read_test_items(&file.items, &mut out, inside, "")?;
    Ok(out)
}

fn read_test_items(items: &[syn::Item], out: &mut Declarations, inside: bool, prefix: &str) -> Result<()> {
    let imports = type_imports(items);
    if inside {
        out.uses.extend(uses(items, prefix));
    }
    let of_tests = |attrs: &[syn::Attribute]| inside || crate::test_only(attrs);
    for input in items.iter().filter_map(type_input).filter(|input| of_tests(&input.attrs)) {
        if crate::is_json(&input.attrs).map_err(|e| e.within(input.ident.to_string()))? {
            crate::check_json(&input)?;
            let (module, file) = (prefix.to_string(), String::new());
            out.json_types.push(crate::JsonDecl { item: input, module, file, imports: imports.clone(), test: true });
        }
    }
    if let Some(exports) = crate::test_exports::exports_of(items, prefix)? {
        out.commands.push(crate::CommandsDecl { imports: imports.clone(), ..exports });
        // What is in scope in a module of the tests was read above.
        if !inside {
            out.uses.extend(uses(items, prefix));
        }
    }
    for item in items {
        match item {
            syn::Item::Impl(item) if of_tests(&item.attrs) => {
                let commands = commands_of(item, &imports, prefix)?;
                out.commands.extend(commands.map(|commands| crate::CommandsDecl { test: true, ..commands }));
            }
            // An app's own commands that its tests call too.
            syn::Item::Impl(item) => {
                if let Some(commands) = commands_of(item, &imports, prefix)?.filter(|commands| commands.entry.is_some())
                {
                    out.commands.push(crate::CommandsDecl { test: true, ..commands });
                    out.uses.extend(uses(items, prefix));
                }
            }
            syn::Item::Type(item) if inside => {
                let (item, module, imports) = (item.clone(), prefix.to_string(), imports.clone());
                out.aliases.push(crate::AliasDecl { item, module, imports });
            }
            syn::Item::Mod(module) => {
                if let Some((_, items)) = &module.content {
                    let prefix = format!("{prefix}{}::", module.ident);
                    read_test_items(items, out, of_tests(&module.attrs), &prefix)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn read_items(
    items: &[syn::Item],
    out: &mut Declarations,
    parent: Option<&syn::Attribute>,
    prefix: &str,
) -> Result<()> {
    let imports = type_imports(items);
    out.uses.extend(uses(items, prefix));
    let constant_imports = crate::constants::constant_imports(items);
    for input in items.iter().filter_map(type_input) {
        if !crate::test_only(&input.attrs)
            && crate::is_json(&input.attrs).map_err(|e| e.within(input.ident.to_string()))?
        {
            crate::check_json(&input)?;
            out.json_types.push(crate::JsonDecl {
                item: input.clone(),
                module: prefix.to_string(),
                file: String::new(),
                imports: imports.clone(),
                test: false,
            });
        }
        let gate = parent.or_else(|| input.attrs.iter().find(|attr| attr.path().is_ident("cfg")));
        if let Some(gate) = gate.filter(|_| {
            derived(&input.attrs).is_some()
                || input.attrs.iter().any(|attr| is_error_codes(&attr.meta))
                || conditional_contains(&input.attrs, |meta| derive_in(meta).is_some()).is_some()
        }) {
            let name = input.ident.to_string();
            let diagnostic = conditional(gate).within(format!("{prefix}{name}"));
            out.conditional_types.insert(name, ConditionalType { diagnostic, file: None });
            continue;
        }
        if let Some(ty) =
            parent.is_none().then(|| crate::constants::derived_constant_type(&input, prefix)).transpose()?.flatten()
        {
            out.constant_types.insert(input.ident.to_string(), ty);
        }
        if let Some(ty) = read_type_input(&input)? {
            out.constant_types.entry(ty.name().to_string()).or_insert_with(|| crate::ConstantType {
                module: prefix.to_string(),
                item: input.clone(),
                tag: read_union_tag(&input).map_or_else(|_| "type".into(), |tag| tag.name),
                named: false,
            });
            if let syn::Data::Struct(data) = &input.data {
                out.record_fields.insert(ty.name().to_string(), data.fields.iter().cloned().collect());
            }
            if matches!(ty, RustType::Union { .. }) {
                out.union_tags.insert(ty.name().to_string(), read_union_tag(&input)?);
                if let syn::Data::Enum(data) = &input.data {
                    out.union_fields.insert(
                        ty.name().into(),
                        data.variants.iter().flat_map(|case| case.fields.iter().cloned()).collect(),
                    );
                }
            }
            if !imports.is_empty() {
                out.type_imports.insert(ty.name().to_string(), imports.clone());
            }
            out.types.push(ty);
        }
        if input.attrs.iter().any(|attr| is_error_codes(&attr.meta)) {
            let error = read_error_codes(&input)?;
            out.type_imports.insert(error.name.clone(), imports.clone());
            out.error_codes.push(error);
        }
    }
    out.docs.extend(docs_of(items));
    for item in items {
        match item {
            syn::Item::Const(item) => {
                use crate::constants::is_constant_attribute;
                use syn::spanned::Spanned;
                let exports: Vec<_> = item.attrs.iter().filter(|attr| is_constant_attribute(&attr.meta)).collect();
                let hidden = parent.or_else(|| conditional_attribute(&item.attrs));
                if let Some(gate) =
                    conditional_contains(&item.attrs, is_constant_attribute).or(hidden.filter(|_| !exports.is_empty()))
                {
                    return Err(crate::Diagnostic::new(
                        crate::codes::CONSTANT_ATTRIBUTE,
                        gate.span(),
                        "constant exports must be unconditional",
                    )
                    .within(item.ident.to_string())
                    .help("declare the constant and its export without a cfg gate"));
                }
                if hidden.is_some() {
                    continue;
                }
                let export = if let Some(attr) = exports.first() {
                    if exports.len() != 1 {
                        return Err(crate::Diagnostic::new(
                            crate::codes::CONSTANT_ATTRIBUTE,
                            attr.span(),
                            "duplicate constant export",
                        )
                        .within(item.ident.to_string())
                        .help("list the languages in one #[rexc::constant(...)] attribute"));
                    }
                    let args = match &attr.meta {
                        syn::Meta::List(list) => read_args(list.tokens.clone())?,
                        _ => Vec::new(),
                    };
                    crate::constant_export(item, &args)?
                } else {
                    crate::ConstantExport::default()
                };
                out.constants.push(crate::Constant {
                    item: item.clone(),
                    export,
                    module: prefix.to_string(),
                    file: String::new(),
                });
            }
            syn::Item::Trait(item) => {
                let service = crate::linked::LinkedAttribute::Service;
                if let Some(args) =
                    linked_attribute(&item.attrs, service, parent, || format!("{prefix}{}", item.ident))?
                {
                    out.services.push(crate::linked::read_service(item, &args)?);
                    continue;
                }
                if let Some(attr) = conditional_contains(&item.attrs, |meta| has_attribute(meta, "listener")) {
                    return Err(conditional(attr).within(item.ident.to_string()));
                }
                if let Some(attr) = item.attrs.iter().find(|attr| has_attribute(&attr.meta, "listener")) {
                    use syn::spanned::Spanned;
                    if let Some(gate) = parent {
                        return Err(conditional(gate).within(item.ident.to_string()));
                    }
                    if !matches!(attr.meta, syn::Meta::Path(_)) {
                        return Err(crate::Diagnostic::new(
                            crate::codes::ATTRIBUTE,
                            attr.span(),
                            "a listener takes no attribute arguments",
                        )
                        .within(item.ident.to_string())
                        .help("write #[rexc::listener] on the trait"));
                    }
                    let listener = crate::read_rust_listener(item)?;
                    out.rust_module_imports.insert(listener.name.clone(), imports.clone());
                    out.rust_listeners.push(listener);
                    continue;
                }
                if let Some(attr) = conditional_contains(&item.attrs, is_module_attribute) {
                    return Err(conditional(attr).within(item.ident.to_string()));
                }
                if let Some(attr) = item.attrs.iter().find(|attr| is_module_attribute(&attr.meta)) {
                    if let Some(gate) = parent {
                        return Err(conditional(gate).within(format!("{prefix}{}", item.ident)));
                    }
                    let args = match &attr.meta {
                        syn::Meta::List(list) => read_args(list.tokens.clone())?,
                        _ => Vec::new(),
                    };
                    let module = read_module(item, &args)?;
                    if !imports.is_empty() {
                        out.module_imports.insert(module.name.clone(), imports.clone());
                    }
                    out.modules.push(module);
                }
            }
            syn::Item::Impl(item) => {
                use syn::spanned::Spanned;
                let place = || format!("{prefix}{}", crate::quote_type(&item.self_ty));
                let provide = crate::linked::LinkedAttribute::Provide;
                if let Some(args) = linked_attribute(&item.attrs, provide, parent, place)? {
                    out.providers.push(crate::linked::read_provider(item, &args, &imports)?);
                    continue;
                }
                if let Some(commands) = commands_of(item, &imports, prefix)? {
                    if !crate::test_only(&item.attrs) {
                        // Only the tests are served, and they have a client of their own.
                        out.commands.push(crate::CommandsDecl { entry: None, ..commands });
                    }
                    continue;
                }
                if let Some(attr) =
                    conditional_contains(&item.attrs, |meta| is_module_attribute(meta) || has_attribute(meta, "object"))
                {
                    return Err(conditional(attr).within(place()));
                }
                if let Some(attr) = item
                    .attrs
                    .iter()
                    .find(|attr| is_module_attribute(&attr.meta) || has_attribute(&attr.meta, "object"))
                {
                    if let Some(gate) = parent {
                        return Err(crate::Diagnostic::new(
                            crate::codes::CONDITIONAL,
                            gate.span(),
                            "a Rust module impl is unconditional",
                        )
                        .within(place())
                        .help("keep the impl unconditional and put the conditional code in the function bodies"));
                    }
                    let args = match &attr.meta {
                        syn::Meta::List(list) => read_args(list.tokens.clone())?,
                        _ => Vec::new(),
                    };
                    let object = has_attribute(&attr.meta, "object");
                    let module =
                        if object { crate::read_rust_object(item, &args)? } else { read_rust_module(item, &args)? };
                    if !imports.is_empty() {
                        out.rust_module_imports.insert(module.name.clone(), imports.clone());
                    }
                    if object {
                        out.rust_objects.push(module);
                    } else {
                        out.rust_modules.push(module);
                    }
                }
            }
            syn::Item::Fn(item) => {
                let start = crate::linked::LinkedAttribute::Start;
                if let Some(args) =
                    linked_attribute(&item.attrs, start, parent, || format!("{prefix}{}", item.sig.ident))?
                {
                    out.starts.push(crate::linked::read_start(item, &args)?);
                }
            }
            syn::Item::Type(item) => {
                let (item, module, imports) = (item.clone(), prefix.to_string(), imports.clone());
                out.aliases.push(crate::AliasDecl { item, module, imports });
            }
            syn::Item::Macro(item) => {
                out.layouts.extend(crate::layouts::read_layouts(item, &constant_imports.names, parent, prefix)?);
            }
            syn::Item::Mod(module) => {
                if crate::test_only(&module.attrs) {
                    continue;
                }
                if let Some((_, items)) = &module.content {
                    read_items(
                        items,
                        out,
                        parent.or_else(|| conditional_attribute(&module.attrs)),
                        &format!("{prefix}{}::", module.ident),
                    )?;
                }
            }
            _ => {}
        }
    }
    if !constant_imports.is_empty() {
        out.constant_imports.insert(prefix.to_string(), constant_imports);
    }
    Ok(())
}
