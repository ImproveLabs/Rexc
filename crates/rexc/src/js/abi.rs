//! Mirrors rexc_js.h. All handles belong to one invocation.
use std::ffi::c_void;

pub(super) const VERSION: u32 = 3;
pub(super) type Handle = *const c_void;
pub(super) type Raw = *mut c_void;
pub(super) type Invoke = unsafe extern "C" fn(*const Api, Raw) -> Handle;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Span {
    pub data: *const u8,
    pub len: usize,
}

impl Span {
    pub const fn new(value: &str) -> Self {
        Self { data: value.as_ptr(), len: value.len() }
    }
}

#[repr(C)]
pub(super) struct OwnedBytes {
    pub data: *mut u8,
    pub len: usize,
    pub capacity: usize,
    pub release: unsafe extern "C" fn(*mut u8, usize, usize),
}

#[repr(C)]
pub(super) struct Owned {
    pub data: Raw,
    pub release: unsafe extern "C" fn(Raw),
}

#[repr(C)]
pub(super) struct Job {
    pub payload: Owned,
    pub run: unsafe extern "C" fn(Raw, *const Api, Raw) -> Handle,
}

#[repr(C)]
pub struct Api {
    pub(super) size: u32,
    pub(super) version: u32,
    pub(super) argument: unsafe extern "C" fn(Raw, usize) -> Handle,
    pub(super) kind: unsafe extern "C" fn(Raw, Handle) -> u8,
    pub(super) number: unsafe extern "C" fn(Raw, Handle, *mut f64) -> bool,
    pub(super) boolean: unsafe extern "C" fn(Raw, Handle, *mut bool) -> bool,
    pub(super) bigint: unsafe extern "C" fn(Raw, Handle, *mut u64) -> bool,
    pub(super) string: unsafe extern "C" fn(Raw, Handle, *mut Span, *mut bool) -> bool,
    pub(super) date: unsafe extern "C" fn(Raw, Handle, *mut f64) -> bool,
    pub(super) bytes: unsafe extern "C" fn(Raw, Handle, *mut Span) -> bool,
    pub(super) object: unsafe extern "C" fn(Raw, Handle) -> bool,
    pub(super) length: unsafe extern "C" fn(Raw, Handle, *mut usize) -> bool,
    pub(super) numbers: unsafe extern "C" fn(Raw, Handle, *mut f64, usize, *mut Handle) -> bool,
    pub(super) item: unsafe extern "C" fn(Raw, Handle, usize) -> Handle,
    pub(super) intern: unsafe extern "C" fn(Raw, Span) -> usize,
    pub(super) get: unsafe extern "C" fn(Raw, Handle, usize) -> Handle,
    pub(super) keys: unsafe extern "C" fn(Raw, Handle) -> Handle,
    pub(super) lookup: unsafe extern "C" fn(Raw, Handle, Span) -> Handle,
    pub(super) undefined: unsafe extern "C" fn(Raw) -> Handle,
    pub(super) null_value: unsafe extern "C" fn(Raw) -> Handle,
    pub(super) make_number: unsafe extern "C" fn(Raw, f64) -> Handle,
    pub(super) make_boolean: unsafe extern "C" fn(Raw, bool) -> Handle,
    pub(super) make_bigint: unsafe extern "C" fn(Raw, u64) -> Handle,
    pub(super) make_string: unsafe extern "C" fn(Raw, Span, bool) -> Handle,
    pub(super) make_date: unsafe extern "C" fn(Raw, f64) -> Handle,
    pub(super) make_bytes: unsafe extern "C" fn(Raw, OwnedBytes) -> Handle,
    pub(super) make_object: unsafe extern "C" fn(Raw) -> Handle,
    pub(super) make_list: unsafe extern "C" fn(Raw, usize) -> Handle,
    pub(super) set_item: unsafe extern "C" fn(Raw, Handle, usize, Handle) -> bool,
    pub(super) set: unsafe extern "C" fn(Raw, Handle, usize, Handle) -> bool,
    pub(super) insert: unsafe extern "C" fn(Raw, Handle, Span, Handle) -> bool,
    pub(super) raise: unsafe extern "C" fn(Raw, Span, Span, Handle),
    pub(super) receiver: unsafe extern "C" fn(Raw) -> Handle,
    pub(super) wrap: unsafe extern "C" fn(Raw, *const super::Module, Owned) -> Handle,
    pub(super) unwrap: unsafe extern "C" fn(Raw, Handle, *const super::Module, *mut bool) -> Raw,
    pub(super) listen: unsafe extern "C" fn(Raw, Handle, *const Span, usize) -> Raw,
    pub(super) notify: unsafe extern "C" fn(Raw, *const Handle, usize) -> bool,
    pub(super) start: unsafe extern "C" fn(Raw, Owned) -> Raw,
    pub(super) post: unsafe extern "C" fn(Raw, u32, Job),
    pub(super) release: unsafe extern "C" fn(Raw),
    pub(super) make_numbers: unsafe extern "C" fn(Raw, *const f64, usize) -> Handle,
    pub(super) make_record: unsafe extern "C" fn(Raw, *mut usize, *const Span, usize, *const Handle, usize) -> Handle,
}
