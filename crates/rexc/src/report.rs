//! Where Rexc reports a problem that no caller is told of: the console on the web, stderr elsewhere.

pub(crate) fn report(message: &str) {
    #[cfg(target_arch = "wasm32")]
    console_error(&format!("rexc: {message}"));
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("rexc: {message}");
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(message: &str);
}
