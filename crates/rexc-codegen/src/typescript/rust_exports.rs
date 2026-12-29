use std::collections::BTreeSet;
use std::fmt::Write;

use rexc_decl::names::{lower_camel, raw_value, upper_camel};
use rexc_decl::{tagged_case_fields, RustFunction, RustModuleDecl, RustType, Shape, TypeRef, UnionCase};

use super::module_files::{doc, i64_shape, parameter_name, shape, ts_type, I64_NOTE};
use crate::project::RustExports;
use crate::spec::Crate;
use crate::RustTypes;

pub(crate) fn input_namespace(krate: &Crate<'_>, carried: &BTreeSet<String>) -> String {
    let mut name = "RexcInputs".to_string();
    while carried.contains(&name) || krate.find(&name).is_some() {
        name.push('_');
    }
    name
}

pub(crate) fn module_file(
    krate: &Crate<'_>,
    module: &RustModuleDecl,
    exports: &RustExports<'_>,
    inputs: &str,
) -> String {
    let name = parameter_name(&module.name);
    let mut used = BTreeSet::new();
    let mut body = String::new();
    let mut codes = String::new();

    body.push_str(&doc("", module.doc.as_deref(), &[]));
    writeln!(body, "export type {name}Module = {{").unwrap();
    for function in &module.functions {
        let mut notes = Vec::new();
        for parameter in &function.parameters {
            if let Some(doc) = &parameter.doc {
                notes.push(format!("@param {} - {doc}", parameter_name(&parameter.js_name)));
            }
        }
        let has_i64 = |ty: &TypeRef| ty.any(&|t| matches!(t, TypeRef::Scalar("i64")));
        if function.parameters.iter().any(|p| has_i64(&p.ty)) || has_i64(&function.returns) {
            notes.push(I64_NOTE.to_string());
        }
        if let Some(errors) = exports.errors(&module.name, &function.name) {
            let alias = format!("{name}{}ErrorCode", upper_camel(&function.js_name));
            let values = errors.variants.iter().map(|variant| literal(&variant.code)).collect::<Vec<_>>();
            let union = if values.is_empty() { "never".to_string() } else { values.join(" | ") };
            writeln!(codes, "export type {alias} = {union};").unwrap();
            if errors.variants.iter().any(|variant| !variant.fields.is_empty()) {
                let error = format!("{name}{}Error", upper_camel(&function.js_name));
                error_union(&mut codes, &error, errors, &mut used);
                notes.push(format!("@throws {{{error}}}"));
            } else {
                notes.push(format!("@throws An Error with a `{alias}` code."));
            }
        }
        body.push_str(&doc("  ", function.doc.as_deref(), &notes));
        writeln!(body, "  {};", method(function, &mut used, Some(inputs))).unwrap();
    }
    body.push_str("};\n\n");
    if !codes.is_empty() {
        body.push_str(&codes);
        body.push('\n');
    }

    let registry = literal(&module.js_name);
    let fingerprint = format!("{:016x}", exports.fingerprint(&module.name));
    let members = module.functions.iter().map(|f| literal(&f.js_name)).collect::<Vec<_>>().join(", ");
    let objects = &exports.lifetimes.dependencies[&*module.name].1;
    let expectation =
        if objects.is_empty() { "" } else { " & { __rexcExpect?: (members: Record<string, string[]>) => void }" };
    body.push_str("/** The app's functions, looked up at the first use of one. They then replace the getters below. */\n");
    writeln!(body, "const load = (): {name}Module => {{").unwrap();
    writeln!(body, "  const native = (globalThis as {{ expo?: {{ modules?: Record<string, Record<string, unknown>{expectation}> }} }}).expo?.modules?.[{registry}];").unwrap();
    writeln!(body, "  const current = native?.__rexcFingerprint === \"{fingerprint}\";").unwrap();
    if !objects.is_empty() {
        let members: std::collections::BTreeMap<_, Vec<_>> = objects
            .iter()
            .map(|&name| (name, exports.lifetimes.objects[name].functions.iter().map(|f| &f.js_name).collect()))
            .collect();
        writeln!(body, "  if (!current) native?.__rexcExpect?.({});", serde_json::to_string(&members).unwrap()).unwrap();
    }
    writeln!(body, "  return Object.fromEntries([{members}].map((member) => {{").unwrap();
    body.push_str("    const entry = native && Object.prototype.hasOwnProperty.call(native, member) ? native[member] : undefined;\n");
    body.push_str("    const missing = () => {\n");
    writeln!(
        body,
        "      throw Object.assign(new Error({} + member + {}), {{ code: \"ERR_REXC_DRIFT\" }});",
        literal(&format!("Rust module {}.", module.js_name)),
        literal(" is missing from the installed app. Rebuild the app."),
    )
    .unwrap();
    body.push_str("    };\n");
    body.push_str("    const value = typeof entry !== \"function\" ? missing : current ? entry : entry.bind(native);\n");
    body.push_str("    // Without the module, the next use looks again: the app may not have installed it yet.\n");
    writeln!(
        body,
        "    if (native) Reflect.defineProperty({name}, member, {{ value, enumerable: true, writable: true }});"
    )
    .unwrap();
    writeln!(body, "    return [member, value];\n  }})) as unknown as {name}Module;\n}};\n").unwrap();
    writeln!(body, "export const {name}: {name}Module = {{").unwrap();
    for function in &module.functions {
        let member = property(&function.js_name);
        let access = if member == function.js_name { format!(".{member}") } else { format!("[{member}]") };
        writeln!(body, "  get {member}() {{ return load(){access}; }},").unwrap();
    }
    body.push_str("};\n");

    let mut out = format!("// {}\n", krate.module_header(&module.name));
    if !used.is_empty() {
        writeln!(out, "import type {{ {} }} from {:?};", used.into_iter().collect::<Vec<_>>().join(", "), krate.ts_import("types"))
            .unwrap();
    }
    out.push('\n');
    out.push_str(&body);
    out
}

