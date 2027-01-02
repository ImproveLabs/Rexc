//! Rexc's macros: `#[rexc::module]`, a module declared on a Rust trait or inherent impl, and the derives of the types it uses
//! (`rexc::Record`, `rexc::Enum`, `rexc::Union`). Declarations are read by `rexc-decl`, the one reader `rexc-codegen` uses
//! too, and what is wrong with one is a compile error at the line that says it.
//!
//! The trait becomes the module's caller API and mock (`module`); the derives write the codec and canonical text of a
//! type (`derive`).

mod commands;
mod constant;
mod derive;
mod entry;
mod error_codes;
mod fields;
#[cfg(feature = "js")]
mod js;
mod linked;
mod location;
mod module;
mod test_entry;
mod test_export;
mod web_derive;
mod written_out;

use proc_macro::TokenStream;

#[proc_macro_attribute]
pub fn constant(args: TokenStream, item: TokenStream) -> TokenStream {
    entry::constant(args, item)
}

#[proc_macro_attribute]
pub fn module(args: TokenStream, item: TokenStream) -> TokenStream {
    entry::attribute(args, item)
}

/// A record: a struct with named fields, crossing as Expo's record.
#[proc_macro_derive(Record, attributes(rexc))]
pub fn derive_record(input: TokenStream) -> TokenStream {
    entry::derive(input, rexc_decl::Derive::Record)
}

/// Shorthand for `#[derive(rexc::Record)]`.
#[proc_macro_attribute]
pub fn record(args: TokenStream, item: TokenStream) -> TokenStream {
    syn::parse_macro_input!(args as syn::parse::Nothing);
    let item = proc_macro2::TokenStream::from(item);
    quote::quote!(#[derive(::rexc::Record)] #item).into()
}

/// An enum of unit variants, crossing by the variant's name in camel case.
#[proc_macro_derive(Enum, attributes(rexc))]
pub fn enumeration(input: TokenStream) -> TokenStream {
    entry::derive(input, rexc_decl::Derive::Enum)
}

/// A union: an enum whose variants carry nothing, one value, or named values (a record named after the variant).
#[proc_macro_derive(Union, attributes(rexc))]
pub fn union(input: TokenStream) -> TokenStream {
    entry::derive(input, rexc_decl::Derive::Union)
}

/// A type of constants alone: a struct with named fields, or an enum whose cases may have fields. It crosses in no call,
/// so its fields may borrow (`&'static str`, `&'static [T]`).
#[proc_macro_derive(Constant, attributes(rexc))]
pub fn constant_type(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);
    match rexc_decl::constant_type(&input, "") {
        Ok(_) => TokenStream::new(),
        Err(error) => error.to_syn().to_compile_error().into(),
    }
}

/// A type whose serde JSON gets a generated TypeScript type. It expands to nothing: `rexc-codegen` reads the source.
/// `serde` is among its attributes for a type that implements serde's traits by hand.
#[proc_macro_derive(Json, attributes(rexc, serde))]
pub fn json(input: TokenStream) -> TokenStream {
    entry::json(input)
}

/// Commands: the functions of an impl, which a generated TypeScript client calls by name with JSON arguments and results.
#[proc_macro_attribute]
pub fn commands(args: TokenStream, item: TokenStream) -> TokenStream {
    commands::commands(args, item)
}

/// A function, private or not, that a test in TypeScript calls: `#[cfg_attr(test, rexc::test_export)]`.
#[proc_macro_attribute]
pub fn test_export(args: TokenStream, item: TokenStream) -> TokenStream {
    test_export::test_export(args, item)
}

/// A function that a test in TypeScript starts as a program: `#[rexc::test_entry] fn serve() { ... }`, in code that only tests have.
#[proc_macro_attribute]
pub fn test_entry(args: TokenStream, item: TokenStream) -> TokenStream {
    test_entry::test_entry(args, item)
}

/// Declared codes and messages for a Rust module's fallible functions.
#[proc_macro_derive(ErrorCodes, attributes(rexc))]
pub fn error_codes(input: TokenStream) -> TokenStream {
    entry::error_codes(input)
}

#[proc_macro_attribute]
pub fn object(args: TokenStream, item: TokenStream) -> TokenStream {
    entry::object(args, item)
}

#[proc_macro_attribute]
pub fn listener(args: TokenStream, item: TokenStream) -> TokenStream {
    entry::listener(args, item)
}

/// A service: a trait one crate declares and another implements, which Rust calls with `rexc::service::<dyn Trait>()`.
#[proc_macro_attribute]
pub fn service(args: TokenStream, item: TokenStream) -> TokenStream {
    linked::service(args, item)
}

/// A service's provider: the `impl Service for Type` the link crate constructs (`Default`) and installs.
#[proc_macro_attribute]
pub fn provide(args: TokenStream, item: TokenStream) -> TokenStream {
    linked::provide(args, item)
}

/// A start hook: a public function the link crate calls once per process, after the crates it depends on start.
#[proc_macro_attribute]
pub fn start(args: TokenStream, item: TokenStream) -> TokenStream {
    linked::start(args, item)
}
