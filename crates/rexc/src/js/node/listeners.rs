//! Listeners Rust holds: a function, or an object whose named methods are called with it as the receiver.
use super::call::{call, deref, handle, ok, type_of, undefined, unref, value, NodeCall};
use super::queue::ticket;
use crate::js::abi::{Handle, Raw, Span};
use crate::js::keys::span_bytes;
use napi_sys::{self as sys, napi_env, napi_ref, napi_value, ValueType};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Plain references: dropping one (at close) leaves them for the environment to free.
pub(super) struct Callback {
    receiver: Option<napi_ref>,
    methods: Vec<napi_ref>,
}

impl Callback {
    pub fn release(self, env: napi_env) {
        for reference in self.receiver.into_iter().chain(self.methods) {
            unref(env, reference);
        }
    }
}

fn is_function(env: napi_env, value: napi_value) -> bool {
    type_of(env, value) == Some(ValueType::napi_function)
}

/// # Safety
/// `raw` must be a live call, and `names` must point to `count` spans.
pub(super) unsafe extern "C" fn listen(raw: Raw, h: Handle, names: *const Span, count: usize) -> *mut c_void {
    let c = NodeCall::from(raw);
    catch_unwind(AssertUnwindSafe(|| hold(c, value(h), names, count))).unwrap_or(std::ptr::null_mut())
}

unsafe fn hold(c: &mut NodeCall, object: napi_value, names: *const Span, count: usize) -> *mut c_void {
    let env = c.env;
    if !matches!(type_of(env, object), Some(ValueType::napi_object | ValueType::napi_function)) {
        return std::ptr::null_mut();
    }
    let mut functions = Vec::with_capacity(count);
    if count == 1 {
        if !is_function(env, object) {
            return std::ptr::null_mut();
        }
        functions.push(object);
    } else {
        for index in 0..count {
            let name = span_bytes(*names.add(index));
            let mut key = std::ptr::null_mut();
            let mut method = std::ptr::null_mut();
            if !ok(sys::napi_create_string_utf8(env, name.as_ptr().cast(), name.len() as isize, &mut key))
                || !ok(sys::napi_get_property(env, object, key, &mut method))
                || !is_function(env, method)
            {
                return std::ptr::null_mut();
            }
            functions.push(method);
        }
    }
    let mut callback = Callback { receiver: None, methods: Vec::with_capacity(functions.len()) };
    for function in functions {
        match super::call::reference(env, function, 1) {
            Some(reference) => callback.methods.push(reference),
            None => {
                callback.release(env);
                return std::ptr::null_mut();
            }
        }
    }
    if count != 1 {
        match super::call::reference(env, object, 1) {
            Some(reference) => callback.receiver = Some(reference),
            None => {
                callback.release(env);
                return std::ptr::null_mut();
            }
        }
    }
    let scope = c.scope();
    let id = scope.next_id();
    scope.listeners.borrow_mut().insert(id, callback);
    scope.update_alive();
    ticket(c, id, true)
}

/// # Safety
/// `raw` must be a delivery to a held listener, and `handles` must point to `count` values of this call.
pub(super) unsafe extern "C" fn notify(raw: Raw, handles: *const Handle, count: usize) -> bool {
    let c = NodeCall::from(raw);
    let env = c.env;
    // Read the references and let go of the map before calling: the listener can hold or release others.
    let (receiver, function) = {
        let listeners = c.scope().listeners.borrow();
        let Some(callback) = listeners.get(&c.target) else { return false };
        let Some(&method) = callback.methods.get(c.method as usize) else { return false };
        (callback.receiver, method)
    };
    let Some(function) = deref(env, function) else { return false };
    let receiver = match receiver {
        Some(receiver) => match deref(env, receiver) {
            Some(receiver) => receiver,
            None => return false,
        },
        None => undefined(env),
    };
    let mut inline = [std::ptr::null_mut(); 8];
    let heap;
    let args: &[napi_value] = if count <= inline.len() {
        for index in 0..count {
            inline[index] = value(*handles.add(index));
        }
        &inline[..count]
    } else {
        heap = (0..count).map(|index| value(*handles.add(index))).collect::<Vec<napi_value>>();
        &heap
    };
    call(env, receiver, function, args).map(handle).is_some()
}
