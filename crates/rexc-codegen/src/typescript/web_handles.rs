//! Adapt handles inside records and tagged unions. Named helpers also terminate
//! code generation for recursive types such as trees with lists of children.
use crate::spec::Crate;
use rexc_decl::{
    names::{lower_camel, raw_value},
    tagged_case_fields, RustModuleDecl, RustType, Shape,
};
use std::collections::BTreeSet;
use std::fmt::Write;

pub(super) fn has_handles(krate: &Crate<'_>, name: &str) -> bool {
    super::module_files::reachable_names(krate, vec![name.to_string()]).iter().any(|n| krate.is_object(n))
}

fn dependencies(krate: &Crate<'_>, module: &RustModuleDecl, encode: bool) -> BTreeSet<String> {
    let mut names = Vec::new();
    for function in &module.functions {
        if encode {
            for p in &function.parameters {
                super::type_names(&p.ty, &mut names);
            }
        } else {
            super::type_names(&function.returns, &mut names);
        }
    }
    super::module_files::reachable_names(krate, names)
}

pub(super) fn objects(krate: &Crate<'_>, module: &RustModuleDecl) -> BTreeSet<String> {
    let mut names = dependencies(krate, module, true);
    names.extend(dependencies(krate, module, false));
    names.retain(|name| krate.is_object(name));
    names
}

fn convert(krate: &Crate<'_>, op: &str, ty: &Shape, var: &str) -> Option<String> {
    match ty {
        Shape::Named(name) if has_handles(krate, name) => Some(format!("{op}{name}({var})")),
        Shape::Optional(t) => {
            let value = convert(krate, op, t, var)?;
            Some(format!("({var} == null ? null : {value})"))
        }
        Shape::Array(t) => {
            let value = convert(krate, op, t, "item")?;
            if op == "encode" {
                Some(format!("rexcWebEncode.list({var}, (item) => {value})"))
            } else {
                Some(format!("{var}.map((item) => {value})"))
            }
        }
        Shape::Dictionary(t) | Shape::OrderedMap(t) => {
            let value = convert(krate, op, t, "item")?;
            if op == "encode" {
                Some(format!("rexcWebEncode.map({var}, (item) => {value})"))
            } else {
                Some(format!("Object.fromEntries(Object.entries({var}).map(([key, item]) => [key, {value}]))"))
            }
        }
        Shape::JsOption(t) => {
            let value = convert(krate, op, t, var)?;
            Some(format!("({var} === undefined ? undefined : {var} === null ? null : {value})"))
        }
        _ => None,
    }
}

fn record(krate: &Crate<'_>, op: &str, fields: &[(String, Shape)]) -> String {
    let mut changes = String::new();
    for (field, ty) in fields {
        let key = lower_camel(field);
        if let Some(expr) = convert(krate, op, ty, &format!("value.{key}")) {
            write!(changes, ", {key}: {expr}").unwrap();
        }
    }
    if changes.is_empty() {
        "value".into()
    } else {
        format!("{{ ...value{changes} }}")
    }
}

pub(super) fn helpers(
    krate: &Crate<'_>,
    module: &RustModuleDecl,
    inputs: &str,
    used: &mut BTreeSet<String>,
    out: &mut String,
) -> Result<(), String> {
    let needs_encoder = module.functions.iter().flat_map(|f| &f.parameters).any(|p| {
        p.ty.any(&|t| match t {
            rexc_decl::TypeRef::Named(name) => !krate.is_object(name) && has_handles(krate, name),
            rexc_decl::TypeRef::Map(inner)
            | rexc_decl::TypeRef::OrderedMap(inner)
            | rexc_decl::TypeRef::JsOption(inner)
            | rexc_decl::TypeRef::List(inner) => {
                super::web_codec::contains_object(krate, inner)
            }
            _ => false,
        })
    });
    if needs_encoder {
        writeln!(out, r#"import {{ rexcWebEncode }} from "@improvelabs/rexc/web";"#).unwrap();
    }
    for op in ["encode", "decode"] {
        for name in dependencies(krate, module, op == "encode") {
            if krate.is_object(&name) || !has_handles(krate, &name) {
                continue;
            }
            if op == "encode" {
                used.insert(inputs.into());
                writeln!(out, "function encode{name}(input: {inputs}.{name}): unknown {{").unwrap();
                writeln!(out, r#"  return rexcWebEncode.record("{name}", input, (value) => {{"#).unwrap();
            } else {
                used.insert(name.clone());
                writeln!(out, "function decode{name}(raw: unknown): {name} {{").unwrap();
                writeln!(out, "  const value = raw as {name};").unwrap();
            }
            let indent = if op == "encode" { "    " } else { "  " };
            match krate.find(&name) {
                Some(RustType::Record { fields, .. }) => {
                    writeln!(out, "{indent}return {};", record(krate, op, fields)).unwrap();
                }
                Some(RustType::Union { cases, .. }) => {
                    let tag = krate.union_tag(&name).expect("every scanned union has a tag");
                    writeln!(out, "{indent}switch (value[{}]) {{", serde_json::json!(tag.name)).unwrap();
                    for case in cases {
                        let find = |n: &str| krate.find(n);
                        let fields = tagged_case_fields(&name, case, tag, &find)
                            .map_err(|e| e.in_file(krate.type_source(&name)))?;
                        writeln!(
                            out,
                            "{indent}  case {:?}: return {};",
                            raw_value(&case.name),
                            record(krate, op, fields)
                        )
                        .unwrap();
                    }
                    // Unrecognized tags reach the Rust decoder for its list of valid cases.
                    writeln!(out, "{indent}  default: return value;\n{indent}}}").unwrap();
                }
                _ => unreachable!("only records and unions contain objects"),
            }
            if op == "encode" {
                writeln!(out, "  }});").unwrap();
            }
            writeln!(out, "}}\n").unwrap();
        }
    }
    Ok(())
}
