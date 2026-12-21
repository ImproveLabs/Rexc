//! RexcJsCall for Node-API: the environment, the scope and the arguments of one invocation. Handles are `napi_value`s,
//! which the enclosing handle scope keeps alive until the call returns, so no storage of our own is needed.
use super::scope::Scope;
use crate::js::abi::{Handle, Raw};
use napi_sys::{self as sys, napi_env, napi_value, Status};
use std::ffi::CString;
use std::mem::MaybeUninit;

pub(super) struct NodeCall {
    pub env: napi_env,
    pub scope: *const Scope,
    pub receiver: napi_value,
    pub target: u64,
    pub method: u32,
    pub args: *const napi_value,
    pub count: usize,
    pub started: bool,
    /// Inline buffer for short strings (< 511 bytes) to avoid heap allocation.
    /// Node writes it before anything reads it, so a call does not pay for clearing it.
    pub inline_scratch: [MaybeUninit<u8>; 512],
    /// Output spans of `string` borrow this for longer strings.
    pub scratch: Vec<u8>,
}

impl NodeCall {
    pub fn new(env: napi_env, scope: &Scope, args: &[napi_value]) -> Self {
        Self {
            env,
            scope,
            receiver: std::ptr::null_mut(),
            target: 0,
            method: 0,
            args: args.as_ptr(),
            count: args.len(),
            started: false,
            inline_scratch: [MaybeUninit::uninit(); 512],
            scratch: Vec::new(),
        }
    }

    pub fn raw(&mut self) -> Raw {
        (self as *mut Self).cast()
    }

    /// # Safety
    /// `raw` must be a live call created by this host.
    pub unsafe fn from<'a>(raw: Raw) -> &'a mut Self {
        &mut *raw.cast::<Self>()
    }

    pub fn scope(&self) -> &Scope {
        // SAFETY: the scope outlives every call made in its environment.
        unsafe { &*self.scope }
    }
}

pub(super) fn handle(value: napi_value) -> Handle {
    value.cast_const().cast()
}

pub(super) fn value(handle: Handle) -> napi_value {
    handle.cast_mut().cast()
}

pub(super) fn ok(status: sys::napi_status) -> bool {
    status == Status::napi_ok
}

pub(super) fn type_of(env: napi_env, value: napi_value) -> Option<i32> {
    let mut kind = 0;
    ok(unsafe { sys::napi_typeof(env, value, &mut kind) }).then_some(kind)
}

pub(super) fn pending(env: napi_env) -> bool {
    let mut pending = false;
    unsafe { sys::napi_is_exception_pending(env, &mut pending) };
    pending
}

/// Clears and returns the pending exception, if any.
pub(super) fn take_exception(env: napi_env) -> Option<napi_value> {
    if !pending(env) {
        return None;
    }
    let mut error = std::ptr::null_mut();
    ok(unsafe { sys::napi_get_and_clear_last_exception(env, &mut error) }).then_some(error)
}

pub(super) fn string(env: napi_env, text: &str) -> napi_value {
    let mut result = std::ptr::null_mut();
    unsafe { sys::napi_create_string_utf8(env, text.as_ptr().cast(), text.len() as isize, &mut result) };
    result
}

pub(super) fn undefined(env: napi_env) -> napi_value {
    let mut result = std::ptr::null_mut();
    unsafe { sys::napi_get_undefined(env, &mut result) };
    result
}

/// An Error with `code`, as the JSI host raises it.
pub(super) fn error(env: napi_env, code: &str, message: &str) -> napi_value {
    let mut result = std::ptr::null_mut();
    unsafe { sys::napi_create_error(env, string(env, code), string(env, message), &mut result) };
    result
}

pub(super) fn throw(env: napi_env, code: &str, message: &str) {
    if !pending(env) {
        unsafe { sys::napi_throw(env, error(env, code, message)) };
    }
}

pub(super) fn get(env: napi_env, object: napi_value, name: &str) -> Option<napi_value> {
    let name = CString::new(name).ok()?;
    let mut result = std::ptr::null_mut();
    ok(unsafe { sys::napi_get_named_property(env, object, name.as_ptr(), &mut result) }).then_some(result)
}

pub(super) fn reference(env: napi_env, value: napi_value, count: u32) -> Option<sys::napi_ref> {
    let mut result = std::ptr::null_mut();
    ok(unsafe { sys::napi_create_reference(env, value, count, &mut result) }).then_some(result)
}

/// The referenced value, or None for a collected weak reference.
pub(super) fn deref(env: napi_env, reference: sys::napi_ref) -> Option<napi_value> {
    let mut result = std::ptr::null_mut();
    (ok(unsafe { sys::napi_get_reference_value(env, reference, &mut result) }) && !result.is_null()).then_some(result)
}

pub(super) fn unref(env: napi_env, reference: sys::napi_ref) {
    unsafe { sys::napi_delete_reference(env, reference) };
}

pub(super) fn call(env: napi_env, receiver: napi_value, function: napi_value, args: &[napi_value]) -> Option<napi_value> {
    let mut result = std::ptr::null_mut();
    ok(unsafe { sys::napi_call_function(env, receiver, function, args.len(), args.as_ptr(), &mut result) })
        .then_some(result)
}
