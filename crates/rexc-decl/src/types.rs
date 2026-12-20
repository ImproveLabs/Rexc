//! Records, enums and unions declared in Rust: every struct and enum with a Rexc derive.

use crate::codes;
use crate::diagnostic::{Diagnostic, Result};
use std::collections::BTreeMap;
use syn::spanned::Spanned;
use syn::{Fields, GenericArgument, Item, PathArguments, Type};

/// A type that Rust declares, as Swift, Kotlin and the codec see it.
#[derive(Debug, Clone)]
pub enum RustType {
    Record { name: String, fields: Vec<(String, Shape)> },
    Enum { name: String, cases: Vec<String> },
    Union { name: String, cases: Vec<UnionCase> },
}

impl RustType {
    pub fn name(&self) -> &str {
        match self {
            RustType::Record { name, .. } | RustType::Enum { name, .. } | RustType::Union { name, .. } => name,
        }
    }
}

/// A union variant: its Rust name, how it is written (`V`, `V(T)` or `V { x: T }`), and its values.
#[derive(Debug, Clone)]
pub struct UnionCase {
    pub name: String,
    pub style: CaseStyle,
    pub values: Vec<(String, Shape)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseStyle {
    Unit,
    Tuple,
    Named,
}

/// A field type, by what crosses.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Scalar(&'static str),
    String,
    Data,
    Url,
    Date,
    /// `rexc::ActivityId`.
    Activity,
    Optional(Box<Shape>),
    Array(Box<Shape>),
    Dictionary(Box<Shape>),
    JsOption(Box<Shape>),
    OrderedMap(Box<Shape>),
    JsonValue,
    Named(String),
}

impl Shape {
    /// The declared names this shape uses, in order.
    pub fn names(&self, out: &mut Vec<String>) {
        match self {
            Shape::Named(name) => out.push(name.clone()),
            Shape::Optional(inner)
            | Shape::Array(inner)
            | Shape::Dictionary(inner)
            | Shape::JsOption(inner)
            | Shape::OrderedMap(inner) => inner.names(out),
            _ => {}
        }
    }
}

/// Which Rexc derive a type carries: `#[derive(rexc::Record)]`, `rexc::Enum` or `rexc::Union` (or the bare names).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Derive {
    Record,
    Enum,
    Union,
}

/// The Rexc derive among `attrs`, if any.
pub fn derived(attrs: &[syn::Attribute]) -> Option<Derive> {
    attrs.iter().filter_map(|attr| derive_in(&attr.meta)).last()
}

pub(crate) fn derive_in(meta: &syn::Meta) -> Option<Derive> {
    use syn::parse::Parser;
    let path = &meta.path().segments;
    if meta.path().is_ident("record") || path.len() == 2 && path[0].ident == "rexc" && path[1].ident == "record" {
        return Some(Derive::Record);
    }
    let syn::Meta::List(list) = meta else { return None };
    if !list.path.is_ident("derive") {
        return None;
    }
    syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated
        .parse2(list.tokens.clone())
        .ok()?
        .iter()
        .filter_map(|path| {
            let segments: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
            let rexc = segments.len() == 1 || (segments.len() == 2 && segments[0] == "rexc");
            match segments.last().map(String::as_str).filter(|_| rexc) {
                Some("Record") => Some(Derive::Record),
                Some("Enum") => Some(Derive::Enum),
                Some("Union") => Some(Derive::Union),
                _ => None,
            }
        })
        .last()
}

/// The types of one file's items that carry a Rexc derive, in order.
pub fn read_types(items: &[Item]) -> Result<Vec<RustType>> {
    let mut types = Vec::new();
    for input in items.iter().filter_map(type_input) {
        if let Some(ty) = read_type_input(&input)? {
            types.push(ty);
        }
    }
    Ok(types)
}

pub(crate) fn type_input(item: &Item) -> Option<syn::DeriveInput> {
    match item {
        Item::Struct(item) => Some(item.clone().into()),
        Item::Enum(item) => Some(item.clone().into()),
        _ => None,
    }
}

