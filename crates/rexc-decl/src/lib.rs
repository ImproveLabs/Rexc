//! One reading of the declarations Rexc takes from Rust (REXC.md): `#[rexc::module]` traits and the types with a Rexc
//! derive. The macros and `rexc-codegen` read declarations through this crate and nowhere else, so a declaration
//! cannot mean one thing to `rustc` and another to the generator. It also holds what both derive from a declaration:
//! the canonical text and fingerprint of every member ([`canonical`]) and its Android transport ([`transport`]).
//! Every error points at the declaration it is about and has a code ([`codes`]).

pub mod canonical;
pub mod codes;
mod commands;
mod conditional;
mod constants;
mod declarations;
mod diagnostic;
mod error_codes;
mod json;
mod layouts;
pub mod linked;
mod module;
pub mod names;
pub mod rust_module;
mod source_file;
mod test_exports;
mod tagged_union;
pub mod transport;
mod ty;
mod types;

pub use commands::{
    commands_entry, is_commands_attribute, read_commands, read_commands_args, Command, CommandParameter, CommandsDecl, Served,
};
pub(crate) use conditional::conditional_contains;
pub use conditional::{conditional, conditional_attribute, test_only};
pub use constants::{
    constant_export, constant_type, option_inner, Constant, ConstantExport, ConstantImports, ConstantLanguage,
    ConstantType, MAX_SAFE_INTEGER,
};
pub use declarations::{ConditionalType, Declarations, TypeImports};
pub use diagnostic::{Diagnostic, Result};
pub use error_codes::{read_error_codes, ErrorCode, ErrorCodesDecl, MessagePart};
pub use json::{check_json, derives_serde, is_json, json_attribute, AliasDecl, JsonAttribute, JsonDecl, UseDecl};
pub use layouts::{LayoutDecl, LayoutField};
pub use module::{
    read_args, read_module, Arg, Audience, Classes, Member, MemberKind, ModuleDecl, Only, Parameter, TypeRef,
    MAX_ARGUMENTS,
};
pub use rust_module::{read_rust_listener, ListenerDecl};
pub use rust_module::{read_rust_module, read_rust_object, RustFunction, RustModuleDecl, RustParameter};
pub use source_file::{read_file, read_source, read_tests};
pub use test_exports::{has_test_export, is_test_export, read_test_export, test_entry, Passed};
pub use tagged_union::{read_union_tag, tagged_case_fields, UnionTag};
pub use ty::Ty;
pub use types::{
    derived, doc_text, docs_of, quote_type, read_type, read_types, shape, CaseStyle, Derive, RustType, Shape, UnionCase,
};
