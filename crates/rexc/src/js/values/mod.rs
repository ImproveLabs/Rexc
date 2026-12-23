//! The host for a page in a web view: the rexc_js.h table over plain values. A page's calls arrive as JSON text through
//! whatever its web view offers (`prompt()` in a WKWebView, whose script waits for the answer), so the same descriptors,
//! trampolines and conversions that serve Hermes, Bun and Node answer them with no JavaScript engine in reach of Rust.
//!
//! The page's half is `@improvelabs/rexc/values`: it writes a call's arguments as JSON, keeps the functions and wrappers
//! whose numbers Rust gets, and runs what [`Page::take`] hands over. See REXC.md section 16.
mod call;
mod nodes;
mod objects;
mod page;
mod queue;
mod scope;
mod table;
mod wire;

pub use page::{Holds, Page};
