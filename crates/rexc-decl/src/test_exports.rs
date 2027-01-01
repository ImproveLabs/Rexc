//! `#[rexc::test_export]` functions: private ones that a test in TypeScript calls as they are.

use crate::{codes, conditional_contains, Command, CommandsDecl, Diagnostic, Result};
use syn::spanned::Spanned;

/// How a parameter gets what was read from JSON.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Passed {
    /// The value itself.
    Owned,
    /// `&T`, `&str` or `&[T]`: a reference to it.
    Borrowed,
    /// `Option<&T>`.
    OptionBorrowed,
    /// `Option<&str>` or `Option<&[T]>`.
    OptionDereferenced,
}

/// Whether `meta` is `rexc::test_export`.
pub fn is_test_export(meta: &syn::Meta) -> bool {
    let path = &meta.path().segments;
    path.len() == 2 && path[0].ident == "rexc" && path[1].ident == "test_export"
}

/// Whether `attrs` have `#[rexc::test_export]`, by itself or as `#[cfg_attr(test, rexc::test_export)]`.
pub fn has_test_export(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| is_test_export(&attr.meta)) || conditional_contains(attrs, is_test_export).is_some()
}

/// The `#[test]` that serves the module of an exported function.
pub fn test_entry(function: &syn::Ident) -> String {
    use syn::ext::IdentExt;
    format!("__rexc_serve_{}", function.unraw())
}

/// Reads an exported function: the command it is to TypeScript, whose parameters own what they get, and how each is passed.
pub fn read_test_export(item: &syn::ItemFn) -> Result<(Command, Vec<Passed>)> {
    let mut signature = item.sig.clone();
    let mut passed = Vec::new();
    for input in &mut signature.inputs {
        let syn::FnArg::Typed(input) = input else {
            return Err(Diagnostic::new(codes::COMMAND_SHAPE, input.span(), "an exported function takes no `self`")
                .help("export a function of the module, which may call the method"));
        };
        let (ty, how) = owned(&input.ty)?;
        *input.ty = ty;
        passed.push(how);
    }
    // Lifetimes only say what borrows from what, and nothing outlives the call.
    let types = signature.generics.params.iter().any(|it| !matches!(it, syn::GenericParam::Lifetime(_)));
    if !types {
        signature.generics = syn::Generics::default();
    }
    signature.inputs.insert(0, syn::parse_quote!(&self));
    let attrs = item.attrs.iter().filter(|attr| attr.path().is_ident("doc") || attr.path().is_ident("rexc"));
    let function: syn::ImplItemFn = syn::parse_quote!(#(#attrs)* #signature {});
    let module = syn::Ident::new("test_export", item.sig.ident.span());
    Ok((crate::commands::read_command(&function, &module)?, passed))
}

fn owned(ty: &syn::Type) -> Result<(syn::Type, Passed)> {
    let of = |ty: &syn::Type| -> Option<(syn::Type, bool)> {
        let syn::Type::Reference(reference) = ty else { return None };
        if reference.mutability.is_some() {
            return None;
        }
        Some(match &*reference.elem {
            syn::Type::Slice(slice) => {
                let element = &slice.elem;
                (syn::parse_quote!(::std::vec::Vec<#element>), true)
            }
            syn::Type::Path(path) if path.path.is_ident("str") => (syn::parse_quote!(::std::string::String), true),
            syn::Type::Path(path) if path.path.segments.last().is_some_and(|last| last.ident == "Path") => {
                (syn::parse_quote!(::std::path::PathBuf), true)
            }
            other => (other.clone(), false),
        })
    };
    if let Some((ty, _)) = of(ty) {
        return Ok((ty, Passed::Borrowed));
    }
    if let syn::Type::Path(path) = ty {
        let last = path.path.segments.last().filter(|last| last.ident == "Option");
        if let Some(syn::PathArguments::AngleBracketed(arguments)) = last.map(|last| &last.arguments) {
            if let Some(syn::GenericArgument::Type(inner)) = arguments.args.first() {
                if let Some((inner, dereferenced)) = of(inner) {
                    let how = if dereferenced { Passed::OptionDereferenced } else { Passed::OptionBorrowed };
                    return Ok((syn::parse_quote!(::core::option::Option<#inner>), how));
                }
            }
        }
    }
    if let syn::Type::Reference(reference) = ty {
        return Err(Diagnostic::new(codes::COMMAND_SHAPE, reference.span(), "a test can't see what a `&mut` changes")
            .help("export a function that answers the changed value"));
    }
    Ok((ty.clone(), Passed::Owned))
}

/// The commands that the exported functions among `items`, those of one module, are together. Their name is the module's.
pub(crate) fn exports_of(items: &[syn::Item], module: &str) -> Result<Option<CommandsDecl>> {
    let mut commands = Vec::new();
    let mut entry = None;
    for item in items {
        let syn::Item::Fn(item) = item else { continue };
        if !has_test_export(&item.attrs) {
            continue;
        }
        commands.push(read_test_export(item)?.0);
        entry.get_or_insert_with(|| test_entry(&item.sig.ident));
    }
    Ok(entry.map(|entry| CommandsDecl {
        // The generator names it, which knows the module's file.
        name: syn::Ident::new("Exports", proc_macro2::Span::call_site()),
        commands,
        docs: None,
        module: module.to_string(),
        file: String::new(),
        imports: Default::default(),
        test: true,
        entry: Some(entry),
        exports: true,
    }))
}
