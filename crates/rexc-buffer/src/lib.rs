//! Rexc buffers: memory that Kotlin or Swift and Rust share without copying, and the typed views over
//! it, for both Rexc platforms (`rexc::android`, `rexc::apple`). The design is in DESIGN.md, "Buffers".
//!
//! # The region contract
//!
//! A [`Region`] is memory the other side may read and write at any time. Rust therefore never forms
//! `&[u8]`, `&mut [u8]` or `&T` over it (except through the `unsafe` [`Bytes::as_slice`] family):
//!
//! - A view's field accessors ([`Scalar::get`], [`Scalar::set`]) are one atomic access of the field's
//!   width, relaxed unless asked otherwise. On arm64 and x86_64 that is a plain load or store.
//! - The other side accesses each field only at its declared offset and width, as one aligned access,
//!   and never writes overlapping bytes with another width while Rust may access them. Rexc's
//!   generated Kotlin and Swift views do exactly that.
//! - Consistency across fields needs a phase handover: a call (the native side writes, then calls or
//!   returns; Rust reads after), or a `sync` field written with Release after the payload and read
//!   with Acquire before it.
//!
//! Under this contract no access in this crate is undefined behaviour, whatever the other side does
//! concurrently; at worst a value is stale.

#[cfg(target_endian = "big")]
compile_error!("Rexc buffers are little-endian; big-endian targets are not supported");

mod bound;
pub mod codegen;
mod error;
mod heap;
pub mod layout;
mod region;

pub use bound::Bound;
pub use error::{Error, ERR_CLOSED, ERR_LAYOUT_DRIFT, ERR_MISALIGNED, ERR_RANGE, ERR_TOO_SMALL};
pub use heap::HeapRegion;
pub use layout::{describe_drift, Array, Atom, Bool32, Field, FieldDesc, Kind, Layout, LayoutDesc, Scalar, WordBool};
pub use region::{bind, Bytes, Recorded, Region, RegionExt, MAX_SIZE};
