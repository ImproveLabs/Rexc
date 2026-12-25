use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use rexc_decl::{doc_text, ConstantLanguage, ConstantType};
use syn::ext::IdentExt;

use crate::rust_types::lower_camel_ident;

use super::evaluate::{has_fields, kind, Evaluator, Kind, Scope};
use super::number::Numeric;
use super::output::quoted;

/// The TypeScript types that constants name: those that derive `rexc::Constant`.
pub(super) struct Types {
    /// Each type's declaration, with the crate that declares it.
    declared: BTreeMap<String, (usize, String)>,
    /// The types being described that have no name in TypeScript.
    active: BTreeSet<String>,
}

impl Types {
    pub(super) fn new() -> Self {
        Self { declared: BTreeMap::new(), active: BTreeSet::new() }
    }

    pub(super) fn text(&self) -> String {
        self.declared.values().map(|(_, text)| format!("{text}\n")).collect()
    }
}

/// `kind` in TypeScript, as code in `scope` names it, and whether a constant of it needs the type written: a literal
/// alone would lose what else the value may be.
pub(super) fn describe(
    kind: &Kind,
    scope: Scope<'_>,
    evaluator: &mut Evaluator<'_>,
    types: &mut Types,
) -> Result<(String, bool), &'static str> {
    Ok(match kind {
        Kind::Numeric(Numeric::Signed(128) | Numeric::Unsigned(128)) => ("number | bigint".into(), false),
        Kind::Numeric(_) => ("number".into(), false),
        Kind::Bool => ("boolean".into(), false),
        Kind::Text => ("string".into(), false),
        Kind::Optional(inner) => {
            let (ty, _) = describe(inner, scope, evaluator, types)?;
            if matches!(**inner, Kind::Optional(_)) {
                (ty, true)
            } else {
                (format!("{ty} | null"), true)
            }
        }
        Kind::List(inner) => {
            let (ty, annotate) = describe(inner, scope, evaluator, types)?;
            (format!("ReadonlyArray<{ty}>"), annotate)
        }
        Kind::Tuple(items) => {
            let mut parts = Vec::new();
            let mut annotate = false;
            for item in items {
                let (ty, needed) = describe(item, scope, evaluator, types)?;
                parts.push(ty);
                annotate |= needed;
            }
            (format!("readonly [{}]", parts.join(", ")), annotate)
        }
        Kind::Record(name) | Kind::Enum(name) => {
            let (krate, ty) =
                evaluator.type_named(name, scope).ok_or("its type must derive rexc::Constant or rexc::Record")?;
            let scope = Scope { krate, module: &ty.module };
            if ty.named {
                declare(ty, scope, evaluator, types)?;
                return Ok((ty.item.ident.to_string(), true));
            }
            if !types.active.insert(name.clone()) {
                return Err("recursive record types cannot describe a constant");
            }
            let described = match &ty.item.data {
                syn::Data::Struct(data) => {
                    let (fields, annotate) = fields(ty, &data.fields, scope, evaluator, types)?;
                    let fields: Vec<_> =
                        fields.iter().map(|(name, ty, _)| format!("readonly {}: {ty}", key(name))).collect();
                    (format!("{{ {} }}", fields.join("; ")), annotate)
                }
                syn::Data::Enum(data) => {
                    let cases = cases(ty, data, scope, evaluator, types)?;
                    let cases: Vec<_> = cases.into_iter().map(|(_, case)| case).collect();
                    (cases.join(" | "), has_fields(data))
                }
                syn::Data::Union(_) => return Err("a constant has no Rust union"),
            };
            types.active.remove(name);
            described
        }
    })
}

