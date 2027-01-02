//! Rexc from Rust: typed calls into the Kotlin and Swift modules of Expo Modules 2.0, with no JavaScript in the process.
//!
//! With the `js` feature, `#[rexc::module]` on an inherent impl also exposes associated functions to
//! JavaScript through a static descriptor. Register the descriptors with `rexc::js::register`.
//!
//! A Rust caller depends on this crate on every platform and declares each module as a trait (`#[rexc::module]`), which
//! expands to one struct per module and one method per member. The same call site compiles for Android and for Apple
//! platforms; only the target differs:
//!
//! ```ignore
//! let sum = Counter::get().add(1, 2)?;
//! ```
//!
//! Two backends, chosen by the target, never by a feature you could forget:
//!
//! - [`apple`] on Apple targets: each Swift module exports a C vtable (`rexc_apple_<Class>_vtable`) that this crate
//!   binds once, finding each member by name and checking its fingerprint against the declaration ([`wire`]).
//! - [`android`] everywhere else: the Kotlin modules that Rexc's host created, called through librexc-core's C table
//!   (`rexc_api`), which Kotlin hands to Rust as two numbers. The `jvm` feature selects it on an Apple host too, for
//!   tests that run the Kotlin modules on a desktop JVM.
//!
//! What is the same on both: the values and their byte layout (Expo's binary format, [`codec`]), [`Error`], the
//! closures Rust passes ([`Closure`], [`AsyncClosure`]), async calls ([`AsyncCall`]), event [`Subscription`]s and
//! shared memory ([`RexcBuffer`], with views from [`rexc_buffer`]). What differs stays visible: activity scoping exists
//! only on Android ([`ActivityId`] names an activity on every backend); a member isolated to Swift's `@MainActor` says so in its docs; and a
//! buffer view is read directly on Apple, while on Android a view of more than a few fields should be read through a
//! snapshot (see DESIGN.md, "Buffers").

mod activity;
mod backend;
mod backend_macros;
mod bound;
mod closure;
#[cfg(feature = "commands")]
#[doc(hidden)]
pub mod commands;
pub mod codec;
mod error;
mod error_codes;
mod executor;
#[doc(hidden)]
pub mod fields;
mod host;
mod js_types;
mod report;
pub mod services;
#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod testing;
pub mod wire;

pub use activity::{on_activity, ActivityChange, ActivityId};
pub use backend::BACKEND;
pub use bound::Bound;
pub use closure::{
    Args, AsyncCallable, Borrowed, BorrowingCallable, BoxFuture, Callable, ClosureArgs, MAX_CLOSURE_ARGUMENTS,
};
pub use codec::{decode_all, Date, Decode, Encode, Reader, Url, Writer};
pub(crate) use error::panic_message;
pub use error::{Error, ErrorKind, Result};
pub use error_codes::ErrorCodes;
pub use executor::{block_on, poll_once};
pub use host::has_host;
pub use js_types::{JsonValue, JsOption, OrderedMap};
/// Layouts and views over shared memory (`rexc_buffer::layout!`).
pub use rexc_buffer;
/// Declare a platform module on a trait or a Rust module on an inherent impl.
pub use rexc_macros::{listener, module, object, record, Enum, ErrorCodes, Record, Union};
/// Declare a service on a trait (`#[rexc::service]`), provide one on an impl (`#[rexc::provide]`), or mark a function the
/// link crate calls once at start (`#[rexc::start]`): SERVICES.md, REXC.md section 17.
pub use rexc_macros::{provide, service, start};
pub use services::{service, try_service, Service};

