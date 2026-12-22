use std::ffi::{c_char, c_void};

use super::RexcBuf;

/// `rexc_vtable` of `rexc_apple.h` (REXC.md, Appendix B).
#[repr(C)]
pub struct VTable {
    pub abi_version: u32,
    pub count: u32,
    pub instance: extern "C" fn() -> *const c_void,
    pub members: *const MemberEntry,
}

/// `rexc_member` of `rexc_apple.h`: one member of a module, as its Spec declares it.
#[repr(C)]
pub struct MemberEntry {
    pub name: *const c_char,
    pub fingerprint: u64,
    pub entry: *const c_void,
    pub kind: u32,
    pub abi: u32,
}

/// The vtable version this crate speaks.
pub const ABI_VERSION: u32 = 4;

/// What a member is (`rexc_member.kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Kind {
    Function = 0,
    Getter = 1,
    Setter = 2,
    Event = 3,
}

/// How a member's thunk is called (`rexc_member.abi`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Abi {
    /// Scalars as C values, and a last `rexc_buf *error`.
    Direct = 0,
    /// Arguments and result encoded.
    Buffer = 1,
    Async = 2,
}

/// `rexc_member.abi`'s flag for a member isolated to the main actor.
pub const MAIN_ACTOR: u32 = 0x100;

pub type BufferThunk = extern "C" fn(*const c_void, *const u8, usize, *mut RexcBuf) -> i32;
pub type CompleteFn = extern "C" fn(*mut c_void, i32, *const u8, usize);
pub type AsyncThunk = extern "C" fn(*const c_void, *const u8, usize, *mut c_void, CompleteFn) -> *mut c_void;
pub(super) type EventFn = extern "C" fn(*mut c_void, *const u8, usize);
pub(super) type DropFn = extern "C" fn(*mut c_void);
