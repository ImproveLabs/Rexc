//! The add-on's exports: one property per registered Rust module, plus `__rexcHost` (stats and the listener error
//! reporter). `loadRexcRustLibrary` in `rexc` installs the modules in `globalThis.expo.modules`, where the
//! generated `<Module>.gen.ts` reads them.
use super::call::{ok, reference, string, take_exception, type_of, undefined};
use super::functions::member_function;
use super::registry::seal;
use super::scope::Scope;
use super::table::define;
use napi_sys::{self as sys, napi_env, napi_value, ValueType};
use std::sync::OnceLock;

/// Build a Rexc add-on's exports from the registered modules. Register them first (`rexc::js::register`, as a link
/// crate's `start` does). Call from `napi_register_module_v1`:
///
/// ```ignore
/// #[no_mangle]
/// pub unsafe extern "C" fn napi_register_module_v1(env: rexc::js::node::napi_env, exports: rexc::js::node::napi_value)
///     -> rexc::js::node::napi_value {
///     start();
///     rexc::js::node::export(env, exports)
/// }
/// ```
///
/// # Safety
/// Call on the JavaScript thread of `env`, with the exports object Node-API passed in.
pub unsafe fn export(env: napi_env, exports: napi_value) -> napi_value {
    static SYMBOLS: OnceLock<()> = OnceLock::new();
    // Node-API's functions live in the host process (bun or node). Keep the handle for the life of the process.
    SYMBOLS.get_or_init(|| std::mem::forget(sys::setup()));
    let Some(scope) = Scope::attach(env) else {
        super::call::throw(env, "ERR_REXC_NO_HOST", "could not attach Rexc to this environment");
        return std::ptr::null_mut();
    };
    for module in seal() {
        let Some(object) = scope.module(module) else {
            super::call::throw(env, "ERR_REXC_JS", &format!("could not create Rust module '{}'", module.name()));
            return std::ptr::null_mut();
        };
        if !define(env, exports, string(env, module.name()), object) {
            return std::ptr::null_mut();
        }
    }
    let mut host = std::ptr::null_mut();
    if !ok(sys::napi_create_object(env, &mut host)) {
        return std::ptr::null_mut();
    }
    let functions = [("stats", stats as Callback), ("onListenerError", on_listener_error as Callback)];
    for (name, callback) in functions {
        let Some(function) = member_function(env, name, 0, Some(callback), std::ptr::null_mut()) else {
            return std::ptr::null_mut();
        };
        define(env, host, string(env, name), function);
    }
    let directs = super::registry::direct_members();
    if !directs.is_empty() {
        let mut by_module = std::ptr::null_mut();
        if ok(sys::napi_create_object(env, &mut by_module)) {
            let mut groups: std::collections::HashMap<&'static str, Vec<super::registry::DirectMember>> =
                std::collections::HashMap::new();
            for dm in directs {
                groups.entry(dm.module).or_default().push(dm);
            }
            for (module_name, entries) in groups {
                let mut arr = std::ptr::null_mut();
                if !ok(sys::napi_create_array_with_length(env, entries.len(), &mut arr)) {
                    continue;
                }
                for (idx, dm) in entries.iter().enumerate() {
                    let mut obj = std::ptr::null_mut();
                    if !ok(sys::napi_create_object(env, &mut obj)) {
                        continue;
                    }
                    let mut ptr_val = std::ptr::null_mut();
                    sys::napi_create_bigint_uint64(env, dm.ptr as u64, &mut ptr_val);
                    let mut args_arr = std::ptr::null_mut();
                    sys::napi_create_array_with_length(env, dm.args.len(), &mut args_arr);
                    for (ai, arg_ty) in dm.args.iter().enumerate() {
                        sys::napi_set_element(env, args_arr, ai as u32, string(env, arg_ty));
                    }
                    define(env, obj, string(env, "name"), string(env, dm.name));
                    define(env, obj, string(env, "entry"), ptr_val);
                    define(env, obj, string(env, "args"), args_arr);
                    define(env, obj, string(env, "ret"), string(env, dm.ret));
                    sys::napi_set_element(env, arr, idx as u32, obj);
                }
                define(env, by_module, string(env, module_name), arr);
            }
            define(env, host, string(env, "directMembers"), by_module);
        }
    }
    define(env, exports, string(env, "__rexcHost"), host);
    exports
}

type Callback = unsafe extern "C" fn(napi_env, sys::napi_callback_info) -> napi_value;

fn number(env: napi_env, value: f64) -> napi_value {
    let mut result = std::ptr::null_mut();
    unsafe { sys::napi_create_double(env, value, &mut result) };
    result
}

/// `{ pending, listeners, objects, reports }`: what the scope holds, for tests.
unsafe extern "C" fn stats(env: napi_env, _: sys::napi_callback_info) -> napi_value {
    let mut result = std::ptr::null_mut();
    sys::napi_create_object(env, &mut result);
    if let Some(scope) = Scope::get(env) {
        let values = [
            ("pending", scope.promises.borrow().len() as f64),
            ("listeners", scope.listeners.borrow().len() as f64),
            ("objects", scope.wrappers.borrow().len() as f64),
            ("reports", scope.reports.get() as f64),
        ];
        for (name, value) in values {
            define(env, result, string(env, name), number(env, value));
        }
    }
    result
}

/// `onListenerError(fn | undefined)`: receive exceptions thrown by listeners Rust calls. Without one they are uncaught.
unsafe extern "C" fn on_listener_error(env: napi_env, info: sys::napi_callback_info) -> napi_value {
    let mut argument = [std::ptr::null_mut(); 1];
    let mut count = 1;
    sys::napi_get_cb_info(env, info, &mut count, argument.as_mut_ptr(), std::ptr::null_mut(), std::ptr::null_mut());
    let Some(scope) = Scope::get(env) else { return undefined(env) };
    if let Some(previous) = scope.reporter.take() {
        scope.release(previous);
    }
    if count > 0 && type_of(env, argument[0]) == Some(ValueType::napi_function) {
        scope.reporter.set(reference(env, argument[0], 1));
    }
    take_exception(env);
    undefined(env)
}
