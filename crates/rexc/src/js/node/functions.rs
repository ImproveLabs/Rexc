//! JavaScript functions for descriptor members: module functions, object methods and getters.
use super::call::{ok, pending, throw, NodeCall};
use super::scope::Scope;
use super::table::API;
use crate::js::Member;
use napi_sys::{self as sys, napi_callback, napi_env, napi_value, PropertyAttributes};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// A function with `name` and, as JSI host functions have, `length` equal to the arity.
pub(super) fn member_function(
    env: napi_env,
    name: &str,
    arity: u32,
    callback: napi_callback,
    data: *mut c_void,
) -> Option<napi_value> {
    let mut function = std::ptr::null_mut();
    if !ok(unsafe { sys::napi_create_function(env, name.as_ptr().cast(), name.len() as isize, callback, data, &mut function) }) {
        return None;
    }
    let mut length = std::ptr::null_mut();
    unsafe { sys::napi_create_uint32(env, arity, &mut length) };
    let descriptor = sys::napi_property_descriptor {
        utf8name: c"length".as_ptr(),
        name: std::ptr::null_mut(),
        method: None,
        getter: None,
        setter: None,
        value: length,
        attributes: PropertyAttributes::configurable,
        data: std::ptr::null_mut(),
    };
    unsafe { sys::napi_define_properties(env, function, 1, &descriptor) };
    Some(function)
}

pub(super) fn function(env: napi_env, member: &'static Member) -> Option<napi_value> {
    member_function(env, member.name(), member.arity, Some(invoke), (member as *const Member).cast_mut().cast())
}

/// A prototype property: a getter for a getter member, otherwise a method.
pub(super) fn method_property(env: napi_env, member: &'static Member) -> Option<sys::napi_property_descriptor> {
    let mut name = std::ptr::null_mut();
    let text = member.name();
    if !ok(unsafe { sys::napi_create_string_utf8(env, text.as_ptr().cast(), text.len() as isize, &mut name) }) {
        return None;
    }
    let data = (member as *const Member).cast_mut().cast();
    Some(if member.flags & 2 != 0 {
        sys::napi_property_descriptor {
            utf8name: std::ptr::null(),
            name,
            method: None,
            getter: Some(invoke),
            setter: None,
            value: std::ptr::null_mut(),
            attributes: PropertyAttributes::configurable,
            data,
        }
    } else {
        sys::napi_property_descriptor {
            utf8name: std::ptr::null(),
            name,
            method: None,
            getter: None,
            setter: None,
            value: function(env, member)?,
            attributes: PropertyAttributes::writable | PropertyAttributes::enumerable | PropertyAttributes::configurable,
            data: std::ptr::null_mut(),
        }
    })
}

/// Every member's host function: read the arguments, run the trampoline, and rethrow what it raised.
unsafe extern "C" fn invoke(env: napi_env, info: sys::napi_callback_info) -> napi_value {
    catch_unwind(AssertUnwindSafe(|| call_member(env, info))).unwrap_or_else(|_| {
        throw(env, "ERR_REXC_PANIC", "the Rexc Node host panicked");
        std::ptr::null_mut()
    })
}

unsafe fn call_member(env: napi_env, info: sys::napi_callback_info) -> napi_value {
    let mut inline = [std::ptr::null_mut(); 8];
    let mut count = inline.len();
    let mut receiver = std::ptr::null_mut();
    let mut data = std::ptr::null_mut();
    if !ok(sys::napi_get_cb_info(env, info, &mut count, inline.as_mut_ptr(), &mut receiver, &mut data)) {
        return std::ptr::null_mut();
    }
    let heap;
    let args: &[napi_value] = if count <= inline.len() {
        &inline[..count]
    } else {
        let mut all = vec![std::ptr::null_mut(); count];
        let mut again = count;
        sys::napi_get_cb_info(env, info, &mut again, all.as_mut_ptr(), std::ptr::null_mut(), std::ptr::null_mut());
        heap = all;
        &heap[..]
    };
    let member = &*data.cast_const().cast::<Member>();
    let Some(scope) = Scope::get(env) else {
        throw(env, "ERR_REXC_CLOSED", "Rexc runtime closed");
        return std::ptr::null_mut();
    };
    if scope.closed.get() {
        throw(env, "ERR_REXC_CLOSED", "Rexc runtime closed");
        return std::ptr::null_mut();
    }
    let mut call = NodeCall::new(env, &scope, args);
    call.receiver = receiver;
    if member.flags & 1 != 0 {
        return scope.begin(member, &mut call);
    }
    let result = (member.invoke)(&API, call.raw());
    if !result.is_null() {
        return super::call::value(result);
    }
    if pending(env) {
        return std::ptr::null_mut();
    }
    throw(env, "ERR_REXC_ABI", "incompatible Rexc JS table");
    std::ptr::null_mut()
}
