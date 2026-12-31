//! A crate's declarations, read the way REXC.md section 7 describes: `cargo metadata` names the library's root file,
//! the module tree is followed from it (`mod` items inline, in files, and with `#[path]`), and the path dependencies
//! that are Rex crates (they depend on `rexc`) are read the same way for the types they own. Nothing is compiled. [`generate()`] writes
//! the crate's `generated/` folder from them, and with `check` compares instead.

mod ahead;
mod files;
mod flatcap;
mod generate;
mod javascript_unions;
mod lifetimes;
mod read;
mod rust_exports;
mod tests;
pub(crate) mod types;
mod undeclared;
mod walk;

pub use ahead::read_ahead;
pub use files::files;
pub use flatcap::manifest_in;
pub use generate::{generate, generate_declared, plan, plan_declared, Plan};
pub(crate) use javascript_unions::javascript_ambiguity_of;
pub use read::{manifest_of, read, read_declared, share_metadata, workspace_rexc_manifests, Project};
pub(crate) use rust_exports::RustExports;
pub use tests::plan_tests;
