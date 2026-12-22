//! A sendable ticket into a single scope. It never points at an engine value.
use super::abi::{Api, Handle, Job, Owned, Raw};
use super::{Call, Value};
use crate::Result;
use std::panic::{catch_unwind, AssertUnwindSafe};

pub(super) fn contained(f: impl FnOnce()) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(f)) {
        // Custom panic payloads may themselves panic on drop.
        if let Err(again) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
            std::mem::forget(again)
        }
    }
}

impl Owned {
    pub(super) fn new<T: Send + 'static>(t: T) -> Self {
        unsafe extern "C" fn release<T>(p: Raw) {
            contained(|| drop(Box::from_raw(p.cast::<T>())))
        }
        Self { data: Box::into_raw(Box::new(t)).cast(), release: release::<T> }
    }
}

pub(super) struct Target {
    ptr: Raw,
    post: unsafe extern "C" fn(Raw, u32, Job),
    release: unsafe extern "C" fn(Raw),
}

// The C ABI permits post and release from any thread. Rust ownership serializes release after posts.
unsafe impl Send for Target {}
unsafe impl Sync for Target {}

impl Target {
    pub(super) fn new(c: Call<'_>, ptr: Raw) -> Option<Self> {
        (!ptr.is_null()).then(|| Self { ptr, post: c.api.post, release: c.api.release })
    }

    #[cfg(test)]
    pub(super) fn to(ptr: Raw, post: unsafe extern "C" fn(Raw, u32, Job), release: unsafe extern "C" fn(Raw)) -> Self {
        Self { ptr, post, release }
    }

    pub(super) fn send<F>(&self, method: u32, f: F)
    where
        F: for<'a> FnOnce(Call<'a>) -> Result<Value<'a>> + Send + 'static,
    {
        unsafe extern "C" fn run<F>(p: Raw, api: *const Api, raw: Raw) -> Handle
        where
            F: for<'a> FnOnce(Call<'a>) -> Result<Value<'a>>,
        {
            let f = Box::from_raw(p.cast::<F>());
            super::invoke(api, raw, *f)
        }
        let job = Job { payload: Owned::new(f), run: run::<F> };
        unsafe { (self.post)(self.ptr, method, job) }
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        unsafe { (self.release)(self.ptr) }
    }
}
