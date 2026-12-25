use std::collections::BTreeMap;
use syn::spanned::Spanned;
use syn::{ItemConst, Visibility};

use crate::{codes, Arg, Diagnostic, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConstantLanguage {
    TypeScript,
    Kotlin,
    Swift,
}

#[derive(Clone)]
pub struct Constant {
    pub item: ItemConst,
    pub export: ConstantExport,
    pub module: String,
    pub file: String,
}

/// The names a module's `use` items bring in.
#[derive(Clone, Default)]
pub struct ConstantImports {
    /// Each name's path.
    pub names: BTreeMap<String, String>,
    /// The paths of the modules whose every name comes in (`use sizes::*`).
    pub globs: Vec<String>,
}

impl ConstantImports {
    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && self.globs.is_empty()
    }
}

/// A struct or an enum that a constant's value may have: one with a Rexc derive.
#[derive(Clone)]
pub struct ConstantType {
    /// The module that declares it, as [`Constant::module`] is written.
    pub module: String,
    pub item: syn::DeriveInput,
    /// The field that tells the cases of an enum with fields apart in TypeScript.
    pub tag: String,
    /// Whether it derives `rexc::Constant`, so that TypeScript gets the type by name beside the constants.
    pub named: bool,
}

fn derives_constant(meta: &syn::Meta) -> bool {
    use syn::parse::Parser;
    let syn::Meta::List(list) = meta else { return false };
    if !list.path.is_ident("derive") {
        return false;
    }
    let paths = syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated.parse2(list.tokens.clone());
    paths.is_ok_and(|paths| {
        paths.iter().any(|path| {
            path.is_ident("Constant")
                || path.segments.len() == 2 && path.segments[0].ident == "rexc" && path.segments[1].ident == "Constant"
        })
    })
}

/// `item` as a constant's type, when it derives `rexc::Constant`.
pub(crate) fn derived_constant_type(item: &syn::DeriveInput, module: &str) -> Result<Option<ConstantType>> {
    if let Some(attr) = crate::conditional_contains(&item.attrs, derives_constant) {
        return Err(crate::conditional(attr).within(item.ident.to_string()));
    }
    if !item.attrs.iter().any(|attr| derives_constant(&attr.meta)) {
        return Ok(None);
    }
    constant_type(item, module).map(Some)
}

/// Checks what `#[derive(rexc::Constant)]` is on and reads it.
pub fn constant_type(item: &syn::DeriveInput, module: &str) -> Result<ConstantType> {
    let error = |span, message: &str, help: &str| {
        Err(Diagnostic::new(codes::TYPE_SHAPE, span, message).within(item.ident.to_string()).help(help))
    };
    if !item.generics.params.is_empty() {
        return error(item.generics.span(), "a constant's type is never generic", "write `&'static` for its borrows");
    }
    let conditional = |attrs: &[syn::Attribute]| match crate::conditional_attribute(attrs) {
        Some(attr) => Err(crate::conditional(attr).within(item.ident.to_string())),
        None => Ok(()),
    };
    let tag = crate::read_union_tag(item)?.name;
    let clash = |fields: &syn::Fields| {
        let mut names = fields.iter().filter_map(|field| field.ident.as_ref());
        names.find(|name| crate::names::lower_camel(&syn::ext::IdentExt::unraw(*name).to_string()) == tag).cloned()
    };
    match &item.data {
        syn::Data::Struct(data) if matches!(data.fields, syn::Fields::Named(_)) => {
            data.fields.iter().try_for_each(|field| conditional(&field.attrs))?;
        }
        syn::Data::Enum(data) => {
            for case in &data.variants {
                conditional(&case.attrs)?;
                case.fields.iter().try_for_each(|field| conditional(&field.attrs))?;
                if matches!(&case.fields, syn::Fields::Unnamed(fields) if fields.unnamed.len() != 1) {
                    return error(
                        case.fields.span(),
                        "a case carries named fields or one record",
                        "name the fields: `Case { x: T, y: U }`",
                    );
                }
                if let Some(field) = clash(&case.fields) {
                    return error(
                        field.span(),
                        "a field has the name of the tag that tells the cases apart",
                        "rename the field or choose another tag, such as `#[rexc(tag = \"kind\")]`",
                    );
                }
            }
        }
        _ => {
            return error(
                item.ident.span(),
                "a constant's type is a struct with named fields, or an enum",
                "write `struct Name { field: T }`",
            )
        }
    }
    Ok(ConstantType { module: module.to_string(), item: item.clone(), tag, named: true })
}

#[derive(Clone, Default)]
pub struct ConstantExport {
    pub languages: Vec<ConstantLanguage>,
    pub typescript_name: Option<String>,
}

