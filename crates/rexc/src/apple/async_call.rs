use std::ffi::c_void;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use super::rexc_core::{rexc_apple_task_cancel, rexc_apple_task_release};
use super::status::{error_from_status, REXC_OK};
use crate::codec::Decode;
use crate::{Error, Result};

// MARK: - Async calls

pub(super) struct Shared<R> {
    state: Mutex<State<R>>,
    /// Reads the result's bytes: a platform object's or a buffer's reference is adopted then, inside the completion.
    decode: fn(&[u8]) -> Result<R>,
}

impl<R> Shared<R> {
    pub(super) fn new(decode: fn(&[u8]) -> Result<R>) -> Arc<Self> {
        Arc::new(Shared { state: Mutex::new(State { result: None, waker: None }), decode })
    }

    pub(super) fn new_direct() -> Arc<Self> {
        fn unused<R>(_bytes: &[u8]) -> Result<R> {
            unreachable!("direct main-actor call completes directly")
        }
        Arc::new(Shared { state: Mutex::new(State { result: None, waker: None }), decode: unused::<R> })
    }

    pub(super) fn complete_direct(&self, result: Result<R>) {
        let waker = {
            let mut state = self.state.lock().unwrap();
            state.result = Some(result);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

struct State<R> {
    result: Option<Result<R>>,
    waker: Option<Waker>,
}

/// Swift completed the call. The result is decoded here, so what it gives (a platform object's retain, a buffer's
/// reference) is adopted at once: a result nobody awaits is dropped like any value and leaks nothing.
pub(super) extern "C" fn complete<R>(context: *mut c_void, status: i32, ptr: *const u8, len: usize) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = unsafe { Arc::from_raw(context as *const Shared<R>) };
        let bytes: &[u8] = if ptr.is_null() || len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(ptr, len) } };
        let result = crate::error::catch_panic(|| {
            if status == REXC_OK { (shared.decode)(bytes) } else { Err(error_from_status(status, bytes)) }
        });
        let waker = {
            let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            state.result = Some(result);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }));
}

enum AsyncInner<R> {
    Ready(Option<Result<R>>),
    Local(crate::BoxFuture<R>),
    Remote {
        shared: Arc<Shared<R>>,
        /// The Swift task, or null when the arguments didn't decode, on_main, or already released.
        handle: *mut c_void,
        /// Ends the Swift task (`call_async`'s): kept with the call, so only a build that calls Swift references Swift's
        /// symbols.
        end_task: Option<fn(*mut c_void, bool)>,
    },
}

/// The future of an async Swift member. Dropping it before it completes cancels the Swift task.
pub struct AsyncCall<R> {
    inner: AsyncInner<R>,
    _result: PhantomData<fn() -> R>,
}

impl<R> AsyncCall<R> {
    pub(super) fn remote(
        shared: Arc<Shared<R>>,
        handle: *mut c_void,
        end_task: Option<fn(*mut c_void, bool)>,
    ) -> Self {
        AsyncCall { inner: AsyncInner::Remote { shared, handle, end_task }, _result: PhantomData }
    }
}

impl<R: Send + 'static> AsyncCall<R> {
    /// A call that Rust answers with `future`, such as a mock module's.
    pub fn from_future(future: impl Future<Output = Result<R>> + Send + 'static) -> AsyncCall<R> {
        AsyncCall { inner: AsyncInner::Local(Box::pin(future)), _result: PhantomData }
    }

    /// A call that has already finished with `result`.
    #[inline]
    pub fn ready(result: Result<R>) -> AsyncCall<R> {
        AsyncCall { inner: AsyncInner::Ready(Some(result)), _result: PhantomData }
    }
}

unsafe impl<R: Send> Send for AsyncCall<R> {}
impl<R> Unpin for AsyncCall<R> {}

impl<R: Decode> Future for AsyncCall<R> {
    type Output = Result<R>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        match &mut this.inner {
            AsyncInner::Ready(result) => Poll::Ready(result.take().unwrap_or_else(|| {
                Err(Error::new("ERR_REXC_POLLED_AFTER_COMPLETION", "an AsyncCall was polled after it completed"))
            })),
            AsyncInner::Local(local) => local.as_mut().poll(cx),
            AsyncInner::Remote { shared, handle, end_task } => {
                let result = {
                    let mut state = shared.state.lock().unwrap();
                    match state.result.take() {
                        Some(result) => result,
                        None => {
                            state.waker = Some(cx.waker().clone());
                            return Poll::Pending;
                        }
                    }
                };
                if !handle.is_null() {
                    if let Some(end) = end_task.take() {
                        end(*handle, true);
                    }
                    *handle = std::ptr::null_mut();
                }
                Poll::Ready(result)
            }
        }
    }
}

impl<R> AsyncCall<R> {
    /// True once Swift has completed the call.
    pub fn is_complete(&self) -> bool {
        match &self.inner {
            AsyncInner::Ready(r) => r.is_some(),
            AsyncInner::Local(_) => false,
            AsyncInner::Remote { shared, .. } => shared.state.lock().unwrap().result.is_some(),
        }
    }
}

impl<R> Drop for AsyncCall<R> {
    fn drop(&mut self) {
        if let AsyncInner::Remote { shared, handle, end_task } = &mut self.inner {
            let Some(end_task) = *end_task else { return };
            if handle.is_null() {
                return;
            }
            let finished = shared.state.lock().unwrap().result.is_some();
            end_task(*handle, finished);
        }
    }
}

/// Cancels a Swift task unless it `finished`, then releases it.
pub(super) fn end_task(handle: *mut c_void, finished: bool) {
    unsafe {
        if !finished {
            rexc_apple_task_cancel(handle);
        }
        rexc_apple_task_release(handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Undecodable;

    fn decode(_bytes: &[u8]) -> Result<Undecodable> {
        panic!("a decoder's bug")
    }

    #[test]
    fn a_result_whose_decoding_panics_fails_the_call_instead_of_leaving_it_waiting() {
        let shared = Shared::new(decode);
        complete::<Undecodable>(Arc::into_raw(shared.clone()) as *mut c_void, REXC_OK, std::ptr::null(), 0);
        let error = shared.state.lock().unwrap().result.take().expect("the call was answered").err().unwrap();
        assert_eq!((&*error.code, &*error.message), ("ERR_REXC_PANIC", "a decoder's bug"));
    }
}
