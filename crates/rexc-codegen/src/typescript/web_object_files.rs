//! `<Object>.gen.web.ts`: wasm handles and `Symbol.dispose` for `#[rexc::object]` types.

use super::web_rust_module_files::web_function;
use crate::project::RustExports;
use crate::spec::Crate;
use rexc_decl::RustModuleDecl;
use std::collections::BTreeSet;
use std::fmt::Write;

pub fn files(
    krate: &Crate<'_>,
    header: &str,
    objects: &[&RustModuleDecl],
    exports: &RustExports<'_>,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let mut out = std::collections::BTreeMap::new();
    let inputs = super::input_namespace(krate, &exports.reachable);
    for object in objects {
        out.insert(krate.ts_web_file(&object.name), object_file(krate, header, object, &inputs)?);
    }
    Ok(out)
}

fn object_file(krate: &Crate<'_>, header: &str, object: &RustModuleDecl, inputs: &str) -> Result<String, String> {
    let name = &object.name;
    let registry = encode_string(&object.js_name);
    let mut used = BTreeSet::new();
    let mut body = String::new();

    let has_async = object.functions.iter().any(|f| f.is_async);
    let async_import = if has_async { ", rexcWebInvokeAsync" } else { "" };
    writeln!(body, r#"import {{ rexcWebInvoke{async_import}, rexcWebObjectHandle, rexcWebOwnObject, rexcWebReleaseObject, type RexcWebHandle }} from "@improvelabs/rexc/web";"#)
        .unwrap();
    for dep in super::web_handles::objects(krate, object) {
        if dep != *name {
            writeln!(body, r#"import {{ encode{dep}, decode{dep} }} from "{}";"#, krate.web_wrapper(&dep)).unwrap();
        }
    }
    writeln!(body, "import type {{ {name} }} from {:?};\n", krate.ts_import("types")).unwrap();

    super::web_handles::helpers(krate, object, inputs, &mut used, &mut body)?;
    writeln!(body, "const REXC_HANDLE = Symbol(\"rexcHandle\");\nconst REXC_REGISTRY = {registry};\n").unwrap();

    writeln!(body, "export function encode{name}(value: {name}): number {{").unwrap();
    writeln!(
        body,
        "  return rexcWebObjectHandle({}, (value as {name} & {{ [REXC_HANDLE]?: RexcWebHandle }})?.[REXC_HANDLE]);\n}}\n",
        encode_string(name)
    )
    .unwrap();

    writeln!(body, "export function decode{name}(value: unknown): {name} {{").unwrap();
    writeln!(body, "  return bind{name}(value as number);\n}}\n").unwrap();

    writeln!(body, "export function bind{name}(value: number): {name} {{").unwrap();
    writeln!(body, "  const handle = rexcWebOwnObject(REXC_REGISTRY, value);").unwrap();
    writeln!(body, "  const dispose = () => rexcWebReleaseObject(REXC_REGISTRY, handle);").unwrap();
    writeln!(
        body,
        "  const call = (member: string, ...args: unknown[]) => rexcWebInvoke(REXC_REGISTRY, member, rexcWebObjectHandle({0}, handle), ...args);",
        encode_string(name)
    )
    .unwrap();

    if has_async {
        writeln!(body, "  const callAsync = (member: string, ...args: unknown[]) => rexcWebInvokeAsync(REXC_REGISTRY, member, rexcWebObjectHandle({}, handle), ...args);", encode_string(name)).unwrap();
    }

    writeln!(body, "  return {{").unwrap();
    for function in &object.functions {
        body.push_str(&web_function(krate, function, None, &mut used, inputs)?);
    }
    writeln!(body, "    dispose,").unwrap();
    writeln!(body, "    [Symbol.dispose]: dispose,").unwrap();
    writeln!(body, "    [REXC_HANDLE]: handle,").unwrap();
    writeln!(body, "  }} as {name} & {{ [REXC_HANDLE]: RexcWebHandle }};\n}}").unwrap();

    let mut out = format!("// {header}\n");
    used.remove(name);
    if !used.is_empty() {
        writeln!(out, "import type {{ {} }} from {:?};", used.into_iter().collect::<Vec<_>>().join(", "), krate.ts_import("types"))
            .unwrap();
        out.push('\n');
    }
    out.push_str(&body);
    Ok(out)
}

fn encode_string(value: &str) -> String {
    serde_json::to_string(value).unwrap()
}