/// Writes the declaration of `ty`, once.
fn declare(
    ty: &ConstantType,
    scope: Scope<'_>,
    evaluator: &mut Evaluator<'_>,
    types: &mut Types,
) -> Result<(), &'static str> {
    let name = ty.item.ident.to_string();
    if let Some((krate, _)) = types.declared.get(&name) {
        return if *krate == scope.krate { Ok(()) } else { Err("two crates have a constant's type of the same name") };
    }
    // A type that holds itself in a list finds itself declared.
    types.declared.insert(name.clone(), (scope.krate, String::new()));
    let mut text = String::new();
    write_doc(&mut text, "", &ty.item.attrs);
    match &ty.item.data {
        syn::Data::Struct(data) => {
            writeln!(text, "export interface {name} {{").unwrap();
            for (field, ty, attrs) in fields(ty, &data.fields, scope, evaluator, types)?.0 {
                write_doc(&mut text, "  ", attrs);
                writeln!(text, "  readonly {field}: {ty};").unwrap();
            }
            writeln!(text, "}}").unwrap();
        }
        syn::Data::Enum(data) => {
            write!(text, "export type {name} =").unwrap();
            for (attrs, case) in cases(ty, data, scope, evaluator, types)? {
                writeln!(text).unwrap();
                write_doc(&mut text, "  ", attrs);
                write!(text, "  | {case}").unwrap();
            }
            writeln!(text, ";").unwrap();
        }
        syn::Data::Union(_) => return Err("a constant has no Rust union"),
    }
    types.declared.insert(name, (scope.krate, text));
    Ok(())
}

/// Each field's name (with `?` where the object may be without it), type and attributes, and whether one needs its type
/// written.
type Fields<'a> = (Vec<(String, String, &'a [syn::Attribute])>, bool);

fn fields<'a>(
    owner: &ConstantType,
    fields: &'a syn::Fields,
    scope: Scope<'_>,
    evaluator: &mut Evaluator<'_>,
    types: &mut Types,
) -> Result<Fields<'a>, &'static str> {
    let mut described = Vec::new();
    let mut annotate = false;
    for field in fields {
        let name = field.ident.as_ref().ok_or("its fields must have names")?.unraw().to_string();
        let mut name = rexc_decl::names::lower_camel(&name);
        let mut kind = kind(&field.ty).map_err(|_| "unsupported constant record field")?;
        if owner.named {
            if let Kind::Optional(inner) = kind {
                name.push('?');
                kind = *inner;
            }
        }
        let (ty, needed) = describe(&kind, scope, evaluator, types)?;
        described.push((name, ty, field.attrs.as_slice()));
        annotate |= needed;
    }
    Ok((described, annotate))
}

/// Each case's attributes and type: its name, or an object with the tag where a case of the enum has fields.
fn cases<'a>(
    ty: &ConstantType,
    data: &'a syn::DataEnum,
    scope: Scope<'_>,
    evaluator: &mut Evaluator<'_>,
    types: &mut Types,
) -> Result<Vec<(&'a [syn::Attribute], String)>, &'static str> {
    let tagged = has_fields(data);
    let mut described = Vec::new();
    for variant in &data.variants {
        let case = quoted(&lower_camel_ident(&variant.ident.unraw().to_string()), ConstantLanguage::TypeScript);
        if !tagged {
            described.push((variant.attrs.as_slice(), case));
            continue;
        }
        let mut parts = vec![format!("readonly {}: {case}", property(&ty.tag))];
        let mut payload = String::new();
        if let syn::Fields::Unnamed(fields) = &variant.fields {
            let field = fields.unnamed.first().ok_or("a case carries named fields or one record")?;
            let kind = kind(&field.ty).map_err(|_| "unsupported constant record field")?;
            payload = format!(" & {}", describe(&kind, scope, evaluator, types)?.0);
        } else {
            let (fields, _) = fields(ty, &variant.fields, scope, evaluator, types)?;
            parts.extend(fields.iter().map(|(name, ty, _)| format!("readonly {name}: {ty}")));
        }
        described.push((variant.attrs.as_slice(), format!("{{ {} }}{payload}", parts.join("; "))));
    }
    Ok(described)
}

/// The tag as a property's name: `#[rexc(tag)]` may be any text.
fn property(name: &str) -> String {
    let plain = !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'));
    if plain {
        name.to_string()
    } else {
        key(name)
    }
}

fn key(name: &str) -> String {
    quoted(name, ConstantLanguage::TypeScript)
}

fn write_doc(text: &mut String, indent: &str, attrs: &[syn::Attribute]) {
    let Some(doc) = doc_text(attrs) else { return };
    let doc = doc.replace("*/", "* /");
    if doc.lines().count() == 1 {
        writeln!(text, "{indent}/** {doc} */").unwrap();
        return;
    }
    writeln!(text, "{indent}/**").unwrap();
    for line in doc.lines() {
        writeln!(text, "{}", format!("{indent} * {line}").trim_end()).unwrap();
    }
    writeln!(text, "{indent} */").unwrap();
}
