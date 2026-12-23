//! `<RustModule>.gen.web.ts`: wasm calls into pure-Rust modules (`REXC_WEB`).

use super::module_files::{doc, parameter_name, ts_type, I64_NOTE};
use super::web_calls::WebCalls;
use super::web_codec;
use crate::project::RustExports;
use crate::spec::Crate;
use rexc_decl::{RustFunction, RustModuleDecl, TypeRef};
use std::collections::BTreeSet;
use std::fmt::Write;

pub fn files(
    krate: &Crate<'_>,
    header: &str,
    modules: &[&RustModuleDecl],
    _exports: &RustExports<'_>,
    inputs: &str,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let mut out = std::collections::BTreeMap::new();
    for module in modules {
        out.insert(krate.ts_web_file(&module.name), module_file(krate, header, module, inputs)?);
    }
    Ok(out)
}

fn module_file(krate: &Crate<'_>, header: &str, module: &RustModuleDecl, inputs: &str) -> Result<String, String> {
    let name = parameter_name(&module.name);
    let mut used = BTreeSet::new();
    let mut body = String::new();
    let mut calls = WebCalls::new(&module.js_name);
    let mut imports = format!("import type {{ {name}Module }} from {:?};\n\n", krate.ts_import(&name));
    for object in super::web_handles::objects(krate, module) {
        writeln!(imports, "import {{ encode{object}, decode{object} }} from \"{}\";", krate.web_wrapper(&object))
            .unwrap();
    }

    super::web_handles::helpers(krate, module, inputs, &mut used, &mut body)?;
    body.push_str(&doc("", Some(&format!("Web runtime for Rust module `{name}` (wasm).")), &[]));
    writeln!(body, "export const {name}: {name}Module = {{").unwrap();

    for function in &module.functions {
        body.push_str(&web_function(krate, function, &mut calls, None, &mut used, inputs)?);
    }

    body.push_str("};\n");
    let mut out = format!("// {header}\n");
    if !used.is_empty() {
        writeln!(out, "import type {{ {} }} from {:?};", used.into_iter().collect::<Vec<_>>().join(", "), krate.ts_import("types"))
            .unwrap();
        out.push('\n');
    }
    if !calls.imports().is_empty() {
        writeln!(out, "import {{ {} }} from \"@improvelabs/rexc/web\";", calls.imports().join(", ")).unwrap();
    }
    out.push_str(&imports);
    out.push_str(&calls.declarations());
    out.push_str(&body);
    Ok(out)
}

/// One function of a module, or of an object: `receiver` is then the expression of its handle, its first argument.
pub(super) fn web_function(
    krate: &Crate<'_>,
    function: &RustFunction,
    calls: &mut WebCalls,
    receiver: Option<&str>,
    used: &mut BTreeSet<String>,
    inputs: &str,
) -> Result<String, String> {
    let mut notes = Vec::new();
    let has_i64 = |ty: &TypeRef| ty.any(&|t| matches!(t, TypeRef::Scalar("i64")));
    if function.parameters.iter().any(|p| has_i64(&p.ty)) || has_i64(&function.returns) {
        notes.push(I64_NOTE.to_string());
    }
    let mut out = String::new();
    let indent = if receiver.is_none() { "  " } else { "    " };
    let prefix = if function.is_async {
        "async "
    } else if function.is_getter {
        "get "
    } else {
        ""
    };
    out.push_str(&doc(indent, function.doc.as_deref(), &notes));
    let params: Vec<String> = function
        .parameters
        .iter()
        .enumerate()
        .map(|(index, p)| {
            let optional = if index >= function.min_arity() { "?" } else { "" };
            format!("{}{optional}: {}", parameter_name(&p.js_name), ts_type(&p.ty, used, Some(inputs)))
        })
        .collect();
    let signature = format!("{indent}{prefix}{}({})", function.js_name, params.join(", "));
    if let Some(error) = function.parameters.iter().find_map(|p| web_codec::unsupported(krate, &p.ty, &p.js_name)) {
        writeln!(out, "{signature} {{ {error} }},").unwrap();
        return Ok(out);
    }
    let mut arguments: Vec<String> = receiver.map(str::to_string).into_iter().collect();
    for p in &function.parameters {
        arguments.push(web_codec::encode_type(krate, &p.ty, &parameter_name(&p.js_name))?);
    }
    let call = calls.call(&function.js_name, function.is_async, &arguments.join(", "));
    let call = if function.is_async { format!("await {call}") } else { call };
    if function.returns == TypeRef::Unit {
        writeln!(out, "{signature} {{ {call}; }},").unwrap();
    } else {
        let decode = web_codec::decode_output(krate, &function.returns, used)?;
        writeln!(out, "{signature} {{ const __out = {call}; return {decode}; }},").unwrap();
    }
    Ok(out)
}

