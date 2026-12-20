//! The Bun and Node host for Rust modules: the rexc_js.h table implemented over Node-API, so a link crate built as a
//! Node add-on serves the same module objects Hermes gets from the JSI host. See REXC.md section 16.
mod addon;
mod call;
mod functions;
mod keys;
mod listeners;
mod modules;
mod objects;
mod promises;
mod queue;
mod registry;
mod scope;
mod table;

pub use addon::export;
pub use napi_sys::{napi_env, napi_value};
pub(super) use registry::{register, register_direct};
