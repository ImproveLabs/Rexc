//! `#[rexc::commands]` impls: functions that a TypeScript client calls by name, with JSON arguments and results, over
//! whatever carries the app's messages.

use crate::{codes, conditional_attribute, conditional_contains, read_args, Diagnostic, Result, TypeImports};
use std::collections::BTreeSet;
use syn::ext::IdentExt;
use syn::spanned::Spanned;

/// An impl with `#[rexc::commands]`.
#[derive(Clone)]
pub struct CommandsDecl {
    /// The type whose functions these are.
    pub name: syn::Ident,
    pub commands: Vec<Command>,
    /// The doc comment of the impl.
    pub docs: Option<String>,
    pub module: String,
    /// Its file, relative to the crate.
    pub file: String,
    pub imports: TypeImports,
    /// Only the tests have it ([`crate::read_tests()`]).
    pub test: bool,
    /// The `#[test]` in `module` that serves these to a test in TypeScript: of an impl with `#[rexc::commands(test)]`, and of
    /// exported functions ([`crate::read_test_export()`]).
    pub entry: Option<String>,
    /// They are a module's exported functions, which the generator names after its file.
    pub exports: bool,
}

#[derive(Clone)]
pub struct Command {
    pub name: syn::Ident,
    /// What TypeScript calls it.
    pub js_name: String,
    pub parameters: Vec<CommandParameter>,
    /// The type of what it answers: `T` for a function that returns `Result<T, E>`, and none for one that returns nothing.
    pub result: Option<syn::Type>,
    /// It returns a `Result`, whose error rejects the call.
    pub fallible: bool,
    pub is_async: bool,
    pub docs: Option<String>,
}

#[derive(Clone)]
pub struct CommandParameter {
    pub name: syn::Ident,
    pub js_name: String,
    pub ty: syn::Type,
}

/// What the macro adds to the impl.
const ADDED: &[&str] = &["call", "COMMANDS"];

/// Whether `meta` is `rexc::commands`.
pub fn is_commands_attribute(meta: &syn::Meta) -> bool {
    let path = &meta.path().segments;
    path.len() == 2 && path[0].ident == "rexc" && path[1].ident == "commands"
}

/// What serves the commands of an impl to a test in TypeScript.
pub enum Served {
    /// The mark does, with this value: `test = Probe::new()`, or `test` for the type's default one.
    Value(Box<syn::Expr>),
    /// A function of the same module with `#[rexc::test_entry]`, which calls `serve_with` itself: `test_entry = serve`.
    By(syn::Ident),
}

impl Served {
    /// The name of the entry, for the commands of `name`.
    pub fn entry(&self, name: &syn::Ident) -> String {
        match self {
            Served::Value(_) => commands_entry(name),
            Served::By(function) => function.unraw().to_string(),
        }
    }
}

/// What `#[rexc::commands(...)]` has in its parentheses: nothing, or what serves the commands to tests.
pub fn read_commands_args(args: proc_macro2::TokenStream) -> Result<Option<Served>> {
    use syn::parse::Parser;
    if args.is_empty() {
        return Ok(None);
    }
    let value = |input: syn::parse::ParseStream| -> syn::Result<Option<Served>> {
        let name: syn::Ident = input.parse()?;
        if name == "test_entry" {
            input.parse::<syn::Token![=]>()?;
            let function = input.parse()?;
            input.parse::<Option<syn::Token![,]>>()?;
            return Ok(Some(Served::By(function)));
        }
        if name != "test" {
            return Ok(None);
        }
        let value: syn::Expr = match input.parse::<Option<syn::Token![=]>>()? {
            Some(_) => input.parse()?,
            None => syn::parse_quote!(::core::default::Default::default()),
        };
        input.parse::<Option<syn::Token![,]>>()?;
        Ok(Some(Served::Value(Box::new(value))))
    };
    let span = args.span();
    match value.parse2(args) {
        Ok(Some(value)) => Ok(Some(value)),
        Ok(None) | Err(_) => Err(Diagnostic::new(
            codes::ATTRIBUTE,
            span,
            "`#[rexc::commands]` takes nothing but what serves it to tests",
        )
        .help("write `#[rexc::commands(test = Probe)]` with the value, `#[rexc::commands(test)]` for the type's default, or `#[rexc::commands(test_entry = serve)]` with a function that serves them")),
    }
}

/// The `#[test]` that serves the commands of `name`.
pub fn commands_entry(name: &syn::Ident) -> String {
    format!("__rexc_serve_{}", name.unraw())
}

/// Reads an impl with `#[rexc::commands]`.
pub fn read_commands(item: &syn::ItemImpl) -> Result<CommandsDecl> {
    let shape = |span, message: &str, help: &str| Diagnostic::new(codes::COMMAND_SHAPE, span, message).help(help);
    let name = match &*item.self_ty {
        syn::Type::Path(path) if path.qself.is_none() => {
            path.path.segments.last().filter(|last| last.arguments.is_empty()).map(|last| last.ident.clone())
        }
        _ => None,
    };
    let Some(name) = name.filter(|_| item.trait_.is_none() && item.generics.params.is_empty()) else {
        return Err(shape(
            item.self_ty.span(),
            "commands are the functions of a plain type",
            "write `#[rexc::commands] impl Name { ... }`, with no trait and no type parameters",
        ));
    };
    let mut commands = Vec::new();
    let mut names = BTreeSet::new();
    for member in &item.items {
        let syn::ImplItem::Fn(function) = member else {
            return Err(shape(
                member.span(),
                "every item of the impl is a command",
                "move it to an impl of its own, without `#[rexc::commands]`",
            )
            .within(name.to_string()));
        };
        let command = read_command(function, &name)?;
        if !names.insert(command.js_name.clone()) {
            return Err(Diagnostic::new(
                codes::DUPLICATE_MEMBER,
                command.name.span(),
                format!("two commands are named `{}`", command.js_name),
            )
            .within(format!("{name}::{}", command.name))
            .help("rename one, or give it another name for TypeScript with `#[rexc(name = \"...\")]`"));
        }
        commands.push(command);
    }
    let docs = crate::doc_text(&item.attrs);
    let (module, file, imports) = Default::default();
    Ok(CommandsDecl { name, commands, docs, module, file, imports, test: false, entry: None, exports: false })
}