pub(crate) fn read_type_input(input: &syn::DeriveInput) -> Result<Option<RustType>> {
    if let Some(attr) = crate::conditional_contains(&input.attrs, |meta| derive_in(meta).is_some()) {
        return Err(crate::conditional(attr).within(input.ident.to_string()));
    }
    derived(&input.attrs).map(|derive| read_type(input, derive)).transpose()
}

/// One type as its derive declares it: what `#[derive(rexc::Record)]` and its siblings read.
pub fn read_type(input: &syn::DeriveInput, derive: Derive) -> Result<RustType> {
    read_type_in(input, derive).map_err(|e| e.within(input.ident.to_string()))
}

fn read_type_in(input: &syn::DeriveInput, derive: Derive) -> Result<RustType> {
    if let Some(attr) = crate::conditional_attribute(&input.attrs) {
        return Err(crate::conditional(attr));
    }
    let name = input.ident.to_string();
    let check_fields = |owner: &str, fields: &Fields| -> Result<()> {
        for field in fields {
            if let Some(attr) = crate::conditional_attribute(&field.attrs) {
                let field = field.ident.as_ref().map_or_else(|| owner.to_string(), |ident| format!("{owner}.{ident}"));
                return Err(crate::conditional(attr).within(field));
            }
        }
        Ok(())
    };
    match &input.data {
        syn::Data::Struct(data) => check_fields(&name, &data.fields)?,
        syn::Data::Enum(data) => {
            for variant in &data.variants {
                let case = format!("{name}::{}", variant.ident);
                if let Some(attr) = crate::conditional_attribute(&variant.attrs) {
                    return Err(crate::conditional(attr).within(case));
                }
                check_fields(&case, &variant.fields)?;
            }
        }
        syn::Data::Union(_) => {}
    }
    let at = |span: proc_macro2::Span, message: String| Diagnostic::new(codes::TYPE_SHAPE, span, message);
    if !input.generics.params.is_empty() {
        return Err(at(input.generics.span(), "a declared type is never generic".to_string())
            .help("declare one type for each type argument you need"));
    }
    let fields_of = |owner: &str, fields: &syn::FieldsNamed| -> Result<Vec<(String, Shape)>> {
        fields
            .named
            .iter()
            .map(|field| {
                let field_name = syn::ext::IdentExt::unraw(field.ident.as_ref().unwrap()).to_string();
                shape(&field.ty).map(|s| (field_name.clone(), s)).map_err(|e| e.within(format!("{owner}.{field_name}")))
            })
            .collect()
    };
    match (&input.data, derive) {
        (syn::Data::Struct(data), Derive::Record) => {
            let Fields::Named(fields) = &data.fields else {
                return Err(at(input.ident.span(), "a record has named fields".to_string())
                    .help(format!("write `struct {name} {{ x: T }}`, or derive `rexc::Union` for an enum")));
            };
            Ok(RustType::Record { fields: fields_of(&name, fields)?, name })
        }
        (syn::Data::Enum(data), Derive::Enum) => {
            if let Some(v) = data.variants.iter().find(|v| !matches!(v.fields, Fields::Unit)) {
                return Err(at(v.span(), "an enum's variants are units: this one carries values".to_string())
                    .within(format!("{name}::{}", v.ident))
                    .help("derive `rexc::Union` instead"));
            }
            if let Some(v) = data.variants.iter().find(|v| v.discriminant.is_some()) {
                return Err(at(v.span(), "an enum crosses by its variant's name, not a discriminant".to_string())
                    .within(format!("{name}::{}", v.ident))
                    .help("remove the `= value`"));
            }
            Ok(RustType::Enum { cases: data.variants.iter().map(|v| v.ident.to_string()).collect(), name })
        }
        (syn::Data::Enum(data), Derive::Union) => {
            let mut cases = Vec::new();
            for variant in &data.variants {
                let case = variant.ident.to_string();
                let (style, values) = match &variant.fields {
                    Fields::Unit => (CaseStyle::Unit, Vec::new()),
                    Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                        let s = shape(&fields.unnamed[0].ty).map_err(|e| e.within(format!("{name}::{case}")))?;
                        (CaseStyle::Tuple, vec![("value".to_string(), s)])
                    }
                    Fields::Unnamed(fields) => {
                        return Err(at(fields.span(), "a case carries several unnamed values".to_string())
                            .within(format!("{name}::{case}"))
                            .help(format!("name them (`{case} {{ x: T, y: U }}`) or carry one record")))
                    }
                    Fields::Named(fields) => (CaseStyle::Named, fields_of(&format!("{name}::{case}"), fields)?),
                };
                cases.push(UnionCase { name: case, style, values });
            }
            Ok(RustType::Union { name, cases })
        }
        (_, Derive::Record) => Err(at(input.ident.span(), "a record is a struct".to_string())
            .help("derive `rexc::Union` for an enum whose cases carry values")),
        (_, _) => {
            Err(at(input.ident.span(), "an enum or union is an enum".to_string())
                .help("derive `rexc::Record` for a struct"))
        }
    }
}

