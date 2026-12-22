//! The C ABI of librexc-core (`packages/dev/improve/rexc/android/api/cpp/rexc/rexc_android.h`), mirrored by hand.
#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_void};

pub const REXC_ANDROID_ABI_VERSION: u32 = 5;

#[repr(C)]
#[derive(Clone, Copy)]
pub union rexc_jvalue {
    pub z: u8,
    pub b: i8,
    pub c: u16,
    pub s: i16,
    pub i: i32,
    pub j: i64,
    pub f: f32,
    pub d: f64,
    pub l: *mut c_void,
}

#[repr(C)]
pub struct rexc_error {
    pub code: *mut c_char,
    pub message: *mut c_char,
    pub fields: *mut u8,
    pub fields_len: usize,
}

#[repr(C)]
pub struct rexc_result {
    pub value: rexc_jvalue,
    pub data: *const u8,
    pub len: i64,
    pub is_null: i32,
}

pub enum rexc_module {}
pub enum rexc_function {}

pub type rexc_complete_fn = unsafe extern "C" fn(
    ctx: *mut c_void,
    ok: i32,
    data: *const u8,
    len: usize,
    code: *const c_char,
    message: *const c_char,
);
pub type rexc_event_fn = unsafe extern "C" fn(ctx: *mut c_void, data: *const u8, len: usize);
pub type rexc_drop_fn = unsafe extern "C" fn(ctx: *mut c_void);
/// Calls a Rust closure: arguments are `len` bytes of this thread's buffer; returns the result's length
/// written to the buffer, or -1 with `*error` set through `error_new`.
pub type rexc_closure_fn =
    unsafe extern "C" fn(ctx: *mut c_void, args: *const u8, len: usize, error: *mut *mut rexc_error) -> i64;
/// A closure's primitive path: arguments and result in 64-bit slots (rexc_android.h).
pub type rexc_closure_slots_fn =
    unsafe extern "C" fn(ctx: *mut c_void, slots: *const i64, out: *mut i64, error: *mut *mut rexc_error) -> i32;
pub type rexc_async_closure_fn =
    unsafe extern "C" fn(ctx: *mut c_void, args: *const u8, len: usize, call: i64, error: *mut *mut rexc_error) -> i64;
pub type rexc_cancel_fn = unsafe extern "C" fn(ctx: *mut c_void, call: i64);
pub const REXC_PENDING: i64 = -2;

/// A byte-array argument (shape code `B`), passed by pointer in the slot.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct rexc_bytes {
    pub data: *const u8,
    pub len: i64,
}

#[repr(C)]
pub struct rexc_closure {
    _private: [u8; 0],
}

type Bind =
    unsafe extern "C" fn(*mut rexc_module, *const c_char, *const c_char, *mut *mut rexc_error) -> *const rexc_function;

#[repr(C)]
pub struct rexc_api {
    pub abi_version: u32,
    pub size: u32,
    pub module_bind: unsafe extern "C" fn(*mut c_void, *const c_char, *mut *mut rexc_error) -> *mut rexc_module,
    pub module_release: unsafe extern "C" fn(*mut rexc_module),
    pub function_bind: Bind,
    pub getter_bind: Bind,
    pub setter_bind: Bind,
    pub buffer: unsafe extern "C" fn(*mut usize) -> *mut u8,
    pub call: unsafe extern "C" fn(*const rexc_function, *const rexc_jvalue, *mut rexc_result, *mut *mut rexc_error) -> i32,
    pub call_async: unsafe extern "C" fn(
        *const rexc_function,
        *const rexc_jvalue,
        rexc_complete_fn,
        rexc_drop_fn,
        *mut c_void,
        *mut *mut rexc_error,
    ) -> i64,
    pub cancel: unsafe extern "C" fn(i64),
    pub subscribe: unsafe extern "C" fn(
        *mut rexc_module,
        *const c_char,
        *const c_char,
        rexc_event_fn,
        rexc_drop_fn,
        *mut c_void,
        *mut *mut rexc_error,
    ) -> i64,
    pub unsubscribe: unsafe extern "C" fn(*mut rexc_module, i64),
    pub string_free: unsafe extern "C" fn(*mut c_char),
    pub error_free: unsafe extern "C" fn(*mut rexc_error),
    pub is_library_loaded: unsafe extern "C" fn(*const c_char) -> i32,
    pub closure_new: unsafe extern "C" fn(*mut c_void, rexc_closure_fn, rexc_drop_fn) -> *mut rexc_closure,
    pub closure_release: unsafe extern "C" fn(*mut rexc_closure, i32),
    pub error_new: unsafe extern "C" fn(*const c_char, *const c_char) -> *mut rexc_error,
    pub overflow_arguments: unsafe extern "C" fn(*const rexc_function, *const u8, i64, *mut *mut rexc_error) -> i32,
    pub current_env: unsafe extern "C" fn() -> *mut c_void,
    pub call_on: unsafe extern "C" fn(
        *mut c_void,
        *const rexc_function,
        *const rexc_jvalue,
        *mut rexc_result,
        *mut *mut rexc_error,
    ) -> i32,
    pub async_closure_new:
        unsafe extern "C" fn(*mut c_void, rexc_async_closure_fn, rexc_cancel_fn, rexc_drop_fn) -> *mut rexc_closure,
    pub closure_settle: unsafe extern "C" fn(i64, i32, *const u8, usize, *const c_char, *const c_char),
    /// Rexc buffers (rexc_buffers.h).
    pub buffers: unsafe extern "C" fn() -> *const rexc_buffer_api,
    /// The process's current host (the RexcHost started last and not yet closed), or null.
    pub current_host: unsafe extern "C" fn() -> *mut c_void,
    /// Activity lifecycle (rexc_android.h): created and destroyed, the live ones first.
    pub activity_subscribe:
        unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(*mut c_void, i32, i32), rexc_drop_fn) -> i64,
    pub activity_unsubscribe: unsafe extern "C" fn(i64),
    /// Platform objects (rexc_android.h): a new global reference to a local or global one (deleting the local one when
    /// asked), and deleting a global reference.
    pub ref_new: unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void,
    pub ref_delete: unsafe extern "C" fn(*mut c_void),
    /// closure_new with the primitive path (rexc_android.h, rexc_closure_slots_fn).
    pub closure_new_slots:
        unsafe extern "C" fn(*mut c_void, rexc_closure_fn, rexc_closure_slots_fn, rexc_drop_fn) -> *mut rexc_closure,
    /// Frees the memory this thread's last result pointed into, once a result over [`REXC_RESULT_KEPT`] is read.
    pub result_release: unsafe extern "C" fn(),
}

