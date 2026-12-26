//! Unified wasm export for JavaScript calls into Rexc (platform or Rust modules).

use crate::web::interop::platform_invoke_js;
use crate::Result;

#[cfg(target_arch = "wasm32")]
use js_sys::Array;
#[cfg(target_arch = "wasm32")]
use std::panic::AssertUnwindSafe;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_invoke(
    module: &str,
    member: &str,
    args: JsValue,
) -> std::result::Result<JsValue, JsValue> {
    web_invoke(module, member, args).map_err(super::js_error::error_to_js)
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_resolve(module: &str, member: &str) -> u32 {
    #[cfg(feature = "js")]
    {
        return super::buffer_module::resolve_buffer_id(module, member);
    }
    #[cfg(not(feature = "js"))]
    {
        let _ = (module, member);
        u32::MAX
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_invoke_id(id: u32, args: JsValue) -> std::result::Result<JsValue, JsValue> {
    #[cfg(feature = "js")]
    {
        return super::buffer_module::invoke_buffer_id(id, args).map_err(super::js_error::error_to_js);
    }
    #[cfg(not(feature = "js"))]
    {
        let _ = (id, args);
        Err(super::js_error::error_to_js(crate::Error::new("ERR_REXC_NO_MODULE", "no Rust web modules enabled")))
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_invoke_async_id(id: u32, args: JsValue) -> js_sys::Promise {
    // A page built with `-Cpanic=unwind` asks for `UnwindSafe`. A panic rejects the promise and drops the future.
    wasm_bindgen_futures::future_to_promise(AssertUnwindSafe(async move {
        #[cfg(feature = "js")]
        {
            return super::buffer_module::invoke_buffer_id_async(id, args)
                .await
                .map_err(super::js_error::error_to_js);
        }
        #[cfg(not(feature = "js"))]
        {
            let _ = (id, args);
            Err(super::js_error::error_to_js(crate::Error::new("ERR_REXC_NO_MODULE", "no Rust web modules enabled")))
        }
    }))
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_invoke_id0(id: u32) -> std::result::Result<JsValue, JsValue> {
    rexc_web_invoke_id(id, Array::new().into())
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_invoke_id1(id: u32, a0: JsValue) -> std::result::Result<JsValue, JsValue> {
    let arr = Array::new_with_length(1);
    arr.set(0, a0);
    rexc_web_invoke_id(id, arr.into())
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_invoke_id2(id: u32, a0: JsValue, a1: JsValue) -> std::result::Result<JsValue, JsValue> {
    let arr = Array::new_with_length(2);
    arr.set(0, a0);
    arr.set(1, a1);
    rexc_web_invoke_id(id, arr.into())
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_invoke_id3(
    id: u32,
    a0: JsValue,
    a1: JsValue,
    a2: JsValue,
) -> std::result::Result<JsValue, JsValue> {
    let arr = Array::new_with_length(3);
    arr.set(0, a0);
    arr.set(1, a1);
    arr.set(2, a2);
    rexc_web_invoke_id(id, arr.into())
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_invoke_id4(
    id: u32,
    a0: JsValue,
    a1: JsValue,
    a2: JsValue,
    a3: JsValue,
) -> std::result::Result<JsValue, JsValue> {
    let arr = Array::new_with_length(4);
    arr.set(0, a0);
    arr.set(1, a1);
    arr.set(2, a2);
    arr.set(3, a3);
    rexc_web_invoke_id(id, arr.into())
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_invoke_async(module: &str, member: &str, args: JsValue) -> js_sys::Promise {
    let module = module.to_string();
    let member = member.to_string();
    let args = args.clone();
    // A page built with `-Cpanic=unwind` asks for `UnwindSafe`. A panic rejects the promise and drops the future.
    wasm_bindgen_futures::future_to_promise(AssertUnwindSafe(async move {
        match web_invoke_async(&module, &member, args).await {
            Ok(value) => Ok(value),
            Err(error) => Err(super::js_error::error_to_js(error)),
        }
    }))
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_retain_closure(callback: &js_sys::Function) -> u32 {
    super::interop::retain_js_closure(callback)
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_release_closure(id: u32) {
    super::interop::release_js_closure(id);
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_deliver_rust_event(module: &str, event: &str, payload: JsValue) {
    super::events::deliver_rust_event_js(module, event, &payload);
}

#[cfg(target_arch = "wasm32")]
pub fn web_invoke(module: &str, member: &str, args: JsValue) -> Result<JsValue> {
    #[cfg(feature = "js")]
    if crate::web::buffer_module::find_buffer_module(module).is_some() {
        return crate::web::buffer_module::invoke_buffer_module_js(module, member, args);
    }
    platform_invoke_js(module, member, &args)
}

#[cfg(target_arch = "wasm32")]
pub(crate) async fn web_invoke_async(module: &str, member: &str, args: JsValue) -> Result<JsValue> {
    web_invoke_async_with_closures(module, member, args, &[]).await
}

#[cfg(target_arch = "wasm32")]
pub(crate) async fn web_invoke_async_with_closures(
    module: &str,
    member: &str,
    args: JsValue,
    closure_args: &[u8],
) -> Result<JsValue> {
    #[cfg(feature = "js")]
    if let Some(descriptor) = super::buffer_module::find_buffer_module(module) {
        return descriptor.invoke_js_async(member, args).await;
    }
    let arr = Array::from(&args);
    let _guards = super::closures::PlatformClosureGuards::retain_from_args(&arr, closure_args)?;
    crate::web::interop::platform_invoke_async_js(module, member, args).await
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn web_invoke_async_inner(module: &str, member: &str, args: JsValue) -> js_sys::Promise {
    rexc_web_invoke_async(module, member, args)
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_call_rust_sync_closure(id: u32, args: JsValue) -> std::result::Result<JsValue, JsValue> {
    super::closures::call_rust_sync(id, args)
}

/// The host let go of a Rust closure's JavaScript function: nothing calls the closure again.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_release_rust_sync_closure(id: u32) {
    super::closures::unregister_rust_sync(id as u64);
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn rexc_web_rust_sync_closure_count() -> usize {
    super::closures::rust_sync_table_len()
}