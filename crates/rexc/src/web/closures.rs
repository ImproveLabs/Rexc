//! Closure and callback handles shared between JavaScript and wasm.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

type BoxHandler = Box<dyn Fn(&wasm_bindgen::JsValue) + Send + Sync>;

type SharedHandler = Arc<dyn Fn(&wasm_bindgen::JsValue) + Send + Sync>;

fn handlers() -> &'static Mutex<HashMap<u64, SharedHandler>> {
    static STORE: OnceLock<Mutex<HashMap<u64, SharedHandler>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

type RustSyncHandler = Arc<dyn Fn(wasm_bindgen::JsValue) -> wasm_bindgen::JsValue + Send + Sync>;

fn rust_sync_handlers() -> &'static Mutex<HashMap<u64, RustSyncHandler>> {
    static STORE: OnceLock<Mutex<HashMap<u64, RustSyncHandler>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_id() -> u64 {
    static NEXT: OnceLock<Mutex<u64>> = OnceLock::new();
    let mut next = NEXT.get_or_init(|| Mutex::new(0)).lock().expect("closure id");
    *next += 1;
    *next
}

pub fn register_listener(handler: BoxHandler) -> u64 {
    let id = next_id();
    handlers().lock().expect("handlers").insert(id, Arc::from(handler));
    id
}

pub fn unregister_listener(id: u64) {
    // Dropped once the lock is released: what the handler captured may unsubscribe others as it goes.
    let removed = handlers().lock().expect("handlers").remove(&id);
    drop(removed);
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn unregister_rust_sync(id: u64) {
    rust_sync_handlers().lock().expect("rust sync").remove(&id);
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn rust_sync_table_len() -> usize {
    rust_sync_handlers().lock().expect("rust sync").len()
}

pub(crate) fn dispatch_listener(id: u64, value: &wasm_bindgen::JsValue) {
    // The handler runs with the table unlocked, as it may subscribe, unsubscribe itself or emit another event.
    let handler = handlers().lock().expect("handlers").get(&id).cloned();
    if let Some(handler) = handler {
        handler(value);
    }
}

fn register_rust_sync(handler: RustSyncHandler) -> u32 {
    let id = next_id();
    rust_sync_handlers()
        .lock()
        .expect("rust sync")
        .insert(id, handler);
    u32::try_from(id).unwrap_or(u32::MAX)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn call_rust_sync(id: u32, args: wasm_bindgen::JsValue) -> wasm_bindgen::JsValue {
    let id = id as u64;
    let handler = {
        let store = rust_sync_handlers().lock().expect("rust sync");
        store.get(&id).cloned()
    };
    let Some(handler) = handler else {
        return super::js_error::error_to_js(crate::Error::new(
            "ERR_REXC_CLOSURE_DROPPED",
            "the Rust closure was dropped",
        ));
    };
    handler(args)
}

/// A JavaScript function that calls `body`: its `Err` is what the function throws, as a Kotlin lambda or Swift
/// closure throws the error of a `Closure::try_new` body.
#[cfg(target_arch = "wasm32")]
pub(crate) fn rust_closure_new<A, R, F>(body: F) -> super::Closure<A, R>
where
    A: crate::closure::EncodeArgsJs + crate::closure::DecodeArgsJs + 'static,
    R: super::JsArg + 'static,
    F: Fn(A) -> crate::Result<R> + Send + Sync + 'static,
{
    use wasm_bindgen::JsCast;
    let body: Arc<dyn Fn(A) -> crate::Result<R> + Send + Sync> = Arc::new(body);
    let handler_body = body.clone();
    let rust_id = {
        register_rust_sync(Arc::new(move |packed| {
            let array = if packed.is_instance_of::<js_sys::Array>() {
                js_sys::Array::from(&packed)
            } else {
                let array = js_sys::Array::new();
                array.push(&packed);
                array
            };
            match A::pull_js(&array) {
                Ok(arguments) => match handler_body(arguments) {
                    Ok(value) => R::into_js(value),
                    Err(error) => super::js_error::error_to_js(error),
                },
                Err(error) => super::js_error::error_to_js(error),
            }
        }))
    };
    #[wasm_bindgen::prelude::wasm_bindgen(inline_js = "export function rexc_make_rust_sync_callback(id) { return function(...args) { return RexcWebHost.rexc_web_call_rust_sync_closure(id, args[0]); }; }")]
    extern "C" {
        fn rexc_make_rust_sync_callback(id: u32) -> js_sys::Function;
    }
    let callback = rexc_make_rust_sync_callback(rust_id);
    let js_id = super::interop::retain_js_closure(&callback) as u64;
    super::Closure::from_js_and_rust_sync(js_id, rust_id as u64, body)
}

/// Keeps closure argument slots alive across an async platform call (reference-count bump on the host).
#[cfg(target_arch = "wasm32")]
pub(crate) struct PlatformClosureGuards(Vec<u32>);

#[cfg(target_arch = "wasm32")]
impl PlatformClosureGuards {
    pub(crate) fn retain_from_args(arr: &js_sys::Array, indices: &[u8]) -> crate::Result<Self> {
        let mut ids = Vec::new();
        for &index in indices {
            let value = arr.get(index as u32);
            let id = super::js_wire::read_i32(&value)? as u32;
            if id != 0 {
                super::interop::addref_js_closure(id);
                ids.push(id);
            }
        }
        Ok(PlatformClosureGuards(ids))
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for PlatformClosureGuards {
    fn drop(&mut self) {
        for id in self.0.drain(..) {
            super::interop::release_js_closure(id);
        }
    }
}