/// The shape of a Rust field type.
pub fn shape(ty: &Type) -> Result<Shape> {
    let at = |message: String| {
        Diagnostic::new(codes::NO_FORM, ty.span(), message)
            .help("use a scalar, `String`, `Vec`, `HashMap<String, _>`, `Option`, a `rexc::` type or a Rexc type")
    };
    let Type::Path(path) = ty else {
        return Err(at(format!("the type `{}` has no Swift form", quote_type(ty))));
    };
    let segments: Vec<String> = path.path.segments.iter().map(|s| s.ident.to_string()).collect();
    let last = path.path.segments.last().unwrap();
    let argument =
        |index: usize| -> Result<&Type> {
            let PathArguments::AngleBracketed(arguments) = &last.arguments else {
                return Err(at(format!("`{}` needs its type arguments", quote_type(ty)))
                    .help("write them, such as `Option<i32>`"));
            };
            match arguments.args.iter().filter(|a| matches!(a, GenericArgument::Type(_))).nth(index) {
                Some(GenericArgument::Type(inner)) => Ok(inner),
                _ => Err(at(format!("`{}` needs its type arguments", quote_type(ty)))
                    .help("write them, such as `Option<i32>`")),
            }
        };
    let last_name = last.ident.to_string();
    let rexc_path = segments.len() == 2 && segments[0] == "rexc";
    Ok(match last_name.as_str() {
        "bool" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "f32" | "f64" if segments.len() == 1 => {
            Shape::Scalar(scalar_name(&last_name))
        }
        "String" => Shape::String,
        "Url" if rexc_path => Shape::Url,
        "Date" if rexc_path => Shape::Date,
        "ActivityId" if rexc_path => Shape::Activity,
        "Closure" | "AsyncClosure" if rexc_path => {
            return Err(Diagnostic::new(
                codes::CLOSURE_POSITION,
                ty.span(),
                "a record or union cannot own a Rexc closure",
            )
            .help(format!(
                "keep the data in the record and take a separate `&rexc::{last_name}<Args, Result>` parameter"
            )));
        }
        "Arc" if matches!(argument(0)?, Type::Path(_)) => shape(argument(0)?)?,
        "Box" | "Arc" => {
            return Err(at("a record or union cannot hold a listener".into())
                .help("pass the listener separately to a Rust module or object method"))
        }
        "Option" => Shape::Optional(Box::new(shape(argument(0)?)?)),
        "JsOption" => Shape::JsOption(Box::new(shape(argument(0)?)?)),
        "OrderedMap" => Shape::OrderedMap(Box::new(shape(argument(0)?)?)),
        "JsonValue" => Shape::JsonValue,
        "Vec" => match shape(argument(0)?)? {
            Shape::Scalar("u8") => Shape::Data,
            element => Shape::Array(Box::new(element)),
        },
        "HashMap" => {
            if shape(argument(0)?)? != Shape::String {
                return Err(
                    at(format!("`{}`: a dictionary's keys are strings", quote_type(ty))).help("key it by `String`")
                );
            }
            Shape::Dictionary(Box::new(shape(argument(1)?)?))
        }
        "usize" | "isize" | "char" | "i128" | "u128" => {
            return Err(at(format!("`{last_name}` has no Swift form"))
                .help("use a fixed-width integer (`i32`, `u64`, ...) or a `String`"))
        }
        _ if segments.len() == 1 && matches!(last.arguments, PathArguments::None) => Shape::Named(last_name),
        _ => return Err(at(format!("the type `{}` has no Swift form", quote_type(ty)))),
    })
}

