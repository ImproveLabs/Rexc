//! WebAssembly backend: Rust in wasm calls a TypeScript platform half through wasm-bindgen imports.
mod buffer_module;
mod call;
mod closures;
mod events;
mod export;
mod interop;
mod js_error;
mod listener;
#[cfg(target_arch = "wasm32")]
pub use listener::{ListenerArg, WebListener};
pub(crate) mod js_bridge;
#[cfg(target_arch = "wasm32")]
pub mod js_wire;
#[cfg(target_arch = "wasm32")]
pub use js_wire::JsArg;
mod module;
#[cfg(feature = "js")]
pub mod objects;

pub use buffer_module::{register_buffer, BufferMember, BufferModule};

pub use events::{deliver_rust_event_js, emit, emit_bytes, subscribe as subscribe_event};
#[cfg(target_arch = "wasm32")]
pub use export::web_invoke;
#[cfg(target_arch = "wasm32")]
pub use export::{rexc_web_invoke, rexc_web_invoke_async, rexc_web_retain_closure};
#[cfg(all(target_arch = "wasm32", feature = "js"))]
pub use objects::rexc_web_dispose_object;

pub use call::{AsyncCall, AsyncClosure, Closure, HeldAsyncClosure, HeldClosure, RexcBuffer, SharedRef, Subscription};
pub use module::{Function, Host, HostCache, Kind, Module};