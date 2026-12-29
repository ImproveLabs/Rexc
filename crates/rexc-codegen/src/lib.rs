//! Writes a crate's `generated/` folder from its Rust declarations (REXC.md sections 6 and 7): each module's Kotlin and
//! Swift Spec, the Kotlin, Swift and TypeScript of its records, enums and unions, the Kotlin closure interfaces, each
//! module's TypeScript, the registration files that list the crate's modules, and `rexc.json`, the model for tools. [`project`] reads the crate the way
//! `cargo metadata` describes it and writes or checks the files; `rexc-decl` parses the declarations, as the macros do.

mod constants;
mod error;
mod error_types;
mod json;
mod layouts;
pub mod native_files;
pub mod project;
mod rexc_json;
pub mod spec;

mod rust_types;
mod typescript;
use rust_types::RustTypes;

pub(crate) use error::coded;
