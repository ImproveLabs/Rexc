//! The TypeScript a crate's declarations give JavaScript (REXC.md 6.5): `<Module>.gen.ts` for each module JavaScript can
//! call, with the module's type, its event map and its registry name, and `types.gen.ts` with the records, enums and unions.
//! `rs` modules, members and events are left out, and so is a type JavaScript cannot carry (one that reaches a
//! union JavaScript cannot tell the cases of apart).

use super::rust_exports;
use crate::project::javascript_ambiguity_of;
use crate::project::RustExports;
use crate::rust_types::lower_camel_ident;
use crate::spec::Crate;
use crate::RustTypes;
use rexc_decl::names::lower_camel;
use rexc_decl::{Member, MemberKind, ModuleDecl, Only, RustType, Shape, TypeRef};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// Every TypeScript file of the crate, by its path under `typescript/`.
pub fn files(
    krate: &Crate<'_>,
    header: &str,
    types: &RustTypes,
    exports: &RustExports<'_>,
) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    let modules: Vec<&ModuleDecl> = krate
        .declarations
        .modules
        .iter()
        .filter(|m| m.audience != rexc_decl::Audience::Rs)
        .collect();
    for module in &modules {
        out.insert(krate.ts_file(&module.name), module_file(krate, &krate.header(module), module));
    }
    let mut carried = carried_types(krate, &modules, types);
    carried.extend(exports.reachable.iter().cloned());
    let inputs = rust_exports::input_namespace(krate, &carried);
    if !carried.is_empty() || !exports.lifetimes.objects.is_empty() || !exports.lifetimes.listeners.is_empty() {
        out.insert(krate.ts_file("types"), types_file(krate, header, types, &carried, exports, &inputs)?);
    }
    for module in &krate.declarations.rust_modules {
        let path = krate.ts_file(&module.name);
        if out.contains_key(&path) {
            return Err(crate::coded(
                rexc_decl::codes::OUTPUT_COLLISION,
                &path,
                format!("the Rust module `{}` would overwrite a TypeScript output", module.name),
                "rename the Rust module's type",
            ));
        }
        out.insert(path, rust_exports::module_file(krate, module, exports, &inputs));
    }
    Ok(out)
}

pub(crate) fn visible(module: &ModuleDecl) -> impl Iterator<Item = &Member> {
    module.members.iter().filter(|m| m.exported_to_javascript(module))
}

/// The types `types.gen.ts` declares: the crate's own that JavaScript can carry, and every type those and the modules'
/// members reach, a dependency's included (TypeScript's types are structural, so a copy is the same type).
fn carried_types(krate: &Crate<'_>, modules: &[&ModuleDecl], types: &RustTypes) -> BTreeSet<String> {
    let mut pending: Vec<String> = krate
        .declarations
        .types
        .iter()
        .map(|t| t.name().to_string())
        .filter(|name| javascript_ambiguity_of(types, name).is_none())
        .collect();
    for member in modules.iter().flat_map(|m| visible(m)) {
        member.parameters.iter().for_each(|p| type_names(&p.ty, &mut pending));
        type_names(&member.returns, &mut pending);
    }
    reachable_types(krate, pending)
}

pub(crate) fn reachable_types(krate: &Crate<'_>, pending: Vec<String>) -> BTreeSet<String> {
    reachable_names(krate, pending).into_iter().filter(|name| krate.find(name).is_some()).collect()
}

/// Follow record and union fields, retaining object names as leaves.
pub(super) fn reachable_names(krate: &Crate<'_>, mut pending: Vec<String>) -> BTreeSet<String> {
    let mut carried = BTreeSet::new();
    while let Some(name) = pending.pop() {
        let ty = krate.find(&name);
        if !carried.insert(name) {
            continue;
        }
        let Some(ty) = ty else { continue };
        match ty {
            RustType::Record { fields, .. } => fields.iter().for_each(|(_, s)| s.names(&mut pending)),
            RustType::Union { cases, .. } => {
                cases.iter().flat_map(|c| &c.values).for_each(|(_, s)| s.names(&mut pending))
            }
            RustType::Enum { .. } => {}
        }
    }
    carried
}

pub(crate) fn type_names(ty: &TypeRef, out: &mut Vec<String>) {
    match ty {
        TypeRef::Named(name) => out.push(name.clone()),
        TypeRef::Optional(inner)
        | TypeRef::List(inner)
        | TypeRef::Map(inner)
        | TypeRef::JsOption(inner)
        | TypeRef::OrderedMap(inner) => type_names(inner, out),
        TypeRef::Closure { parameters, result, .. } => {
            parameters.iter().for_each(|p| type_names(p, out));
            type_names(result, out);
        }
        _ => {}
    }
}

