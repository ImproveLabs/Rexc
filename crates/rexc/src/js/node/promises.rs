//! Async members return a promise. A trailing `{ signal }` after the declared parameters cancels the Rust future; an
//! already aborted signal never starts it.
use super::call::{call, deref, error, get, ok, reference, string, take_exception, type_of, undefined, NodeCall};
use super::queue::ticket;
use super::scope::Scope;
use super::table::API;
use crate::js::abi::{Owned, Raw};
use crate::js::Member;
use napi_sys::{self as sys, napi_deferred, napi_env, napi_ref, napi_value, ValueType};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Releases a Rust value exactly once, on drop.
pub(super) struct Guard(Owned);

impl Guard {
    /// The Rust value it releases: for an object, the Arc's pointer.
    pub fn data(&self) -> *mut c_void {
        self.0.data
    }
}

impl From<Owned> for Guard {
    fn from(owned: Owned) -> Self {
        Self(owned)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { (self.0.release)(self.0.data) }
    }
}

#[derive(Default)]
pub(super) struct Deferred {
    deferred: Option<napi_deferred>,
    signal: Option<napi_ref>,
    handler: Option<napi_ref>,
    /// Dropping it aborts the Rust future.
    cancel: Option<Guard>,
}

impl Deferred {
    /// Stops listening to the signal. A broken signal cannot prevent this.
    fn detach(&mut self, scope: &Scope) {
        self.cancel = None;
        let env = scope.env;
        if let (Some(signal), Some(handler)) = (self.signal.take(), self.handler.take()) {
            if let (Some(signal), Some(function)) = (deref(env, signal), deref(env, handler)) {
                if let Some(remove) = get(env, signal, "removeEventListener") {
                    call(env, signal, remove, &[string(env, "abort"), function]);
                }
                take_exception(env);
            }
            scope.release(signal);
            scope.release(handler);
        }
        if let Some(signal) = self.signal.take() {
            scope.release(signal);
        }
    }
}

impl Scope {
    pub fn begin(&self, member: &Member, c: &mut NodeCall) -> napi_value {
        let env = self.env;
        let id = self.next_id();
        c.target = id;
        let mut deferred = std::ptr::null_mut();
        let mut promise = std::ptr::null_mut();
        if !ok(unsafe { sys::napi_create_promise(env, &mut deferred, &mut promise) }) {
            return std::ptr::null_mut();
        }
        self.promises.borrow_mut().insert(id, Deferred { deferred: Some(deferred), ..Deferred::default() });
        self.update_alive();
        let arity = member.arity as usize;
        let options = (c.count > arity)
            .then(|| unsafe { *c.args.add(arity) })
            .filter(|options| type_of(env, *options).is_some_and(|kind| kind != ValueType::napi_undefined));
        if let Err(failure) = self.run(member, c, id, options) {
            self.settle(id, failure, true);
        }
        promise
    }

