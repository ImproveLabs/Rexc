use std::collections::BTreeSet;

use proc_macro2::Span;
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{FnArg, ImplItem, ItemImpl, Pat, PathArguments, Type, TypePath, Visibility};

use crate::names::lower_camel;
use crate::{codes, conditional_attribute, doc_text, Arg, Diagnostic, Result, TypeRef};

use super::signature::{parameter_type, return_type};

/// A module implemented by an inherent Rust impl block.
#[derive(Clone)]
pub struct RustModuleDecl {
    /// The implementing type's last path component.
    pub name: String,
    pub js_name: String,
    pub self_ty: Type,
    pub doc: Option<String>,
    pub functions: Vec<RustFunction>,
    pub span: Span,
}

#[derive(Clone)]
pub struct RustFunction {
    pub name: String,
    pub js_name: String,
    pub parameters: Vec<RustParameter>,
    pub is_async: bool,
    pub is_getter: bool,
    pub returns: TypeRef,
    /// The Rust result type, unwrapped from `Result<T, E>` and absent for an implicit unit result.
    pub return_ty: Option<Type>,
    pub error: Option<TypePath>,
    pub doc: Option<String>,
    pub span: Span,
}

impl RustFunction {
    /// Only trailing optional parameters can be omitted.
    pub fn min_arity(&self) -> usize {
        self.parameters
            .iter()
            .rposition(|parameter| !matches!(parameter.ty, TypeRef::Optional(_)))
            .map_or(0, |index| index + 1)
    }
}

#[derive(Clone)]
pub struct RustParameter {
    pub name: String,
    pub js_name: String,
    pub ty: TypeRef,
    /// The exact Rust spelling, including borrows the canonical type erases.
    pub rust_ty: Type,
    pub doc: Option<String>,
    pub span: Span,
}

impl std::fmt::Debug for RustModuleDecl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RustModuleDecl")
            .field("name", &self.name)
            .field("js_name", &self.js_name)
            .field("doc", &self.doc)
            .field("functions", &self.functions)
            .field("span", &self.span)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for RustFunction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RustFunction")
            .field("name", &self.name)
            .field("js_name", &self.js_name)
            .field("parameters", &self.parameters)
            .field("is_async", &self.is_async)
            .field("is_getter", &self.is_getter)
            .field("returns", &self.returns)
            .field("doc", &self.doc)
            .field("span", &self.span)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for RustParameter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RustParameter")
            .field("name", &self.name)
            .field("js_name", &self.js_name)
            .field("ty", &self.ty)
            .field("doc", &self.doc)
            .field("span", &self.span)
            .finish_non_exhaustive()
    }
}

/// Reads the same impl and attribute arguments whether called from a macro or from source scanning.
pub fn read_rust_module(item: &ItemImpl, args: &[Arg]) -> Result<RustModuleDecl> {
    read_impl(item, args, false)
}

pub fn read_rust_object(item: &ItemImpl, args: &[Arg]) -> Result<RustModuleDecl> {
    read_impl(item, args, true)
}