fn module_file(krate: &Crate<'_>, header: &str, module: &ModuleDecl) -> String {
    let name = &module.name;
    let mut used = BTreeSet::new();
    let mut body = String::new();

    let events: Vec<&Member> = visible(module).filter(|m| matches!(m.kind, MemberKind::Event { .. })).collect();
    body.push_str(&doc("", Some(&format!("The events of `{name}`, by name, for `addListener`.")), &[]));
    if events.is_empty() {
        writeln!(body, "export type {name}Events = Record<string, never>;\n").unwrap();
    } else {
        writeln!(body, "export type {name}Events = {{").unwrap();
        for event in &events {
            let payload = match event.payload() {
                TypeRef::Unit => String::new(),
                ty => format!("event: {}", ts(ty, &mut used)),
            };
            body.push_str(&doc("  ", event.doc.as_deref(), &notes(event)));
            writeln!(body, "  {}: ({payload}) => void;", event.js_name).unwrap();
        }
        body.push_str("};\n\n");
    }

    body.push_str(&doc("", module.doc.as_deref(), &[]));
    writeln!(body, "export type {name}Module = {{").unwrap();
    for member in visible(module) {
        let optional = if member.only.is_some() { "?" } else { "" };
        match member.kind {
            MemberKind::Event { .. } | MemberKind::Installed => continue,
            MemberKind::Property { settable } => {
                body.push_str(&doc("  ", member.doc.as_deref(), &notes(member)));
                let readonly = if settable { "" } else { "readonly " };
                writeln!(body, "  {readonly}{}{optional}: {};", member.js_name, ts(&member.returns, &mut used))
                    .unwrap();
            }
            MemberKind::Function => {
                body.push_str(&doc("  ", member.doc.as_deref(), &notes(member)));
                let parameters: Vec<String> = member
                    .parameters
                    .iter()
                    .map(|p| format!("{}: {}", parameter_name(&p.js_name), ts(&p.ty, &mut used)))
                    .collect();
                let result = ts(&member.returns, &mut used);
                let result = if member.is_async { format!("Promise<{result}>") } else { result };
                writeln!(body, "  {}{optional}({}): {result};", member.js_name, parameters.join(", ")).unwrap();
            }
        }
    }
    if !events.is_empty() {
        body.push_str(&doc("  ", Some(&format!("Listens to one of `{name}Events`, until `remove()`.")), &[]));
        writeln!(
            body,
            "  addListener<E extends keyof {name}Events>(event: E, listener: {name}Events[E]): {{ remove(): void }};"
        )
        .unwrap();
    }
    body.push_str("};\n\n");
    body.push_str(&doc(
        "",
        Some(&format!("JavaScript's name for `{name}`: `requireNativeModule<{name}Module>({name}.name)`.")),
        &[],
    ));
    writeln!(body, "export const {name} = {{ name: {:?} }} as const;", module.js_name).unwrap();

    let mut out = format!("// {header}\n");
    if !used.is_empty() {
        writeln!(out, "import type {{ {} }} from {:?};", used.into_iter().collect::<Vec<_>>().join(", "), krate.ts_import("types"))
            .unwrap();
    }
    out.push('\n');
    out.push_str(&body);
    out
}

/// What a member's TSDoc says besides its documentation: the platform it is on, and a lossy `i64`.
fn notes(member: &Member) -> Vec<String> {
    let mut notes = Vec::new();
    match member.only {
        Some(Only::Android) => notes.push("Android only: `undefined` on Apple.".to_string()),
        Some(Only::Apple) => notes.push("Apple only: `undefined` on Android.".to_string()),
        None => {}
    }
    let i64 = |ty: &TypeRef| ty.any(&|t| matches!(t, TypeRef::Scalar("i64")));
    if member.parameters.iter().any(|p| i64(&p.ty)) || i64(&member.returns) {
        notes.push(I64_NOTE.to_string());
    }
    notes
}

const UNION_NOTE: &str =
    "JavaScript passes a case as its value: a case with none is its name, a case of one value that\n\
                          value, a case of several an object of them.";

pub(crate) const I64_NOTE: &str = "An `i64` crosses as a JavaScript number: values past 2^53 lose precision.";