/// Export a public Rust constant in generated bindings.
///
/// TypeScript integers must fit the safe-number range, including inside containers.
///
/// ```compile_fail,E0080
/// #[rexc::constant(typescript)]
/// pub const PACKS: &[(&str, Option<i64>)] = &[("wide", Some(i64::MAX))];
/// ```
pub use rexc_macros::constant;
/// Derive on a struct or an enum that only constants use, whose fields may borrow, so that `#[rexc::constant]` can
/// export its values. TypeScript gets the type by its name.
///
/// ```
/// #[derive(rexc::Constant)]
/// #[rexc(tag = "kind")]
/// pub enum Control {
///     Toggle { default: bool },
///     Choice { values: &'static [&'static str] },
/// }
/// #[rexc::constant(typescript)]
/// pub const CONTROLS: &[Control] = &[Control::Toggle { default: true }, Control::Choice { values: &["a", "b"] }];
/// ```
pub use rexc_macros::Constant;
/// Derive beside serde's derives to have `rexc-codegen` write the type's JSON as a TypeScript type (`json.gen.ts`), from the
/// source and with no compiled crate. It follows the `#[serde(...)]` attributes, and adds nothing to the program.
///
/// ```
/// #[derive(rexc::Json)]
/// #[rexc(json = "String")] // what the hand-written `Serialize` writes
/// pub struct Color(pub u32);
/// ```
pub use rexc_macros::Json;
/// The functions of an impl as commands: `rexc-codegen` writes a TypeScript client for them (`commands.gen.ts`), and the impl
/// gets `COMMANDS` and `call`, for whatever carries the messages between the two.
///
/// ```
/// struct Files { root: String }
///
/// #[rexc::commands]
/// impl Files {
///     async fn path_of(&self, name: String) -> Result<String, String> {
///         if name.is_empty() { Err("It has no name.".into()) } else { Ok(format!("{}/{name}", self.root)) }
///     }
/// }
///
/// let files = Files { root: "/srv".into() };
/// let answer = rexc::block_on(files.call("pathOf", serde_json::json!({ "name": "a" })));
/// assert_eq!(answer, Ok(serde_json::json!("/srv/a")));
/// ```
///
/// With the `testing` feature, `#[rexc::commands(test = Files::sample())]` also serves that value to a test in TypeScript, and
/// `#[rexc::commands(test)]` the type's default one. `#[rexc::commands(test_entry = serve)]` names a function with
/// [`macro@test_entry`] that serves them itself.
#[cfg(feature = "commands")]
pub use rexc_macros::commands;

/// Opens a function to the tests in TypeScript, private or not, with the `testing` feature: `rexc-codegen generate --tests`
/// writes a client with the exported functions of each module, and the test program serves them. It takes and answers what
/// `#[rexc::commands]` does, and may borrow its parameters.
///
/// ```ignore
/// #[cfg_attr(test, rexc::test_export)]
/// fn strokes(text: &str) -> Option<Vec<Key>> { ... }
/// ```
#[cfg(feature = "testing")]
pub use rexc_macros::test_export;

/// A function without parameters that a test in TypeScript starts as a program of its own, by its path: one that calls
/// `rexc::testing::serve_with` itself, or plays another program. Rust's harness has it as an ignored `#[test]`, and
/// `rexc::testing::main` runs it in a crate without the harness.
///
/// ```ignore
/// #[rexc::test_entry]
/// fn serve() { ... }
/// ```
#[cfg(feature = "testing")]
pub use rexc_macros::test_entry;
pub use wire::Wire;

#[cfg(all(target_vendor = "apple", not(feature = "jvm")))]
pub mod apple;
#[cfg(all(target_vendor = "apple", not(feature = "jvm")))]
pub use apple::{AsyncCall, AsyncClosure, Closure, HeldAsyncClosure, HeldClosure, RexcBuffer, SharedRef, Subscription};

/// Mocks of modules, for tests with no Swift or Kotlin built: of every module with the `mock` feature, and of a module
/// wherever its platform can't run (a Kotlin module on the Apple backend, a Swift one on Android).
pub mod mock;
/// Buffer blocks in Rust, for a mock build on either backend.
#[cfg(feature = "mock")]
mod mock_blocks;

#[cfg(all(not(target_arch = "wasm32"), not(all(target_vendor = "apple", not(feature = "jvm")))))]
pub mod android;
#[cfg(all(not(target_arch = "wasm32"), not(all(target_vendor = "apple", not(feature = "jvm")))))]
pub use android::{
    AsyncCall, AsyncClosure, Closure, HeldAsyncClosure, HeldClosure, RexcBuffer, SharedRef, Subscription,
};

#[cfg(target_arch = "wasm32")]
pub mod web;
#[cfg(target_arch = "wasm32")]
pub use web::{
    AsyncCall, AsyncClosure, Closure, HeldAsyncClosure, HeldClosure, RexcBuffer, SharedRef, Subscription,
};

#[cfg(feature = "js")]
pub mod js;