    fn run(&self, member: &Member, c: &mut NodeCall, id: u64, options: Option<napi_value>) -> Result<(), napi_value> {
        let env = self.env;
        let failed = |fallback: &str| take_exception(env).unwrap_or_else(|| error(env, "ERR_REXC_JS", fallback));
        if let Some(options) = options {
            let signal = get(env, options, "signal").ok_or_else(|| failed("could not read the signal"))?;
            if type_of(env, signal) != Some(ValueType::napi_undefined) {
                let held = reference(env, signal, 1).ok_or_else(|| failed("could not hold the signal"))?;
                if let Some(pending) = self.promises.borrow_mut().get_mut(&id) {
                    pending.signal = Some(held);
                }
                let aborted = get(env, signal, "aborted").ok_or_else(|| failed("could not read signal.aborted"))?;
                let mut coerced = std::ptr::null_mut();
                let mut yes = false;
                if !ok(unsafe { sys::napi_coerce_to_bool(env, aborted, &mut coerced) })
                    || !ok(unsafe { sys::napi_get_value_bool(env, coerced, &mut yes) })
                {
                    return Err(failed("could not read signal.aborted"));
                }
                if yes {
                    self.abort(id);
                    return Ok(());
                }
                let mut handler = std::ptr::null_mut();
                let name = "abort";
                if !ok(unsafe {
                    sys::napi_create_function(
                        env,
                        name.as_ptr().cast(),
                        name.len() as isize,
                        Some(on_abort),
                        id as usize as *mut c_void,
                        &mut handler,
                    )
                }) {
                    return Err(failed("could not create the abort handler"));
                }
                let held = reference(env, handler, 1).ok_or_else(|| failed("could not hold the abort handler"))?;
                if let Some(pending) = self.promises.borrow_mut().get_mut(&id) {
                    pending.handler = Some(held);
                }
                let add = get(env, signal, "addEventListener").ok_or_else(|| failed("could not read addEventListener"))?;
                call(env, signal, add, &[string(env, "abort"), handler])
                    .ok_or_else(|| failed("signal.addEventListener failed"))?;
            }
        }
        // A getter on the options may have aborted the call already.
        if !self.promises.borrow().contains_key(&id) {
            return Ok(());
        }
        let result = unsafe { (member.invoke)(&API, c.raw()) };
        if let Some(failure) = take_exception(env) {
            return Err(failure);
        }
        if result.is_null() {
            return Err(error(env, "ERR_REXC_JS", "invalid Rexc future"));
        }
        if !c.started {
            self.settle(id, super::call::value(result), false);
        }
        Ok(())
    }

    pub fn settle(&self, id: u64, value: napi_value, reject: bool) {
        let Some(mut pending) = self.promises.borrow_mut().remove(&id) else { return };
        pending.detach(self);
        if let Some(deferred) = pending.deferred.take() {
            unsafe {
                if reject {
                    sys::napi_reject_deferred(self.env, deferred, value);
                } else {
                    sys::napi_resolve_deferred(self.env, deferred, value);
                }
            }
        }
        self.update_alive();
    }

    /// Rejects at once with the signal's reason and cancels the Rust future.
    pub fn abort(&self, id: u64) {
        if self.closed.get() {
            return;
        }
        let Some(mut pending) = self.promises.borrow_mut().remove(&id) else { return };
        pending.cancel = None;
        let env = self.env;
        // Reading the reason can run JavaScript that aborts again; the call is already removed.
        let signal = pending.signal.and_then(|signal| deref(env, signal));
        let reason = match signal.map(|signal| get(env, signal, "reason")) {
            Some(Some(reason)) if type_of(env, reason) != Some(ValueType::napi_undefined) => reason,
            Some(None) => take_exception(env).unwrap_or_else(|| undefined(env)),
            _ => {
                let reason = error(env, "ABORT_ERR", "Aborted");
                unsafe { super::table::define(env, reason, string(env, "name"), string(env, "AbortError")) };
                reason
            }
        };
        pending.detach(self);
        if let Some(deferred) = pending.deferred.take() {
            unsafe { sys::napi_reject_deferred(env, deferred, reason) };
        }
        self.update_alive();
    }
}

unsafe extern "C" fn on_abort(env: napi_env, info: sys::napi_callback_info) -> napi_value {
    let mut data = std::ptr::null_mut();
    let mut count = 0;
    sys::napi_get_cb_info(env, info, &mut count, std::ptr::null_mut(), std::ptr::null_mut(), &mut data);
    if let Some(scope) = Scope::get(env) {
        let _ = catch_unwind(AssertUnwindSafe(|| scope.abort(data as usize as u64)));
    }
    undefined(env)
}

/// # Safety
/// `raw` must be the live call of an async member.
pub(super) unsafe extern "C" fn start(raw: Raw, cancel: Owned) -> *mut c_void {
    let cancel = Guard::from(cancel);
    let c = NodeCall::from(raw);
    c.started = true;
    let target = c.target;
    let mut promises = c.scope().promises.borrow_mut();
    let Some(pending) = promises.get_mut(&target) else { return std::ptr::null_mut() };
    pending.cancel = Some(cancel);
    drop(promises);
    ticket(c, target, false)
}
