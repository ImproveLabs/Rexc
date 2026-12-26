//! Closure and callback handles shared between JavaScript and wasm.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

type BoxHandler = Box<dyn Fn(&wasm_bindgen::JsValue) + Send + Sync>;

type SharedHandler = Arc<dyn Fn(&wasm_bindgen::JsValue) + Send + Sync>;

fn handlers() -> &'static Mutex<HashMap<u64, SharedHandler>> {
    static STORE: OnceLock<Mutex<HashMap<u64, SharedHandler>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// What a Rust closure's JavaScript function calls: the `Err` is what the function throws. An async closure's returns a
/// Promise.
type RustSyncHandler = Arc<
    dyn Fn(wasm_bindgen::JsValue) -> std::result::Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue> + Send + Sync,
>;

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
    // As `unregister_listener`: what the closure captured may be the last owner of another closure.
    let removed = rust_sync_handlers().lock().expect("rust sync").remove(&id);
    drop(removed);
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
    rust_sync_handlers().lock().expect("rust sync").insert(id, handler);
    u32::try_from(id).unwrap_or(u32::MAX)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn call_rust_sync(
    id: u32,
    args: wasm_bindgen::JsValue,
) -> std::result::Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue> {
    let id = id as u64;
    let handler = {
        let store = rust_sync_handlers().lock().expect("rust sync");
        store.get(&id).cloned()
    };
    let Some(handler) = handler else {
        return Err(super::js_error::error_to_js(super::call::closure_dropped()));
    };
    handler(args)
}

#[cfg(target_arch = "wasm32")]
fn arguments(packed: wasm_bindgen::JsValue) -> js_sys::Array {
    use wasm_bindgen::JsCast;
    if packed.is_instance_of::<js_sys::Array>() {
        js_sys::Array::from(&packed)
    } else {
        js_sys::Array::of1(&packed)
    }
}

/// Registers a Rust closure's handler and its JavaScript function: `(js_id, rust_id)`, which the closure's
/// `Registration` releases. When the host lets go of the function's last reference, it unregisters the handler too:
/// that is what frees a detached closure.
#[cfg(target_arch = "wasm32")]
fn register_rust_closure(handler: RustSyncHandler, is_async: bool) -> (u64, u64) {
    #[wasm_bindgen::prelude::wasm_bindgen(inline_js = "
export function rexc_make_rust_callback(id, isAsync) {
  const call = (args) => RexcWebHost.rexc_web_call_rust_sync_closure(id, args);
  const callback = isAsync ? async (args) => call(args) : call;
  callback.rexcRelease = () => RexcWebHost.rexc_web_release_rust_sync_closure(id);
  return callback;
}")]
    extern "C" {
        fn rexc_make_rust_callback(id: u32, is_async: bool) -> js_sys::Function;
    }
    let rust_id = register_rust_sync(handler);
    let callback = rexc_make_rust_callback(rust_id, is_async);
    (super::interop::retain_js_closure(&callback) as u64, rust_id as u64)
}

/// A JavaScript function that calls `body`: its `Err` is what the function throws, as a Kotlin lambda or Swift
/// closure throws the error of a `Closure::try_new` body.
#[cfg(target_arch = "wasm32")]
pub(crate) fn rust_closure_new<A, R, F>(body: F) -> super::Closure<A, R>
where
    A: crate::closure::ClosureArgs,
    R: super::JsArg + 'static,
    F: for<'a> Fn(A::Given<'a>) -> crate::Result<R> + Send + Sync + 'static,
{
    let body: super::call::Body<A, R> = Arc::new(body);
    let handler_body = body.clone();
    let handler: RustSyncHandler = Arc::new(move |packed| {
        A::pull_js_with(&arguments(packed), |arguments| handler_body(arguments))
            .and_then(|result| result)
            .map(R::into_js)
            .map_err(super::js_error::error_to_js)
    });
    let (js_id, rust_id) = register_rust_closure(handler, false);
    super::Closure::from_js_and_rust_sync(js_id, rust_id, body)
}

/// As [`rust_closure_new`], for a function that returns a Promise. A call started before the closure is dropped holds
/// its future, so its Promise settles whatever happens to the closure.
#[cfg(target_arch = "wasm32")]
pub(crate) fn rust_async_closure_new<A, R, F>(body: F) -> super::AsyncClosure<A, R>
where
    A: crate::closure::EncodeArgsJs + crate::closure::DecodeArgsJs + 'static,
    R: super::JsArg + Send + 'static,
    F: Fn(A) -> crate::closure::BoxFuture<R> + Send + Sync + 'static,
{
    let body: Arc<dyn Fn(A) -> crate::closure::BoxFuture<R> + Send + Sync> = Arc::new(body);
    let handler_body = body.clone();
    let handler: RustSyncHandler = Arc::new(move |packed| {
        let arguments = A::pull_js(&arguments(packed)).map_err(super::js_error::error_to_js)?;
        let future = handler_body(arguments);
        // As for `rexc_web_invoke_async`: a panic rejects the promise and drops the future.
        let promise = wasm_bindgen_futures::future_to_promise(std::panic::AssertUnwindSafe(async move {
            future.await.map(R::into_js).map_err(super::js_error::error_to_js)
        }));
        Ok(promise.into())
    });
    let (js_id, rust_id) = register_rust_closure(handler, true);
    super::AsyncClosure::from_js_and_rust(js_id, rust_id, body)
}

/// Keeps closure argument slots alive across an async platform call (reference-count bump on the host).
#[cfg(target_arch = "wasm32")]
pub(crate) struct PlatformClosureGuards(Vec<u32>);

#[cfg(target_arch = "wasm32")]
impl PlatformClosureGuards {
    pub(crate) fn retain_from_args(arr: &js_sys::Array, indices: &[u8]) -> crate::Result<Self> {
        // Owns each id as it goes: an argument that cannot be read releases the ones before it.
        let mut guards = PlatformClosureGuards(Vec::new());
        for &index in indices {
            let value = arr.get(index as u32);
            let id = super::js_wire::read_i32(&value)? as u32;
            if id != 0 {
                super::interop::addref_js_closure(id);
                guards.0.push(id);
            }
        }
        Ok(guards)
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