/// The length over which the memory a result points into is released once it is read (`result_release`).
pub const REXC_RESULT_KEPT: i64 = 64 * 1024;

// The versioning rule in rexc_android.h: every entry keeps its index; new ones are appended.
const _: () = {
    macro_rules! pin {
        ($entry:ident, $index:expr) => {
            assert!(
                std::mem::offset_of!(rexc_api, $entry) == 8 + $index * std::mem::size_of::<usize>(),
                concat!("rexc_api.", stringify!($entry), " moved: entries are append-only")
            );
        };
    }
    pin!(module_bind, 0);
    pin!(module_release, 1);
    pin!(function_bind, 2);
    pin!(getter_bind, 3);
    pin!(setter_bind, 4);
    pin!(buffer, 5);
    pin!(call, 6);
    pin!(call_async, 7);
    pin!(cancel, 8);
    pin!(subscribe, 9);
    pin!(unsubscribe, 10);
    pin!(string_free, 11);
    pin!(error_free, 12);
    pin!(is_library_loaded, 13);
    pin!(closure_new, 14);
    pin!(closure_release, 15);
    pin!(error_new, 16);
    pin!(overflow_arguments, 17);
    pin!(current_env, 18);
    pin!(call_on, 19);
    pin!(async_closure_new, 20);
    pin!(closure_settle, 21);
    pin!(buffers, 22);
    pin!(current_host, 23);
    pin!(activity_subscribe, 24);
    pin!(activity_unsubscribe, 25);
    pin!(ref_new, 26);
    pin!(ref_delete, 27);
    pin!(closure_new_slots, 28);
    pin!(result_release, 29);
    assert!(
        std::mem::size_of::<rexc_api>() == 8 + 30 * std::mem::size_of::<usize>(),
        "rexc_api grew: pin the new entries"
    );
};

// --- Rexc buffers (rexc_buffers.h) -------------------------------------------------------------

pub const REXC_BUFFER_API_VERSION: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct rexc_buffer_ref {
    pub r#ref: *mut c_void,
    pub data: *mut u8,
    pub len: i64,
}

#[repr(C)]
pub struct rexc_buffer_api {
    pub version: u32,
    pub size: u32,
    pub allocate: unsafe extern "C" fn(i64, *mut rexc_buffer_ref, *mut *mut rexc_error) -> i32,
    pub adopt: unsafe extern "C" fn(*mut c_void, *mut rexc_buffer_ref, *mut *mut rexc_error) -> i32,
    pub retain: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub release: unsafe extern "C" fn(*mut c_void),
    pub close: unsafe extern "C" fn(*mut c_void),
    pub is_closed: unsafe extern "C" fn(*mut c_void) -> i32,
    pub record_layout: unsafe extern "C" fn(*mut c_void, *const c_char, *mut *mut c_char) -> i32,
    // Appended (the version stays): the remembered-layout fast check, rexc_buffers.h.
    pub layout_known: unsafe extern "C" fn(*mut c_void, i64) -> i32,
    pub layout_remember: unsafe extern "C" fn(*mut c_void, i64),
}