/// A scalar's Rust name as a `'static` string.
pub(crate) fn scalar_name(name: &str) -> &'static str {
    match name {
        "bool" => "bool",
        "i8" => "i8",
        "i16" => "i16",
        "i32" => "i32",
        "i64" => "i64",
        "u8" => "u8",
        "u16" => "u16",
        "u32" => "u32",
        "u64" => "u64",
        "f32" => "f32",
        _ => "f64",
    }
}

/// A type as written, for messages.
pub fn quote_type(ty: &Type) -> String {
    use quote::ToTokens;
    ty.to_token_stream().to_string()
}

/// The doc comments (`///`) of a file's public type declarations: `Type`, `Type.field`, `Type::Case` (an enum or union
/// case), or `Type::Case.field` (`value` for a tuple case's one value).
pub fn docs_of(items: &[Item]) -> BTreeMap<String, String> {
    let mut docs = BTreeMap::new();
    let mut add = |key: String, attrs: &[syn::Attribute]| {
        if let Some(doc) = doc_text(attrs) {
            docs.insert(key, doc);
        }
    };
    fn fields(owner: &str, fields: &Fields, add: &mut dyn FnMut(String, &[syn::Attribute])) {
        match fields {
            Fields::Named(named) => {
                for field in &named.named {
                    add(format!("{owner}.{}", field.ident.as_ref().unwrap()), &field.attrs);
                }
            }
            Fields::Unnamed(unnamed) => {
                for field in &unnamed.unnamed {
                    add(format!("{owner}.value"), &field.attrs);
                }
            }
            Fields::Unit => {}
        }
    }
    for item in items {
        match item {
            Item::Struct(item) if derived(&item.attrs).is_some() => {
                let name = item.ident.to_string();
                add(name.clone(), &item.attrs);
                fields(&name, &item.fields, &mut add);
            }
            Item::Enum(item) if derived(&item.attrs).is_some() => {
                let name = item.ident.to_string();
                add(name.clone(), &item.attrs);
                for variant in &item.variants {
                    let case = format!("{name}::{}", variant.ident);
                    add(case.clone(), &variant.attrs);
                    fields(&case, &variant.fields, &mut add);
                }
            }
            _ => {}
        }
    }
    docs
}

/// The text of `///` comments (`#[doc = "..."]`), one line each with the space after `///` dropped.
pub fn doc_text(attrs: &[syn::Attribute]) -> Option<String> {
    let lines: Vec<String> = attrs
        .iter()
        .filter(|attr| attr.path().is_ident("doc"))
        .filter_map(|attr| match &attr.meta {
            syn::Meta::NameValue(syn::MetaNameValue {
                value: syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(text), .. }),
                ..
            }) => Some(text.value()),
            _ => None,
        })
        .flat_map(|text| {
            text.split('\n')
                .map(|line| line.strip_prefix(' ').unwrap_or(line).trim_end().to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    let text = lines.join("\n").trim_matches('\n').to_string();
    (!text.is_empty()).then_some(text)
}
