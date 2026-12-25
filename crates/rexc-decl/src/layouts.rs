//! Reads the layouts a `rexc_buffer::layout!` declares. The macro checks and expands them; this reading only has to
//! tell the generator what the macro was given.

use std::collections::BTreeMap;

use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{braced, parenthesized, Token};

use crate::{codes, ConstantLanguage, Diagnostic, Result};

/// One struct of a `rexc_buffer::layout!`.
#[derive(Clone)]
pub struct LayoutDecl {
    pub name: syn::Ident,
    pub view: String,
    pub open: bool,
    /// The doc comment, each line ended with a line break, as the macro's descriptor holds it.
    pub doc: String,
    /// The size in bytes, when the layout gives its own offsets.
    pub size: Option<usize>,
    pub fields: Vec<LayoutField>,
    /// The languages `#[rexc_buffer(kotlin)]` and `#[rexc_buffer(swift)]` ask for a view in (never TypeScript).
    pub languages: Vec<ConstantLanguage>,
    pub module: String,
    pub file: String,
}

#[derive(Clone)]
pub struct LayoutField {
    pub name: syn::Ident,
    pub ty: syn::Type,
    pub offset: Option<usize>,
    pub out: bool,
    pub sync: bool,
    pub doc: String,
}

struct Layouts(Vec<LayoutDecl>);

fn doc_line(attribute: &syn::Attribute) -> syn::Result<String> {
    if let syn::Meta::NameValue(syn::MetaNameValue {
        value: syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(text), .. }),
        ..
    }) = &attribute.meta
    {
        return Ok(format!("{}\n", text.value()));
    }
    Err(syn::Error::new_spanned(attribute, "a layout's doc comment is text"))
}

fn number(input: ParseStream) -> syn::Result<Option<usize>> {
    if !input.peek(Token![=]) {
        return Ok(None);
    }
    input.parse::<Token![=]>()?;
    input.parse::<syn::LitInt>()?.base10_parse().map(Some)
}

impl Parse for LayoutField {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut doc = String::new();
        for attribute in input.call(syn::Attribute::parse_outer)? {
            doc.push_str(&doc_line(&attribute)?);
        }
        let name = input.parse()?;
        input.parse::<Token![:]>()?;
        let ty = input.parse()?;
        let mut field = Self { name, ty, offset: number(input)?, out: false, sync: false, doc };
        while !input.is_empty() && !input.peek(Token![,]) {
            let flag: syn::Ident = input.parse()?;
            match flag.to_string().as_str() {
                "out" => field.out = true,
                "sync" => field.sync = true,
                _ => return Err(syn::Error::new(flag.span(), "a field is `out`, `sync` or both")),
            }
        }
        Ok(field)
    }
}

impl Parse for LayoutDecl {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let (mut doc, mut open, mut languages) = (String::new(), false, Vec::new());
        for attribute in input.call(syn::Attribute::parse_outer)? {
            if attribute.path().is_ident("doc") {
                doc.push_str(&doc_line(&attribute)?);
                continue;
            }
            if !attribute.path().is_ident("rexc_buffer") {
                return Err(syn::Error::new_spanned(&attribute, "a layout takes doc comments and #[rexc_buffer(...)]"));
            }
            attribute.parse_nested_meta(|meta| {
                let language = if meta.path.is_ident("open") {
                    open = true;
                    return Ok(());
                } else if meta.path.is_ident("kotlin") {
                    ConstantLanguage::Kotlin
                } else if meta.path.is_ident("swift") {
                    ConstantLanguage::Swift
                } else {
                    return Err(meta.error("expected open, kotlin or swift"));
                };
                if !languages.contains(&language) {
                    languages.push(language);
                }
                Ok(())
            })?;
        }
        input.parse::<syn::Visibility>()?;
        if input.peek(syn::Ident) && input.fork().call(syn::Ident::parse_any)? == "open" {
            input.parse::<syn::Ident>()?;
            open = true;
        }
        input.parse::<Token![struct]>()?;
        let name = input.parse()?;
        let view;
        parenthesized!(view in input);
        let view = view.parse::<syn::Ident>()?.to_string();
        let size = number(input)?;
        let body;
        braced!(body in input);
        let fields = body.parse_terminated(LayoutField::parse, Token![,])?.into_iter().collect();
        Ok(Self { name, view, open, doc, size, fields, languages, module: String::new(), file: String::new() })
    }
}

impl Parse for Layouts {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut all = Vec::new();
        while !input.is_empty() {
            all.push(input.parse()?);
        }
        Ok(Self(all))
    }
}

/// Whether `path` names `rexc_buffer::layout`: in full, also through `rexc`, or as `imports` bring it in.
fn is_layout(path: &syn::Path, imports: &BTreeMap<String, String>) -> bool {
    let names: Vec<_> = path.segments.iter().map(|part| part.ident.to_string()).collect();
    let Some((first, rest)) = names.split_first() else { return false };
    let first = imports.get(first).unwrap_or(first);
    let full = std::iter::once(first.as_str()).chain(rest.iter().map(String::as_str)).collect::<Vec<_>>().join("::");
    matches!(full.as_str(), "rexc_buffer::layout" | "rexc::rexc_buffer::layout")
}

/// The layouts `item` declares, none when it is another macro. One behind a cfg gate can't generate a view.
pub(crate) fn read_layouts(
    item: &syn::ItemMacro,
    imports: &BTreeMap<String, String>,
    parent: Option<&syn::Attribute>,
    module: &str,
) -> Result<Vec<LayoutDecl>> {
    if !is_layout(&item.mac.path, imports) {
        return Ok(Vec::new());
    }
    let mut layouts = item.mac.parse_body::<Layouts>()?.0;
    if parent.or_else(|| crate::conditional_attribute(&item.attrs)).is_some() {
        if let Some(layout) = layouts.iter().find(|layout| !layout.languages.is_empty()) {
            return Err(Diagnostic::new(
                codes::LAYOUT,
                layout.name.span(),
                "a layout with a generated view is unconditional",
            )
            .within(format!("{module}{}", layout.name))
            .help("declare the layout without a cfg gate"));
        }
        return Ok(Vec::new());
    }
    for layout in &mut layouts {
        layout.module = module.to_string();
    }
    Ok(layouts)
}
