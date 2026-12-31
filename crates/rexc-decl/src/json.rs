//! Types with `#[derive(rexc::Json)]`: those whose serde JSON gets a generated TypeScript type. What their `#[serde(...)]`
//! attributes mean is for the generator to say, which reads them with serde's own parser.

use crate::{codes, conditional, conditional_contains, read_args, Diagnostic, Result, TypeImports};
use syn::spanned::Spanned;

/// A type that derives `rexc::Json`, as written.
#[derive(Clone)]
pub struct JsonDecl {
    pub item: syn::DeriveInput,
    /// The path of its module, each part with `::` after it.
    pub module: String,
    /// Its file, relative to the crate.
    pub file: String,
    /// What its module imports from other crates.
    pub imports: TypeImports,
    /// Only the tests have it ([`crate::read_tests()`]).
    pub test: bool,
}

/// A `type` item, which a type with `rexc::Json` may name.
#[derive(Clone)]
pub struct AliasDecl {
    pub item: syn::ItemType,
    pub module: String,
    pub imports: TypeImports,
}

/// One name of a `use` item: `use a::Type as Name;`.
#[derive(Clone)]
pub struct UseDecl {
    pub name: String,
    /// What it names, as written: `["a", "Type"]`.
    pub path: Vec<String>,
    /// The module of the item, each part with `::` after it.
    pub module: String,
}

impl JsonDecl {
    /// Its name in TypeScript: the one that serde has for it (`#[serde(rename = "Name")]`), or Rust's. That of a struct
    /// with a `tag` is the tag's value, and says nothing of the type.
    pub fn name(&self) -> String {
        let (mut renamed, mut tagged) = (None, false);
        for attr in self.item.attrs.iter().filter(|attr| attr.path().is_ident("serde")) {
            // What does not parse here is serde's to report.
            let _ = attr.parse_nested_meta(|meta| {
                tagged |= meta.path.is_ident("tag");
                if meta.path.is_ident("rename") && meta.input.peek(syn::Token![=]) {
                    renamed = Some(meta.value()?.parse::<syn::LitStr>()?);
                } else if meta.input.peek(syn::Token![=]) {
                    meta.value()?.parse::<syn::Expr>()?;
                } else if meta.input.peek(syn::token::Paren) {
                    let inner;
                    syn::parenthesized!(inner in meta.input);
                    inner.parse::<proc_macro2::TokenStream>()?;
                }
                Ok(())
            });
        }
        tagged &= matches!(self.item.data, syn::Data::Struct(_));
        renamed
            .filter(|name| !tagged && name.parse::<syn::Ident>().is_ok())
            .map_or(self.item.ident.to_string(), |name| name.value())
    }
}

/// `#[rexc(json)]` or `#[rexc(json = "Type")]` on a type, a variant or a field.
#[derive(Clone)]
pub enum JsonAttribute {
    /// The type implements serde's traits by hand, and its JSON is that of its fields as declared.
    AsDeclared,
    /// The JSON is that of another Rust type.
    As(Box<syn::Type>),
}

fn derives(meta: &syn::Meta, names: &[&str], krate: &str) -> bool {
    use syn::parse::Parser;
    let syn::Meta::List(list) = meta else { return false };
    list.path.is_ident("derive")
        && syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated
            .parse2(list.tokens.clone())
            .is_ok_and(|paths| {
                paths.iter().any(|path| {
                    let known = path.segments.last().is_some_and(|last| names.iter().any(|name| last.ident == name));
                    known && (path.segments.len() == 1 || path.segments.len() == 2 && path.segments[0].ident == krate)
                })
            })
}

fn derives_json(meta: &syn::Meta) -> bool {
    derives(meta, &["Json"], "rexc")
}

/// Whether `attrs` derive serde's trait `name` (`Serialize`, `Deserialize`).
pub fn derives_serde(attrs: &[syn::Attribute], name: &str) -> bool {
    attrs.iter().any(|attr| derives(&attr.meta, &[name], "serde"))
}

/// Whether the type derives `rexc::Json`, unconditionally: one derived under a `cfg_attr` is an error.
pub fn is_json(attrs: &[syn::Attribute]) -> Result<bool> {
    match conditional_contains(attrs, derives_json) {
        Some(attr) => Err(conditional(attr)),
        None => Ok(attrs.iter().any(|attr| derives_json(&attr.meta))),
    }
}

/// Fails for what makes the JSON of a type depend on how the crate is built: a `cfg` on a field or a variant, or a
/// `cfg_attr` that adds a serde or Rexc attribute. A `cfg` on the type itself does not change its JSON.
pub fn check_json(input: &syn::DeriveInput) -> Result<()> {
    let name = input.ident.to_string();
    let check = |place: String, attrs: &[syn::Attribute], inside: bool| -> Result<()> {
        let decides = |meta: &syn::Meta| {
            meta.path().is_ident("serde")
                || meta.path().is_ident("rexc")
                || derives(meta, &["Serialize", "Deserialize"], "serde")
        };
        let gate = attrs.iter().find(|attr| inside && attr.path().is_ident("cfg"));
        match gate.or_else(|| conditional_contains(attrs, decides)) {
            Some(attr) => Err(Diagnostic::new(
                codes::CONDITIONAL,
                attr.span(),
                "the type's JSON would depend on how the crate is built",
            )
            .within(place)
            .help("write the field, variant or attribute without a cfg")),
            None => Ok(()),
        }
    };
    let fields = |owner: &str, fields: &syn::Fields| -> Result<()> {
        fields.iter().enumerate().try_for_each(|(index, field)| {
            let field_name = field.ident.as_ref().map_or_else(|| index.to_string(), ToString::to_string);
            check(format!("{owner}.{field_name}"), &field.attrs, true)
        })
    };
    check(name.clone(), &input.attrs, false)?;
    match &input.data {
        syn::Data::Struct(data) => fields(&name, &data.fields),
        syn::Data::Enum(data) => data.variants.iter().try_for_each(|variant| {
            let case = format!("{name}::{}", variant.ident);
            check(case.clone(), &variant.attrs, true)?;
            fields(&case, &variant.fields)
        }),
        syn::Data::Union(data) => {
            Err(Diagnostic::new(codes::TYPE_SHAPE, data.union_token.span, "serde has no JSON for a `union`")
                .within(name)
                .help("derive `rexc::Json` on a struct or an enum"))
        }
    }
}

/// The `json` argument of the `#[rexc(...)]` attributes in `attrs`. The other arguments are for other derives.
pub fn json_attribute(attrs: &[syn::Attribute]) -> Result<Option<JsonAttribute>> {
    let mut found = None;
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("rexc")) {
        let syn::Meta::List(list) = &attr.meta else { continue };
        for arg in read_args(list.tokens.clone())?.into_iter().filter(|arg| arg.name == "json") {
            if found.is_some() {
                return Err(Diagnostic::new(codes::ATTRIBUTE, arg.span, "`json` is given twice").help("keep one"));
            }
            found = Some(match arg.value {
                None => JsonAttribute::AsDeclared,
                Some(text) => JsonAttribute::As(Box::new(syn::parse_str(&text).map_err(|_| {
                    Diagnostic::new(codes::ATTRIBUTE, arg.span, format!("`{text}` is not a Rust type"))
                        .help("name the Rust type whose JSON it has, such as `#[rexc(json = \"Option<String>\")]`")
                })?)),
            });
        }
    }
    Ok(found)
}