pub(crate) fn read_command(function: &syn::ImplItemFn, owner: &syn::Ident) -> Result<Command> {
    let signature = &function.sig;
    let name = signature.ident.unraw();
    let place = format!("{owner}::{name}");
    let shape = |span, message: String, help: &str| {
        Diagnostic::new(codes::COMMAND_SHAPE, span, message).help(help).within(place.clone())
    };
    let gate = conditional_attribute(&function.attrs)
        .or_else(|| conditional_contains(&function.attrs, |meta| meta.path().is_ident("rexc")));
    if let Some(gate) = gate {
        return Err(crate::conditional(gate).within(place));
    }
    if ADDED.iter().any(|added| name == added) {
        return Err(Diagnostic::new(
            codes::RESERVED_NAME,
            signature.ident.span(),
            format!("`#[rexc::commands]` adds a `{name}` of its own"),
        )
        .within(place)
        .help("rename the function, and give it this name for TypeScript with `#[rexc(name = \"...\")]`"));
    }
    if !signature.generics.params.is_empty() {
        return Err(shape(
            signature.generics.span(),
            "a command has no type parameters or lifetimes".into(),
            "write the types it takes",
        ));
    }
    let mut js_name = crate::names::lower_camel(&name.to_string());
    for attr in function.attrs.iter().filter(|attr| attr.path().is_ident("rexc")) {
        let args = match &attr.meta {
            syn::Meta::List(list) => read_args(list.tokens.clone())?,
            _ => Vec::new(),
        };
        for arg in args {
            match (arg.name.as_str(), &arg.value) {
                ("name", Some(value)) if !value.is_empty() => js_name = value.clone(),
                _ => {
                    return Err(Diagnostic::new(
                        codes::ATTRIBUTE,
                        arg.span,
                        format!("a command has no argument `{}`", arg.name),
                    )
                    .within(place)
                    .help("a command takes `#[rexc(name = \"...\")]`, its name for TypeScript"))
                }
            }
        }
    }
    let mut inputs = signature.inputs.iter();
    let by_reference = matches!(
        inputs.next(),
        Some(syn::FnArg::Receiver(receiver)) if matches!(receiver.kind, syn::ReceiverKind::Reference(_, _, None))
    );
    if !by_reference {
        return Err(shape(
            signature.ident.span(),
            "a command takes `&self` first".into(),
            "keep what the command works with in the type, such as the window that calls",
        ));
    }
    let mut parameters: Vec<CommandParameter> = Vec::new();
    for input in inputs {
        let syn::FnArg::Typed(input) = input else { continue };
        let syn::Pat::Ident(pattern) = &*input.pat else {
            return Err(shape(
                input.pat.span(),
                "a parameter of a command is a name".into(),
                "take the whole value, and take it apart in the body",
            ));
        };
        if let syn::Type::Reference(reference) = &*input.ty {
            return Err(shape(
                reference.span(),
                format!("`{}` borrows, and nothing keeps what was read from JSON", pattern.ident),
                "take the value itself, such as `String` for `&str`",
            ));
        }
        let name = pattern.ident.unraw();
        let js_name = crate::names::lower_camel(name.to_string().trim_start_matches('_'));
        if crate::names::is_javascript_reserved(&js_name) || js_name.is_empty() {
            return Err(Diagnostic::new(
                codes::RESERVED_NAME,
                pattern.ident.span(),
                format!("TypeScript can't have a parameter `{js_name}`"),
            )
            .within(place)
            .help("rename the parameter"));
        }
        if parameters.iter().any(|other| other.js_name == js_name) {
            return Err(shape(
                pattern.ident.span(),
                format!("two parameters are `{js_name}` in TypeScript"),
                "rename one",
            ));
        }
        parameters.push(CommandParameter { name, js_name, ty: (*input.ty).clone() });
    }
    let (mut result, mut fallible) = (None, false);
    if let syn::ReturnType::Type(_, ty) = &signature.output {
        let mut answered = (**ty).clone();
        if let Some(ok) = ok_type(ty) {
            (answered, fallible) = (ok, true);
        }
        let nothing = matches!(&answered, syn::Type::Tuple(tuple) if tuple.elems.is_empty());
        result = (!nothing).then_some(answered);
    }
    let docs = crate::doc_text(&function.attrs);
    Ok(Command { name, js_name, parameters, result, fallible, is_async: signature.asyncness.is_some(), docs })
}

/// `T` of a type that is written `Result<T, ...>`.
fn ok_type(ty: &syn::Type) -> Option<syn::Type> {
    let syn::Type::Path(path) = ty else { return None };
    let last = path.path.segments.last().filter(|last| last.ident == "Result")?;
    let syn::PathArguments::AngleBracketed(arguments) = &last.arguments else { return None };
    arguments.args.iter().find_map(|argument| match argument {
        syn::GenericArgument::Type(ty) => Some(ty.clone()),
        _ => None,
    })
}
