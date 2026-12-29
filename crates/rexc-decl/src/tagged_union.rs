use std::collections::BTreeMap;

use proc_macro2::Span;
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Meta};

use crate::names::lower_camel;
use crate::{codes, read_args, CaseStyle, Diagnostic, Result, RustType, Shape, UnionCase};

/// The JavaScript discriminator for a union and source locations for its fields.
#[derive(Clone, Debug)]
pub struct UnionTag {
    pub name: String,
    pub span: Span,
    cases: BTreeMap<String, Span>,
    fields: BTreeMap<(String, String), Span>,
}

/// Reads a `rexc::Union` enum's `#[rexc(tag = "...")]`, defaulting to `type`.
pub fn read_union_tag(input: &DeriveInput) -> Result<UnionTag> {
    let owner = input.ident.unraw().to_string();
    let mut tag = None;
    for attr in input.attrs.iter().filter(|attr| attr.path().is_ident("rexc")) {
        let Meta::List(list) = &attr.meta else { return Err(tag_error(attr.span()).within(&owner)) };
        for arg in read_args(list.tokens.clone())?.into_iter().filter(|arg| arg.name != "json") {
            match (arg.name.as_str(), arg.value.filter(|s| !s.is_empty()), &tag) {
                ("tag", Some(name), None) => tag = Some((name, arg.span)),
                _ => return Err(tag_error(arg.span).within(&owner)),
            }
        }
    }
    let (name, span) = tag.unwrap_or_else(|| ("type".into(), input.ident.span()));
    let mut cases = BTreeMap::new();
    let mut fields = BTreeMap::new();
    if let Data::Enum(data) = &input.data {
        for variant in &data.variants {
            let case = variant.ident.unraw().to_string();
            cases.insert(case.clone(), variant.fields.span());
            for field in &variant.fields {
                if let Some(field_name) = &field.ident {
                    fields.insert((case.clone(), field_name.unraw().to_string()), field_name.span());
                }
            }
        }
    }
    Ok(UnionTag { name, span, cases, fields })
}

fn tag_error(span: Span) -> Diagnostic {
    Diagnostic::new(codes::UNION_TAG, span, "expected one non-empty union tag")
        .help("write `#[rexc(tag = \"kind\")]` on the enum, or omit it to use `type`")
}

/// Resolves a case's fields in the tagged JavaScript shape, including a flattened record payload.
/// Call this only for unions that reach a Rust-implemented module's JavaScript API.
pub fn tagged_case_fields<'a>(
    union: &str,
    case: &'a UnionCase,
    tag: &UnionTag,
    find: crate::canonical::Find<'a>,
) -> Result<&'a [(String, Shape)]> {
    let place = format!("{union}::{}", case.name);
    let span = tag.cases.get(&case.name).copied().unwrap_or(tag.span);
    let fields = if case.style == CaseStyle::Tuple {
        match case.values.as_slice() {
            [(_, Shape::Named(name))] => match find(name) {
                Some(RustType::Record { fields, .. }) => Some(fields.as_slice()),
                _ => None,
            },
            _ => None,
        }
        .ok_or_else(|| {
            Diagnostic::new(codes::TAGGED_CASE, span, "a tagged case's unnamed value must be a Rexc record")
                .within(&place)
                .help(format!("name the field, for example `{} {{ value: T }}`", case.name))
        })?
    } else {
        case.values.as_slice()
    };
    if let Some((field, _)) = fields.iter().find(|(name, _)| lower_camel(name) == tag.name) {
        let field_span = tag.fields.get(&(case.name.clone(), field.clone())).copied().unwrap_or(span);
        return Err(Diagnostic::new(
            codes::TAGGED_CASE,
            field_span,
            format!("a JavaScript field uses the union tag `{}`", tag.name),
        )
        .within(format!("{place}.{field}"))
        .help("rename the field or choose another tag, such as `#[rexc(tag = \"kind\")]`"));
    }
    Ok(fields)
}