/// The standard Option type, possibly qualified as core::option::Option or std::option::Option.
pub fn option_inner(ty: &syn::Type) -> Option<&syn::Type> {
    let syn::Type::Path(ty) = ty else { return None };
    if ty.qself.is_some() {
        return None;
    }
    let segments: Vec<_> = ty.path.segments.iter().map(|segment| segment.ident.to_string()).collect();
    let names: Vec<_> = segments.iter().map(String::as_str).collect();
    if !matches!(names.as_slice(), ["Option"] | ["core" | "std", "option", "Option"]) {
        return None;
    }
    let syn::PathArguments::AngleBracketed(arguments) = &ty.path.segments.last()?.arguments else { return None };
    match arguments.args.iter().next()? {
        syn::GenericArgument::Type(inner) if arguments.args.len() == 1 => Some(inner),
        _ => None,
    }
}

/// The greatest integer that JavaScript's number type represents safely.
pub const MAX_SAFE_INTEGER: i128 = (1 << 53) - 1;

pub(crate) fn constant_imports(items: &[syn::Item]) -> ConstantImports {
    fn collect(tree: &syn::UseTree, path: &mut Vec<String>, imports: &mut ConstantImports) {
        use syn::UseTree::*;
        match tree {
            Path(part) => {
                path.push(part.ident.to_string());
                collect(&part.tree, path, imports);
                path.pop();
            }
            Group(group) => group.items.iter().for_each(|item| collect(item, path, imports)),
            Name(name) if !name.ident.eq("self") => {
                let name = name.ident.to_string();
                path.push(name.clone());
                imports.names.insert(name, path.join("::"));
                path.pop();
            }
            Name(_) => {
                if let Some(name) = path.last() {
                    imports.names.insert(name.clone(), path.join("::"));
                }
            }
            Rename(rename) if rename.ident == "self" => {
                imports.names.insert(rename.rename.to_string(), path.join("::"));
            }
            Rename(rename) => {
                path.push(rename.ident.to_string());
                imports.names.insert(rename.rename.to_string(), path.join("::"));
                path.pop();
            }
            Glob(_) => imports.globs.push(path.join("::")),
        }
    }
    let mut imports = ConstantImports::default();
    for item in items {
        if let syn::Item::Use(item) = item {
            if item.leading_colon.is_none() && crate::conditional_attribute(&item.attrs).is_none() {
                collect(&item.tree, &mut Vec::new(), &mut imports);
            }
        }
    }
    imports
}

/// The macro validates the export markers and leaves the original Rust constant in place.
pub fn constant_export(item: &ItemConst, args: &[Arg]) -> Result<ConstantExport> {
    let error = |span, message| {
        Diagnostic::new(codes::CONSTANT_ATTRIBUTE, span, message)
            .within(item.ident.to_string())
            .help("write a pub const with #[rexc::constant(typescript, kotlin, swift)], listing only the languages that need it")
    };
    if !matches!(item.vis, Visibility::Public(_)) {
        return Err(error(item.ident.span(), "a Rexc constant must be public"));
    }
    let mut export = ConstantExport::default();
    for arg in args {
        if arg.name == "name" {
            let name = arg.value.as_deref().ok_or_else(|| error(arg.span, "expected name = \"IDENTIFIER\""))?;
            if export.typescript_name.is_some() {
                return Err(error(arg.span, "the TypeScript name was already specified"));
            }
            use syn::ext::IdentExt;
            use syn::parse::Parser;
            let normalized = name.replace('$', "a");
            let valid = name == "_"
                || syn::Ident::parse_any.parse_str(&normalized).is_ok_and(|ident| ident == normalized.as_str());
            if !valid || name.starts_with("r#") || crate::names::is_javascript_reserved(name) {
                return Err(error(arg.span, "the TypeScript name must be a valid export identifier"));
            }
            export.typescript_name = Some(name.to_string());
            continue;
        }
        let language = match (arg.name.as_str(), &arg.value) {
            ("typescript", None) => ConstantLanguage::TypeScript,
            ("kotlin", None) => ConstantLanguage::Kotlin,
            ("swift", None) => ConstantLanguage::Swift,
            _ => return Err(error(arg.span, "expected typescript, kotlin or swift")),
        };
        if export.languages.contains(&language) {
            return Err(error(arg.span, "this language was already listed"));
        }
        export.languages.push(language);
    }
    if let Some(attr) = crate::conditional_attribute(&item.attrs) {
        return Err(error(attr.span(), "an exported constant must be unconditional"));
    }
    if export.languages.is_empty() {
        return Err(error(item.ident.span(), "choose at least one of typescript, kotlin and swift"));
    }
    if export.typescript_name.is_some() && !export.languages.contains(&ConstantLanguage::TypeScript) {
        return Err(error(item.ident.span(), "name is available only when exporting to TypeScript"));
    }
    Ok(export)
}

pub(crate) fn is_constant_attribute(meta: &syn::Meta) -> bool {
    let path = &meta.path().segments;
    meta.path().is_ident("constant") || path.len() == 2 && path[0].ident == "rexc" && path[1].ident == "constant"
}