/// A TSDoc comment of `doc` and `notes`, or nothing when both are empty.
pub(crate) fn doc(indent: &str, doc: Option<&str>, notes: &[String]) -> String {
    let mut lines: Vec<&str> = doc.map(|d| d.lines().collect()).unwrap_or_default();
    if !lines.is_empty() && !notes.is_empty() {
        lines.push("");
    }
    lines.extend(notes.iter().flat_map(|n| n.lines()));
    match lines.as_slice() {
        [] => String::new(),
        [line] => format!("{indent}/** {} */\n", line.replace("*/", "*\\/")),
        lines => {
            let mut out = format!("{indent}/**\n");
            for line in lines {
                let line = line.replace("*/", "*\\/");
                if line.is_empty() {
                    writeln!(out, "{indent} *").unwrap();
                } else {
                    writeln!(out, "{indent} * {line}").unwrap();
                }
            }
            writeln!(out, "{indent} */").unwrap();
            out
        }
    }
}

/// A parameter's name, with `_` after a word JavaScript reserves.
pub(crate) fn parameter_name(name: &str) -> String {
    if rexc_decl::names::is_javascript_reserved(name) {
        format!("{name}_")
    } else {
        name.to_string()
    }
}

fn scalar(name: &str) -> &'static str {
    match name {
        "bool" => "boolean",
        "u64" => "bigint",
        _ => "number",
    }
}

/// A member's type in TypeScript, recording the declared types it names.
fn ts(ty: &TypeRef, used: &mut BTreeSet<String>) -> String {
    ts_type(ty, used, None)
}

pub(crate) fn ts_type(ty: &TypeRef, used: &mut BTreeSet<String>, inputs: Option<&str>) -> String {
    match ty {
        TypeRef::Scalar(name) => scalar(name).to_string(),
        TypeRef::String | TypeRef::Url => "string".to_string(),
        TypeRef::Bytes => "Uint8Array".to_string(),
        TypeRef::Date => "Date".to_string(),
        TypeRef::Unit => "void".to_string(),
        TypeRef::Activity => "number".to_string(),
        TypeRef::Buffer | TypeRef::SharedRef => "object".to_string(),
        TypeRef::Optional(inner) => format!("{} | null", ts_type(inner, used, inputs)),
        TypeRef::List(inner) => list(&ts_type(inner, used, inputs)),
        TypeRef::Map(inner) => format!("Record<string, {}>", ts_type(inner, used, inputs)),
        TypeRef::JsOption(inner) => format!("{} | null | undefined", ts_type(inner, used, inputs)),
        TypeRef::OrderedMap(inner) => format!("Record<string, {}>", ts_type(inner, used, inputs)),
        TypeRef::JsonValue => "(boolean | number | string | null | undefined | unknown[] | { [key: string]: unknown })".to_string(),
        TypeRef::Named(name) => {
            used.insert(inputs.unwrap_or(name).to_string());
            inputs.map_or_else(|| name.clone(), |namespace| format!("{namespace}.{name}"))
        }
        TypeRef::Closure { parameters, result, is_async } => {
            let parameters: Vec<String> =
                parameters.iter().enumerate().map(|(i, p)| format!("arg{i}: {}", ts_type(p, used, inputs))).collect();
            let result = ts_type(result, used, inputs);
            let result = if *is_async { format!("Promise<{result}>") } else { result };
            format!("({}) => {result}", parameters.join(", "))
        }
    }
}

fn list(element: &str) -> String {
    if element.contains(' ') {
        format!("({element})[]")
    } else {
        format!("{element}[]")
    }
}

/// A field's type in TypeScript.
pub(crate) fn shape(shape: &Shape, in_union: bool) -> String {
    match shape {
        Shape::Scalar(name) => scalar(name).to_string(),
        Shape::String | Shape::Url => "string".to_string(),
        Shape::Data => "Uint8Array".to_string(),
        Shape::Date => "Date".to_string(),
        Shape::Activity => "number".to_string(),
        Shape::Optional(inner) => format!("{} | null", self::shape(inner, in_union)),
        Shape::Array(inner) => list(&self::shape(inner, in_union)),
        // TypeScript permits recursion through a literal index signature, but not through a mapped type alias.
        Shape::Dictionary(inner) if in_union => format!("{{ [key: string]: {} }}", self::shape(inner, in_union)),
        Shape::Dictionary(inner) => format!("Record<string, {}>", self::shape(inner, in_union)),
        Shape::JsOption(inner) => format!("{} | null | undefined", self::shape(inner, in_union)),
        Shape::OrderedMap(inner) if in_union => format!("{{ [key: string]: {} }}", self::shape(inner, in_union)),
        Shape::OrderedMap(inner) => format!("Record<string, {}>", self::shape(inner, in_union)),
        Shape::JsonValue => "(boolean | number | string | null | undefined | unknown[] | { [key: string]: unknown })".to_string(),
        Shape::Named(name) => name.clone(),
    }
}

