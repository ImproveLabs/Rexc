//! Plain JavaScript value snippets for generated `.gen.web.ts` (no TypeScript codec).

use super::module_files::ts_type;
use crate::spec::Crate;
use rexc_decl::TypeRef;
use std::collections::BTreeSet;

/// Unsupported signatures must fail before retaining closures or building an argument list.
pub fn unsupported(krate: &Crate<'_>, ty: &TypeRef, name: &str) -> Option<String> {
    ty.any(&|t| match t {
        TypeRef::Named(n) => krate.is_listener(n),
        TypeRef::Activity | TypeRef::SharedRef | TypeRef::Closure { is_async: true, .. } => true,
        _ => false,
    }).then(|| format!(
        r#"throw Object.assign(new Error("{name} is not supported on web"), {{ code: "ERR_REXC_UNSUPPORTED_PLATFORM" }});"#
    ))
}

pub fn closure_bind(krate: &Crate<'_>, ty: &TypeRef, var: &str, temp: &str) -> Result<String, String> {
    let retain = encode_type(krate, ty, var)?;
    Ok(format!("const {temp} = {retain};"))
}

/// Use the public output types, since RexcInputs permits omitted optional fields.
pub fn decode_output(krate: &Crate<'_>, ty: &TypeRef, used: &mut BTreeSet<String>) -> Result<String, String> {
    Ok(match ty {
        TypeRef::Named(name) if super::web_handles::has_handles(krate, name) => format!("decode{name}(__out)"),
        TypeRef::Optional(inner) if contains_object(krate, inner) => {
            format!("(__out == null ? null : {})", decode_output(krate, inner, used)?)
        }
        TypeRef::List(inner) if contains_object(krate, inner) => {
            format!("(__out as unknown[]).map((__out) => {})", decode_output(krate, inner, used)?)
        }
        TypeRef::Map(inner) if contains_object(krate, inner) => {
            let value = decode_output(krate, inner, used)?;
            format!("Object.fromEntries(Object.entries(__out as Record<string, unknown>).map(([key, __out]) => [key, {value}]))")
        }
        TypeRef::JsOption(inner) if contains_object(krate, inner) => {
            format!("(__out === undefined ? undefined : __out === null ? null : {})", decode_output(krate, inner, used)?)
        }
        TypeRef::OrderedMap(inner) if contains_object(krate, inner) => {
            let value = decode_output(krate, inner, used)?;
            format!("Object.fromEntries(Object.entries(__out as Record<string, unknown>).map(([key, __out]) => [key, {value}]))")
        }
        TypeRef::Unit => "undefined".to_string(),
        TypeRef::Buffer => "(__out as Uint8Array)".to_string(),
        TypeRef::Activity | TypeRef::SharedRef => {
            r#"(() => { throw Object.assign(new Error("unsupported on web"), { code: "ERR_REXC_UNSUPPORTED_PLATFORM" }); })()"#.to_string()
        }
        _ => format!("(__out as {})", ts_type(ty, used, None)),
    })
}

pub(super) fn contains_object(krate: &Crate<'_>, ty: &TypeRef) -> bool {
    ty.any(&|t| matches!(t, TypeRef::Named(name) if super::web_handles::has_handles(krate, name)))
}

pub fn encode_type(krate: &Crate<'_>, ty: &TypeRef, var: &str) -> Result<String, String> {
    if let Some(error) = unsupported(krate, ty, var) {
        return Err(error);
    }
    match ty {
        TypeRef::Closure { parameters, .. } => {
            // The host passes a single value for arity one and a packed array otherwise.
            let callback = match parameters.len() {
                0 => format!("() => {var}()"),
                1 => format!("(__arg) => {var}(__arg as Parameters<typeof {var}>[0])"),
                _ => format!("(__args) => {var}(...(__args as Parameters<typeof {var}>))"),
            };
            Ok(format!("rexcWebRetainClosure({callback})"))
        }
        TypeRef::Named(name) if super::web_handles::has_handles(krate, name) => Ok(format!("encode{name}({var})")),
        TypeRef::Optional(inner) if contains_object(krate, inner) => {
            Ok(format!("({var} == null ? null : {})", encode_type(krate, inner, var)?))
        }
        TypeRef::List(inner) if contains_object(krate, inner) => {
            Ok(format!("rexcWebEncode.list({var}, (item) => {})", encode_type(krate, inner, "item")?))
        }
        TypeRef::Map(inner) if contains_object(krate, inner) => {
            let value = encode_type(krate, inner, "item")?;
            Ok(format!("rexcWebEncode.map({var}, (item) => {value})"))
        }
        TypeRef::JsOption(inner) if contains_object(krate, inner) => {
            Ok(format!("({var} === undefined ? undefined : {var} === null ? null : {})", encode_type(krate, inner, var)?))
        }
        TypeRef::OrderedMap(inner) if contains_object(krate, inner) => {
            let value = encode_type(krate, inner, "item")?;
            Ok(format!("rexcWebEncode.map({var}, (item) => {value})"))
        }
        TypeRef::Unit => Ok(String::new()),
        _ => Ok(var.to_string()),
    }
}
