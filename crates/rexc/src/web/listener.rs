//! A TypeScript listener object that Rust holds on the web (`#[rexc::listener]`). TypeScript retains one function that
//! dispatches `[method, args]` to the object; Rust calls it after the current JavaScript task, as a native host
//! delivers a listener's calls on the JavaScript thread after the Rust call returns.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsValue;

/// The listener's retained dispatch function, released when Rust drops the listener.
#[cfg(target_arch = "wasm32")]
pub struct WebListener {
    id: u32,
}

#[cfg(target_arch = "wasm32")]
impl WebListener {
    /// Holds the dispatch function TypeScript retained for the call (`rexcWebRetainClosure`).
    pub fn hold(value: &JsValue, name: &str) -> crate::Result<Self> {
        let id = super::js_wire::read_i32(value)
            .ok()
            .filter(|id| *id > 0)
            .ok_or_else(|| crate::Error::new("ERR_REXC_ARGUMENT", format!("expected a {name}")))?;
        super::interop::addref_js_closure(id as u32);
        Ok(WebListener { id: id as u32 })
    }

    /// Calls `method` with `args` (export values) once the current JavaScript task has finished. A failure to encode
    /// the arguments or a throwing listener is reported on the console, as a native host reports it.
    pub fn send(&self, method: &'static str, args: crate::Result<Vec<JsValue>>) {
        let args = match args {
            Ok(args) => args,
            Err(error) => return report(method, &error),
        };
        let packed = js_sys::Array::new();
        packed.push(&JsValue::from_str(method));
        packed.push(&args.into_iter().collect::<js_sys::Array>());
        let id = self.id;
        super::interop::addref_js_closure(id);
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(error) = super::interop::call_js_closure_sync(id as u64, packed.into()) {
                report(method, &error);
            }
            super::interop::release_js_closure(id);
        });
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for WebListener {
    fn drop(&mut self) {
        super::interop::release_js_closure(self.id);
    }
}

// wasm32 without threads: the id is only touched on the one JavaScript thread.
#[cfg(target_arch = "wasm32")]
unsafe impl Send for WebListener {}
#[cfg(target_arch = "wasm32")]
unsafe impl Sync for WebListener {}

#[cfg(target_arch = "wasm32")]
fn report(method: &str, error: &crate::Error) {
    web_console_error(&format!("listener {method} failed: {error}"));
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn web_console_error(message: &str);
}

/// A listener method's argument as the value TypeScript decodes: owned values, `&str`, `&[T]` and `&Record` alike.
#[cfg(target_arch = "wasm32")]
pub trait ListenerArg {
    fn listener_arg(&self) -> crate::Result<JsValue>;
}

#[cfg(target_arch = "wasm32")]
impl<T: super::JsArg> ListenerArg for T {
    fn listener_arg(&self) -> crate::Result<JsValue> {
        self.to_export()
    }
}

#[cfg(target_arch = "wasm32")]
impl ListenerArg for str {
    fn listener_arg(&self) -> crate::Result<JsValue> {
        Ok(super::js_wire::write_string(self))
    }
}

#[cfg(target_arch = "wasm32")]
impl<T: super::JsArg> ListenerArg for [T] {
    fn listener_arg(&self) -> crate::Result<JsValue> {
        T::export_list(self)
    }
}