pub(super) fn error_union(
    out: &mut String,
    name: &str,
    errors: &rexc_decl::ErrorCodesDecl,
    used: &mut BTreeSet<String>,
) {
    writeln!(out, "export type {name} =").unwrap();
    for (index, variant) in errors.variants.iter().enumerate() {
        let mut fields = vec![format!("readonly code: {}", literal(&variant.code))];
        let mut shadowed = Vec::new();
        for (name, ty) in &variant.fields {
            let mut names = Vec::new();
            ty.names(&mut names);
            used.extend(names);
            if name == "message" {
                continue;
            }
            let name = lower_camel(name);
            if matches!(name.as_str(), "name" | "stack" | "cause") {
                shadowed.push(literal(&name));
            }
            fields.push(format!("{}: {}", property(&name), shape(ty, true)));
        }
        let base = if shadowed.is_empty() { "Error".into() } else { format!("Omit<Error, {}>", shadowed.join(" | ")) };
        let end = if index + 1 == errors.variants.len() { ";" } else { "" };
        writeln!(out, "  | ({base} & {{ {} }}){end}", fields.join("; ")).unwrap();
    }
}

fn parameters(function: &RustFunction, used: &mut BTreeSet<String>, inputs: Option<&str>) -> String {
    let mut options = "options".to_string();
    let mut parameters = function
        .parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            let optional = if index >= function.min_arity() { "?" } else { "" };
            let ty = ts_type(&parameter.ty, used, inputs);
            format!("{}{optional}: {ty}", parameter_name(&parameter.js_name))
        })
        .collect::<Vec<_>>();
    if function.is_async {
        // Give the synthetic parameter the conventional name where the Rust names allow it.
        while function.parameters.iter().any(|p| parameter_name(&p.js_name) == options) {
            options.push('_');
        }
        parameters.push(format!("{options}?: {{ signal?: AbortSignal }}"));
    }
    parameters.join(", ")
}

fn method(function: &RustFunction, used: &mut BTreeSet<String>, inputs: Option<&str>) -> String {
    let result = ts_type(&function.returns, used, None);
    let name = property(&function.js_name);
    if function.is_getter {
        return format!("readonly {name}: {result}");
    }
    let result = if function.is_async { format!("Promise<{result}>") } else { result };
    format!("{name}({}): {result}", parameters(function, used, inputs))
}

pub(crate) fn lifetime_types(out: &mut String, exports: &RustExports<'_>, inputs: &str) {
    let mut ignored = BTreeSet::new();
    for (name, object) in &exports.lifetimes.objects {
        let mut errors_out = String::new();
        out.push('\n');
        out.push_str(&doc("", object.doc.as_deref(), &[]));
        writeln!(out, "export interface {name} extends Disposable {{").unwrap();
        for function in &object.functions {
            let notes = exports
                .errors(name, &function.name)
                .map(|errors| {
                    if errors.variants.iter().any(|variant| !variant.fields.is_empty()) {
                        let alias = format!("{name}{}Error", upper_camel(&function.js_name));
                        error_union(&mut errors_out, &alias, errors, &mut ignored);
                        return format!("@throws {{{alias}}}");
                    }
                    let codes = errors.variants.iter().map(|variant| literal(&variant.code)).collect::<Vec<_>>();
                    format!("@throws An Error with one of these codes: {}.", codes.join(", "))
                })
                .into_iter()
                .collect::<Vec<_>>();
            out.push_str(&doc("  ", function.doc.as_deref(), &notes));
            writeln!(out, "  {};", method(function, &mut ignored, Some(inputs))).unwrap();
        }
        out.push_str("  dispose(): void;\n}\n");
        out.push_str(&errors_out);
    }
    for (name, listener) in &exports.lifetimes.listeners {
        out.push('\n');
        out.push_str(&doc("", listener.doc.as_deref(), &[]));
        if let [function] = listener.functions.as_slice() {
            out.push_str(&doc("", function.doc.as_deref(), &[]));
            writeln!(out, "export type {name} = ({}) => void;", parameters(function, &mut ignored, None)).unwrap();
        } else {
            writeln!(out, "export interface {name} {{").unwrap();
            for function in &listener.functions {
                out.push_str(&doc("  ", function.doc.as_deref(), &[]));
                writeln!(out, "  {};", method(function, &mut ignored, None)).unwrap();
            }
            out.push_str("}\n");
        }
    }
}

