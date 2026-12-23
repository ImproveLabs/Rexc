//! `<Module>.gen.web.ts`: the web implementation of a module's TypeScript API (calls wasm through `rexcWebBind`).

use super::module_files::{doc, parameter_name, ts_type, visible, I64_NOTE};
use super::web_calls::WebCalls;
use super::web_codec;
use crate::spec::Crate;
use rexc_decl::{Member, MemberKind, ModuleDecl, TypeRef};
use std::collections::BTreeSet;
use std::fmt::Write;

pub fn files(
    krate: &Crate<'_>,
    header: &str,
    modules: &[&ModuleDecl],
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let mut out = std::collections::BTreeMap::new();
    for module in modules {
        if module.audience == rexc_decl::Audience::Rs {
            continue;
        }
        if !visible(module).any(|m| m.on_web()) {
            continue;
        }
        out.insert(
            krate.ts_web_file(&module.name),
            module_file(krate, header, module)?,
        );
    }
    Ok(out)
}

fn web_ts_type(ty: &TypeRef, used: &mut BTreeSet<String>) -> String {
    match ty {
        TypeRef::Buffer => "Uint8Array".to_string(),
        _ => ts_type(ty, used, None),
    }
}

fn closure_temp(index: usize) -> String {
    format!("__rexc_c{index}")
}

fn wrap_closure_release(setup: &[String], body: &str, temps: &[String]) -> String {
    if temps.is_empty() {
        return body.to_string();
    }
    let setup = setup.join("\n    ");
    let finally = temps
        .iter()
        .map(|temp| format!("rexcWebReleaseClosure({temp});"))
        .collect::<Vec<_>>()
        .join("\n    ");
    format!("{setup}\n    try {{\n      {body}\n    }} finally {{\n      {finally}\n    }}")
}

fn function_decode_body(invoke: &str, decoded: &str, buffer_params: &[String]) -> String {
    if buffer_params.is_empty() {
        return format!("const __out = {invoke}; return {decoded};");
    }
    let mut body = format!("const __raw = {invoke} as [unknown, ...Uint8Array[]]; const __out = __raw[0];");
    for (index, name) in buffer_params.iter().enumerate() {
        let slot = index + 1;
        write!(&mut body, " {name}.set(__raw[{slot}]!.subarray(0, {name}.length));").unwrap();
    }
    write!(&mut body, " return {decoded};").unwrap();
    body
}

pub(crate) fn invoke_args(encode_parts: &[String], params: &[String]) -> String {
    if params.is_empty() {
        return String::new();
    }
  let mut args = Vec::new();
  for (param, encoded) in params.iter().zip(encode_parts.iter()) {
    if encoded.is_empty() {
      args.push(param.clone());
    } else {
      args.push(encoded.clone());
    }
  }
  if args.len() == 1 {
    args.pop().unwrap()
  } else {
    args.join(", ")
  }
}

