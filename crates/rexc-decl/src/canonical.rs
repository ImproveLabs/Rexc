//! The canonical text and fingerprint of a member (REXC.md 10.3, DESIGN.md "The manifest"): scalars by width,
//! `string`, `bytes`, `T?`, `[T]`, `{string:T}`, records `Name{field:T,...}` with their layout inlined, enums
//! `Name{raw|raw}`, unions `Name(Case:T|Case:tag)`, closures `fn(A,B)->R` (`async fn`), `ref`, `buffer`,
//! `activity`, a member `(A,B)->R` (`async (A)->R`), and a type inside itself by name only. `rexc::Wire` writes the
//! same text from the compiled types; the generator writes it from the declarations, and the two must agree.

use crate::module::{Member, MemberKind, TypeRef};
use crate::names::raw_value;
use crate::types::{CaseStyle, RustType, Shape};

/// The declared types a text may name, found by name.
pub type Find<'a> = &'a dyn Fn(&str) -> Option<&'a RustType>;

/// The canonical text of a type.
pub fn type_text(ty: &TypeRef, find: Find<'_>) -> String {
    let mut out = String::new();
    write(&mut out, ty, find, &mut Vec::new());
    out
}

/// The canonical text of a function or accessor: `(A,B)->R`, `async (A)->R`.
pub fn function_text(parameters: &[&TypeRef], returns: &TypeRef, is_async: bool, find: Find<'_>) -> String {
    let mut out = String::from(if is_async { "async (" } else { "(" });
    for (index, p) in parameters.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write(&mut out, p, find, &mut Vec::new());
    }
    out.push_str(")->");
    write(&mut out, returns, find, &mut Vec::new());
    out
}

/// What a member binds as: one text for a function, an event or a property's getter; the setter's separately.
pub fn member_text(member: &Member, find: Find<'_>) -> String {
    match member.kind {
        MemberKind::Event { .. } => type_text(member.payload(), find),
        MemberKind::Property { .. } => function_text(&[], &member.returns, false, find),
        MemberKind::Function | MemberKind::Installed => {
            let parameters: Vec<&TypeRef> = member.parameters.iter().map(|p| &p.ty).collect();
            function_text(&parameters, &member.returns, member.is_async, find)
        }
    }
}

/// A settable property's setter: `(T)->()`.
pub fn setter_text(member: &Member, find: Find<'_>) -> String {
    function_text(&[&member.returns], &TypeRef::Unit, false, find)
}

/// The 64-bit FNV-1a of `text`, as 16 lowercase hexadecimal digits.
pub fn fingerprint(text: &str) -> String {
    format!("{:016x}", fingerprint_bits(text))
}

/// The numeric form of the fingerprint.
pub fn fingerprint_bits(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn write(out: &mut String, ty: &TypeRef, find: Find<'_>, open: &mut Vec<String>) {
    match ty {
        TypeRef::Scalar(name) => out.push_str(name),
        TypeRef::String => out.push_str("string"),
        TypeRef::Bytes => out.push_str("bytes"),
        TypeRef::Url => out.push_str("url"),
        TypeRef::Date => out.push_str("date"),
        TypeRef::Unit => out.push_str("()"),
        TypeRef::Buffer => out.push_str("buffer"),
        TypeRef::SharedRef => out.push_str("ref"),
        TypeRef::Activity => out.push_str("activity"),
        TypeRef::Optional(inner) => {
            write(out, inner, find, open);
            out.push('?');
        }
        TypeRef::List(inner) => {
            out.push('[');
            write(out, inner, find, open);
            out.push(']');
        }
        TypeRef::Map(inner) => {
            out.push_str("{string:");
            write(out, inner, find, open);
            out.push('}');
        }
        TypeRef::JsOption(inner) => {
            out.push_str("jsOption<");
            write(out, inner, find, open);
            out.push('>');
        }
        TypeRef::OrderedMap(inner) => {
            out.push_str("{ordered:");
            write(out, inner, find, open);
            out.push('}');
        }
        TypeRef::JsonValue => out.push_str("json"),
        TypeRef::Closure { parameters, result, is_async } => {
            out.push_str(if *is_async { "async fn(" } else { "fn(" });
            for (index, p) in parameters.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write(out, p, find, open);
            }
            out.push_str(")->");
            write(out, result, find, open);
        }
        TypeRef::Named(name) => named(out, name, find, open),
    }
}

fn named(out: &mut String, name: &str, find: Find<'_>, open: &mut Vec<String>) {
    out.push_str(name);
    if open.iter().any(|n| n == name) {
        return;
    }
    let Some(declared) = find(name) else { return };
    open.push(name.to_string());
    match declared {
        RustType::Record { fields, .. } => record_fields(out, fields, find, open),
        RustType::Enum { cases, .. } => {
            let raws: Vec<String> = cases.iter().map(|c| raw_value(c)).collect();
            out.push('{');
            out.push_str(&raws.join("|"));
            out.push('}');
        }
        RustType::Union { cases, .. } => {
            out.push('(');
            for (index, case) in cases.iter().enumerate() {
                if index > 0 {
                    out.push('|');
                }
                out.push_str(&case.name);
                out.push(':');
                match case.style {
                    CaseStyle::Unit => out.push_str("tag"),
                    CaseStyle::Tuple => shape(out, &case.values[0].1, find, open),
                    // A case with one named value crosses as that value, as a tuple case does.
                    CaseStyle::Named if case.values.len() == 1 => shape(out, &case.values[0].1, find, open),
                    // A case with two or more named values crosses as a record named after the case.
                    CaseStyle::Named => {
                        out.push_str(&case.name);
                        record_fields(out, &case.values, find, open);
                    }
                }
            }
            out.push(')');
        }
    }
    open.pop();
}

fn record_fields(out: &mut String, fields: &[(String, Shape)], find: Find<'_>, open: &mut Vec<String>) {
    out.push('{');
    for (index, (name, ty)) in fields.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(name);
        out.push(':');
        shape(out, ty, find, open);
    }
    out.push('}');
}

fn shape(out: &mut String, ty: &Shape, find: Find<'_>, open: &mut Vec<String>) {
    match ty {
        Shape::Scalar(name) => out.push_str(name),
        Shape::String => out.push_str("string"),
        Shape::Data => out.push_str("bytes"),
        Shape::Url => out.push_str("url"),
        Shape::Date => out.push_str("date"),
        Shape::Activity => out.push_str("activity"),
        Shape::Optional(inner) => {
            shape(out, inner, find, open);
            out.push('?');
        }
        Shape::Array(inner) => {
            out.push('[');
            shape(out, inner, find, open);
            out.push(']');
        }
        Shape::Dictionary(inner) => {
            out.push_str("{string:");
            shape(out, inner, find, open);
            out.push('}');
        }
        Shape::JsOption(inner) => {
            out.push_str("jsOption<");
            shape(out, inner, find, open);
            out.push('>');
        }
        Shape::OrderedMap(inner) => {
            out.push_str("{ordered:");
            shape(out, inner, find, open);
            out.push('}');
        }
        Shape::JsonValue => out.push_str("json"),
        Shape::Named(name) => named(out, name, find, open),
    }
}