pub(crate) fn input_types(
    out: &mut String,
    krate: &Crate<'_>,
    types: &RustTypes,
    inputs: &BTreeSet<String>,
    namespace: &str,
    exports: &RustExports<'_>,
) -> Result<(), String> {
    if inputs.is_empty() && exports.lifetimes.objects.is_empty() && exports.lifetimes.listeners.is_empty() {
        return Ok(());
    }
    let mut body = String::new();
    for name in exports.lifetimes.objects.keys().chain(exports.lifetimes.listeners.keys()) {
        writeln!(body, "export type {name} = import({:?}).{name};", krate.ts_import("types")).unwrap();
    }
    for ty in types.types.iter().filter(|ty| inputs.contains(ty.name())) {
        let name = ty.name();
        match ty {
            RustType::Record { fields, .. } => {
                writeln!(body, "export type {name} = {{").unwrap();
                for (field, ty) in fields {
                    let (optional, value) = field_type(ty, true, false);
                    writeln!(body, "  {}{optional}: {value};", property(&lower_camel(field))).unwrap();
                }
                body.push_str("};\n");
            }
            RustType::Enum { cases, .. } => {
                let values = cases.iter().map(|case| literal(&raw_value(case))).collect::<Vec<_>>();
                let union = if values.is_empty() { "never".to_string() } else { values.join(" | ") };
                writeln!(body, "export type {name} = {union};").unwrap();
            }
            RustType::Union { cases, .. } => tagged_union(&mut body, krate, types, name, cases, true)?,
        }
    }
    writeln!(out, "\nexport declare namespace {namespace} {{").unwrap();
    for line in body.lines() {
        writeln!(out, "  {line}").unwrap();
    }
    out.push_str("}\n");
    Ok(())
}

pub(crate) fn tagged_union(
    out: &mut String,
    krate: &Crate<'_>,
    types: &RustTypes,
    name: &str,
    cases: &[UnionCase],
    input: bool,
) -> Result<(), String> {
    if !input {
        out.push_str(&doc("", types.doc(name), &[]));
    }
    if cases.is_empty() {
        writeln!(out, "export type {name} = never;").unwrap();
        return Ok(());
    }
    let tag = krate.union_tag(name).expect("every scanned union has a tag");
    writeln!(out, "export type {name} =").unwrap();
    for (index, case) in cases.iter().enumerate() {
        let owner = format!("{name}::{}", case.name);
        let find = |n: &str| krate.find(n);
        let fields = tagged_case_fields(name, case, tag, &find).map_err(|e| e.in_file(krate.type_source(name)))?;
        let end = if index + 1 == cases.len() { ";" } else { "" };
        if !input {
            out.push_str(&doc("  ", types.doc(&owner), &[]));
        }
        let discriminant = format!("{}: {}", property(&tag.name), literal(&raw_value(&case.name)));
        if fields.is_empty() {
            writeln!(out, "  | {{ {discriminant} }}{end}").unwrap();
            continue;
        }
        writeln!(out, "  | {{\n      {discriminant};").unwrap();
        for (field, ty) in fields {
            if !input {
                let notes = if i64_shape(ty) { vec![I64_NOTE.to_string()] } else { vec![] };
                let field_owner = match case.values.as_slice() {
                    [(_, Shape::Named(record))] if case.style == rexc_decl::CaseStyle::Tuple => record.as_str(),
                    _ => &owner,
                };
                out.push_str(&doc("      ", types.doc(&format!("{field_owner}.{field}")), &notes));
            }
            let (optional, value) = field_type(ty, input, true);
            writeln!(out, "      {}{optional}: {value};", property(&lower_camel(field))).unwrap();
        }
        writeln!(out, "    }}{end}").unwrap();
    }
    Ok(())
}

fn field_type(ty: &Shape, input: bool, in_union: bool) -> (&'static str, String) {
    let value = shape(ty, in_union);
    if input && matches!(ty, Shape::Optional(_) | Shape::JsOption(_)) {
        ("?", format!("{value} | undefined"))
    } else {
        ("", value)
    }
}

pub(crate) fn property(name: &str) -> String {
    if !name.is_empty()
        && name
            .chars()
            .enumerate()
            .all(|(i, c)| c == '$' || c == '_' || c.is_ascii_alphabetic() || i > 0 && c.is_ascii_digit())
    {
        name.to_string()
    } else {
        literal(name)
    }
}

pub(crate) fn literal(text: &str) -> String {
    serde_json::to_string(text).expect("a string serializes")
}