fn module_file(krate: &Crate<'_>, header: &str, module: &ModuleDecl) -> Result<String, String> {
    let name = &module.name;
    let js_name = &module.js_name;
    let mut used = BTreeSet::new();
    let mut body = String::new();
    let registry = encode_string(js_name);

    let mut calls = WebCalls::new(js_name);

    body.push_str(&doc("", Some(&format!("Web runtime for `{name}` (wasm).")), &[]));
    if visible(module).any(|m| m.js_name == "name" && !matches!(m.kind, MemberKind::Event { .. })) {
        writeln!(body, "export const {name}: {name}Module = {{").unwrap();
    } else {
        writeln!(body, "export const {name}: {name}Module & {{ name: string }} = {{").unwrap();
        writeln!(body, "  name: {registry},").unwrap();
    }

    for member in visible(module) {
        if !member.on_web() {
            continue;
        }
        if member.is_async || matches!(member.kind, MemberKind::Event { .. } | MemberKind::Installed) {
            continue;
        }
        match member.kind {
            MemberKind::Function => {
                body.push_str(&doc("  ", member.doc.as_deref(), &web_notes(member)));
                let buffer_params: Vec<String> = member
                    .parameters
                    .iter()
                    .filter(|p| p.ty == TypeRef::Buffer)
                    .map(|p| parameter_name(&p.js_name))
                    .collect();
                let params: Vec<String> = member
                    .parameters
                    .iter()
                    .map(|p| format!("{}: {}", parameter_name(&p.js_name), web_ts_type(&p.ty, &mut used)))
                    .collect();
                if let Some(error) = member.parameters.iter().find_map(|p| web_codec::unsupported(krate, &p.ty, &p.js_name)) {
                    writeln!(body, "  {}({}) {{ {error} }},", member.js_name, params.join(", ")).unwrap();
                    continue;
                }
                let mut setup = Vec::new();
                let mut closure_temps = Vec::new();
                let mut encodes = Vec::new();
                for (index, p) in member.parameters.iter().enumerate() {
                    let name = parameter_name(&p.js_name);
                    if matches!(p.ty, TypeRef::Closure { is_async: false, .. }) {
                        let temp = closure_temp(index);
                        setup.push(web_codec::closure_bind(krate, &p.ty, &name, &temp)?);
                        closure_temps.push(temp.clone());
                        encodes.push(temp);
                    } else {
                        encodes.push(web_codec::encode_type(krate, &p.ty, &name)?);
                    }
                }
                let param_names: Vec<String> = member
                    .parameters
                    .iter()
                    .map(|p| parameter_name(&p.js_name))
                    .collect();
                let invoke_args = invoke_args(&encodes, &param_names);
                let decode = web_codec::decode_output(krate, &member.returns, &mut used)?;
                if member.returns == TypeRef::Unit {
                    let invoke = calls.call(&member.js_name, false, &invoke_args);
                    let inner = format!("{invoke};");
                    let body_block = wrap_closure_release(&setup, &inner, &closure_temps);
                    writeln!(
                        body,
                        "  {0}({1}) {{ {body_block} }},",
                        member.js_name,
                        params.join(", "),
                    )
                    .unwrap();
                } else {
                    let invoke = calls.call(&member.js_name, false, &invoke_args);
                    let inner = function_decode_body(&invoke, &decode, &buffer_params);
                    let body_block = wrap_closure_release(&setup, &inner, &closure_temps);
                    writeln!(
                        body,
                        "  {0}({1}) {{ {body_block} }},",
                        member.js_name,
                        params.join(", "),
                    )
                    .unwrap();
                }
            }
            MemberKind::Property { settable } => {
                body.push_str(&doc("  ", member.doc.as_deref(), &web_notes(member)));
                if let Some(error) = web_codec::unsupported(krate, &member.returns, "value") {
                    let ty = web_ts_type(&member.returns, &mut used);
                    writeln!(body, "  get {}(): {ty} {{ {error} }},", member.js_name).unwrap();
                    if settable {
                        writeln!(body, "  set {}(value: {ty}) {{ {error} }},", member.js_name).unwrap();
                    }
                    continue;
                }
                writeln!(body, "  get {0}() {{", member.js_name).unwrap();
                writeln!(
                    body,
                    "    const __out = {}; return {};",
                    calls.call(&member.js_name, false, "undefined"),
                    web_codec::decode_output(krate, &member.returns, &mut used)?,
                )
                .unwrap();
                writeln!(body, "  }},").unwrap();
                if settable {
                    let value = web_codec::encode_type(krate, &member.returns, "value")?;
                    let call = calls.call(&member.js_name, false, &value);
                    writeln!(body, "  set {}(value) {{ {call}; }},", member.js_name).unwrap();
                }
            }
            MemberKind::Event { .. } | MemberKind::Installed => {}
        }
    }

    let events: Vec<_> = visible(module).filter(|m| matches!(m.kind, MemberKind::Event { .. })).collect();
    if !events.is_empty() {
        body.push_str(&doc("  ", Some("Listens to one of the module's events (web)."), &[]));
        writeln!(
            body,
            "  addListener<E extends keyof {name}Events>(event: E, listener: {name}Events[E]) {{"
        )
        .unwrap();
        writeln!(
            body,
            "    return rexcWebAddModuleListener({registry}, event as string, (payload) => {{"
        )
        .unwrap();
        writeln!(body, "      switch (event) {{").unwrap();
        for event in &events {
            // Narrow the listener along with its key. TypeScript cannot correlate
            // a generic indexed access with the discriminant in a switch.
            let key = encode_string(&event.js_name);
            let payload = match event.payload() {
                TypeRef::Unit => String::new(),
                ty => format!("payload as {}", web_ts_type(ty, &mut used)),
            };
            writeln!(body, "        case {key}: (listener as {name}Events[{key}])({payload}); break;").unwrap();
        }
        writeln!(body, "      }}").unwrap();
        writeln!(body, "    }});").unwrap();
        writeln!(body, "  }},").unwrap();
    }

    for member in visible(module).filter(|m| m.is_async && m.on_web()) {
        if matches!(member.kind, MemberKind::Event { .. }) {
            continue;
        }
        match member.kind {
            MemberKind::Function => {
                body.push_str(&doc("  ", member.doc.as_deref(), &web_notes(member)));
                let params: Vec<String> = member
                    .parameters
                    .iter()
                    .map(|p| format!("{}: {}", parameter_name(&p.js_name), ts_type(&p.ty, &mut used, None)))
                    .collect();
                if let Some(error) = member.parameters.iter().find_map(|p| web_codec::unsupported(krate, &p.ty, &p.js_name)) {
                    writeln!(body, "  async {}({}) {{ {error} }},", member.js_name, params.join(", ")).unwrap();
                    continue;
                }
                let mut setup = Vec::new();
                let mut closure_temps = Vec::new();
                let mut encodes = Vec::new();
                for (index, p) in member.parameters.iter().enumerate() {
                    let name = parameter_name(&p.js_name);
                    if matches!(p.ty, TypeRef::Closure { is_async: false, .. }) {
                        let temp = closure_temp(index);
                        setup.push(web_codec::closure_bind(krate, &p.ty, &name, &temp)?);
                        closure_temps.push(temp.clone());
                        encodes.push(temp);
                    } else {
                        encodes.push(web_codec::encode_type(krate, &p.ty, &name)?);
                    }
                }
                let param_names: Vec<String> = member
                    .parameters
                    .iter()
                    .map(|p| parameter_name(&p.js_name))
                    .collect();
                let invoke_args = invoke_args(&encodes, &param_names);
                let decode = web_codec::decode_output(krate, &member.returns, &mut used)?;
                let invoke_call = calls.call(&member.js_name, true, &invoke_args);
                let inner = format!("const __out = await {invoke_call}; return {decode};");
                let body_block = wrap_closure_release(&setup, &inner, &closure_temps);
                writeln!(
                    body,
                    "  async {0}({1}) {{ {body_block} }},",
                    member.js_name,
                    params.join(", "),
                )
                .unwrap();
            }
            _ => {}
        }
    }

    body.push_str("};\n");
    let mut runtime = calls.imports();
    runtime.extend(
        ["rexcWebAddModuleListener", "rexcWebRetainClosure", "rexcWebReleaseClosure"]
            .into_iter()
            .filter(|name| body.contains(name)),
    );
    let mut out = format!("// {header}\n");
    if !used.is_empty() {
        writeln!(out, "import type {{ {} }} from {:?};", used.into_iter().collect::<Vec<_>>().join(", "), krate.ts_import("types")).unwrap();
    }
    if !runtime.is_empty() {
        writeln!(out, "import {{ {} }} from \"@improvelabs/rexc/web\";", runtime.join(", ")).unwrap();
    }
    writeln!(out, "import type {{ {name}Events, {name}Module }} from {:?};\n", krate.ts_import(name)).unwrap();
    out.push_str(&calls.declarations());
    out.push_str(&body);
    Ok(out)
}

fn web_notes(member: &Member) -> Vec<String> {
    let mut notes = Vec::new();
    let i64 = |ty: &TypeRef| ty.any(&|t| matches!(t, TypeRef::Scalar("i64")));
    if member.parameters.iter().any(|p| i64(&p.ty)) || i64(&member.returns) {
        notes.push(I64_NOTE.to_string());
    }
    notes
}

fn encode_string(value: &str) -> String {
    serde_json::to_string(value).unwrap()
}