fn read_impl(item: &ItemImpl, args: &[Arg], object: bool) -> Result<RustModuleDecl> {
    let bad_impl = |span, message| {
        Diagnostic::new(codes::RUST_MODULE, span, message).help("annotate an inherent impl of a concrete named type")
    };
    let Type::Path(self_path) = &*item.self_ty else {
        return Err(bad_impl(item.self_ty.span(), "a Rust module implements a named type"));
    };
    let name = self_path.path.segments.last().unwrap().ident.unraw().to_string();
    let read = || {
        if let Some(attr) = conditional_attribute(&item.attrs) {
            return Err(unconditional(attr));
        }
        if item.trait_.is_some() || item.unsafety.is_some() || item.modifiers.defaultness.is_some() {
            return Err(bad_impl(item.impl_token.span, "a Rust module needs an inherent impl"));
        }
        if self_path.qself.is_some()
            || self_path.path.segments.iter().any(|segment| !matches!(segment.arguments, PathArguments::None))
            || !item.generics.params.is_empty()
            || item.generics.where_clause.is_some()
        {
            return Err(bad_impl(item.self_ty.span(), "a Rust module impl is never generic"));
        }
        let mut js_name = None;
        for arg in args {
            if object {
                return Err(Diagnostic::new(codes::ATTRIBUTE, arg.span, "a Rust object uses its Rust type name")
                    .help("write #[rexc::object] without arguments"));
            }
            let value = arg.value.as_deref().filter(|value| !value.is_empty() && !value.contains('\0'));
            match (arg.name.as_str(), value, &js_name) {
                ("name", Some(value), None) => js_name = Some(value.to_string()),
                _ => {
                    return Err(Diagnostic::new(codes::ATTRIBUTE, arg.span, "expected one module name")
                        .help("write `#[rexc::module]` or `#[rexc::module(name = \"Name\")]`"))
                }
            }
        }

        let mut functions = Vec::new();
        let mut names = BTreeSet::new();
        for child in &item.items {
            let ImplItem::Fn(function) = child else { continue };
            if !matches!(function.vis, Visibility::Public(_)) {
                continue;
            }
            let function = read_function(
                &name,
                &function.sig,
                &function.attrs,
                if object { Receiver::Object } else { Receiver::Module },
            )?;
            if !names.insert(function.js_name.clone()) {
                return Err(Diagnostic::new(
                    codes::DUPLICATE_MEMBER,
                    function.span,
                    format!("two Rust functions export the name `{}`", function.js_name),
                )
                .within(format!("{name}::{}", function.name))
                .help("rename one Rust function so the camel-case names differ"));
            }
            functions.push(function);
        }
        Ok(RustModuleDecl {
            name: name.clone(),
            js_name: js_name.unwrap_or_else(|| name.clone()),
            self_ty: (*item.self_ty).clone(),
            doc: doc_text(&item.attrs),
            functions,
            span: item.self_ty.span(),
        })
    };
    read().map_err(|error: Diagnostic| error.within(name))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Receiver {
    Module,
    Object,
    Listener,
}

pub(super) fn read_function(
    module: &str,
    sig: &syn::Signature,
    attrs: &[syn::Attribute],
    owner: Receiver,
) -> Result<RustFunction> {
    let name = sig.ident.unraw().to_string();
    let read = || {
        if let Some(attr) = conditional_attribute(attrs) {
            return Err(unconditional(attr));
        }
        let method = owner != Receiver::Module;
        if method != sig.receiver().is_some_and(|r| matches!(r.kind, syn::ReceiverKind::Reference(_, _, None)))
            || !method && sig.receiver().is_some()
        {
            return Err(Diagnostic::new(codes::RUST_FUNCTION, sig.span(), "invalid receiver for this Rust export")
                .help(if method {
                    "write an immutable &self receiver"
                } else {
                    "export an associated function without self"
                }));
        }
        if owner == Receiver::Listener && sig.asyncness.is_some() {
            return Err(Diagnostic::new(codes::RUST_FUNCTION, sig.span(), "a listener method is synchronous")
                .help("remove async and queue asynchronous work separately"));
        }
        if let syn::Safety::Unsafe(token) = sig.safety {
            return Err(Diagnostic::new(codes::RUST_FUNCTION, token.span, "a Rust export must be safe")
                .help("export a safe wrapper that checks its arguments"));
        }
        if !sig.generics.params.is_empty() || sig.generics.where_clause.is_some() {
            return Err(Diagnostic::new(codes::RUST_FUNCTION, sig.generics.span(), "a Rust export is never generic")
                .help("write a function with concrete parameter and result types"));
        }
        if sig.abi.is_some() || sig.variadic.is_some() {
            return Err(Diagnostic::new(codes::RUST_FUNCTION, sig.span(), "a Rust export has a fixed Rust signature")
                .help("remove the ABI and use a fixed list of parameters"));
        }
        let mut is_getter = false;
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("rexc")) {
            if owner != Receiver::Object || is_getter || !attr.parse_args::<syn::Ident>().is_ok_and(|arg| arg == "get")
            {
                return Err(Diagnostic::new(
                    codes::ATTRIBUTE,
                    attr.span(),
                    "expected a single #[rexc(get)] on an object getter",
                )
                .help("remove the attribute or declare a synchronous object getter"));
            }
            is_getter = true;
        }
        if owner == Receiver::Object && matches!(lower_camel(&name).as_str(), "dispose" | "constructor") {
            return Err(Diagnostic::new(
                codes::RESERVED_NAME,
                sig.ident.span(),
                "the object runtime reserves this member name",
            )
            .help("rename the method"));
        }

        let mut parameters = Vec::new();
        let mut names = BTreeSet::new();
        for input in &sig.inputs {
            let FnArg::Typed(input) = input else { continue };
            if let Some(attr) = conditional_attribute(&input.attrs) {
                return Err(unconditional(attr));
            }
            let Pat::Ident(binding) = &*input.pat else {
                return Err(Diagnostic::new(
                    codes::RUST_FUNCTION,
                    input.pat.span(),
                    "a Rust export names each parameter",
                )
                .help("take a named parameter and destructure it in the function body"));
            };
            if binding.by_ref.is_some() || binding.subpat.is_some() {
                return Err(Diagnostic::new(
                    codes::RUST_FUNCTION,
                    binding.span(),
                    "a Rust export needs a plain parameter name",
                )
                .help("take a named parameter and bind it again in the function body"));
            }
            let name = binding.ident.unraw().to_string();
            let js_name = lower_camel(&name);
            if !names.insert(js_name.clone()) {
                return Err(Diagnostic::new(
                    codes::RUST_FUNCTION,
                    binding.span(),
                    format!("two parameters are named `{js_name}`"),
                )
                .help("rename one parameter so the camel-case names differ"));
            }
            parameters.push(RustParameter {
                name,
                js_name,
                ty: parameter_type(&input.ty)?,
                rust_ty: (*input.ty).clone(),
                doc: doc_text(&input.attrs),
                span: binding.ident.span(),
            });
        }
        let (returns, return_ty, error) = return_type(&sig.output)?;
        if is_getter
            && (!parameters.is_empty() || sig.asyncness.is_some() || returns == TypeRef::Unit || error.is_some())
        {
            return Err(Diagnostic::new(
                codes::PROPERTY_SHAPE,
                sig.span(),
                "an object getter is synchronous and takes no arguments beyond &self",
            )
            .help("return a value directly, or remove #[rexc(get)] and use a method"));
        }
        if owner == Receiver::Listener && (returns != TypeRef::Unit || error.is_some()) {
            return Err(Diagnostic::new(codes::RUST_FUNCTION, sig.output.span(), "a listener method returns nothing")
                .help("remove the return type"));
        }
        Ok(RustFunction {
            name: name.clone(),
            js_name: lower_camel(&name),
            parameters,
            is_async: sig.asyncness.is_some(),
            is_getter,
            returns,
            return_ty,
            error,
            doc: doc_text(attrs),
            span: sig.ident.span(),
        })
    };
    read().map_err(|error: Diagnostic| error.within(format!("{module}::{name}")))
}

fn unconditional(attr: &syn::Attribute) -> Diagnostic {
    Diagnostic::new(codes::CONDITIONAL, attr.span(), "a Rust export needs a single unconditional signature")
        .help("keep the export unconditional and put the conditional code in its body")
}