pub(crate) fn i64_shape(shape: &Shape) -> bool {
    match shape {
        Shape::Scalar("i64") => true,
        Shape::Optional(inner)
        | Shape::Array(inner)
        | Shape::Dictionary(inner)
        | Shape::JsOption(inner)
        | Shape::OrderedMap(inner) => i64_shape(inner),
        _ => false,
    }
}

#[cfg(test)]
mod scalar_tests {
    use super::{scalar, shape, ts_type};
    use rexc_decl::{Shape, TypeRef};
    use std::collections::BTreeSet;

    #[test]
    fn i64_maps_to_number_and_u64_to_bigint() {
        assert_eq!(scalar("i64"), "number");
        assert_eq!(scalar("u64"), "bigint");
        assert_eq!(scalar("i32"), "number");
        assert_eq!(shape(&Shape::Scalar("i64".into()), false), "number");
        assert_eq!(shape(&Shape::Scalar("u64".into()), false), "bigint");
        assert_eq!(ts_type(&TypeRef::Scalar("i64".into()), &mut BTreeSet::new(), None), "number");
        assert_eq!(ts_type(&TypeRef::Scalar("u64".into()), &mut BTreeSet::new(), None), "bigint");
    }
}

fn types_file(
    krate: &Crate<'_>,
    header: &str,
    types: &RustTypes,
    carried: &BTreeSet<String>,
    exports: &RustExports<'_>,
    inputs: &str,
) -> Result<String, String> {
    let mut out = format!("// {header}\n");
    if !exports.lifetimes.objects.is_empty() {
        out.push_str("/// <reference lib=\"esnext.disposable\" />\n");
    }
    for ty in types.types.iter().filter(|t| carried.contains(t.name())) {
        let name = ty.name();
        out.push('\n');
        match ty {
            RustType::Record { fields, .. } => {
                out.push_str(&doc("", types.doc(name), &[]));
                writeln!(out, "export type {name} = {{").unwrap();
                for (field, field_shape) in fields {
                    let notes = if i64_shape(field_shape) { vec![I64_NOTE.to_string()] } else { vec![] };
                    out.push_str(&doc("  ", types.doc(&format!("{name}.{field}")), &notes));
                    writeln!(out, "  {}: {};", lower_camel(field), shape(field_shape, false)).unwrap();
                }
                out.push_str("};\n");
            }
            RustType::Enum { cases, .. } => {
                out.push_str(&doc("", types.doc(name), &[]));
                if cases.is_empty() {
                    writeln!(out, "export type {name} = never;").unwrap();
                    continue;
                }
                writeln!(out, "export type {name} =").unwrap();
                for (index, case) in cases.iter().enumerate() {
                    out.push_str(&doc("  ", types.doc(&format!("{name}::{case}")), &[]));
                    let end = if index + 1 == cases.len() { ";" } else { "" };
                    writeln!(out, "  | {:?}{end}", lower_camel_ident(case)).unwrap();
                }
            }
            RustType::Union { cases, .. } => {
                if exports.reachable.contains(name) {
                    rust_exports::tagged_union(&mut out, krate, types, name, cases, false)?;
                    continue;
                }
                out.push_str(&doc("", types.doc(name), &[UNION_NOTE.to_string()]));
                if cases.is_empty() {
                    writeln!(out, "export type {name} = never;").unwrap();
                    continue;
                }
                writeln!(out, "export type {name} =").unwrap();
                for (index, case) in cases.iter().enumerate() {
                    out.push_str(&doc("  ", types.doc(&format!("{name}::{}", case.name)), &[]));
                    let value = match case.values.as_slice() {
                        [] => format!("{:?}", lower_camel_ident(&case.name)),
                        [(_, value)] => shape(value, true),
                        values => {
                            let fields: Vec<String> =
                                values.iter().map(|(f, s)| format!("{}: {}", lower_camel(f), shape(s, true))).collect();
                            format!("{{ {} }}", fields.join("; "))
                        }
                    };
                    let end = if index + 1 == cases.len() { ";" } else { "" };
                    writeln!(out, "  | {value}{end}").unwrap();
                }
            }
        }
    }
    rust_exports::lifetime_types(&mut out, exports, inputs);
    rust_exports::input_types(&mut out, krate, types, &exports.inputs, inputs, exports)?;
    Ok(out)
}
