use std::ffi::{c_char, c_void, CStr};
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use super::sys::rexc_api;
use crate::codec::{Decode, Reader};
use crate::{Error, Result};

// --- Async --------------------------------------------------------------------------------------

/// What a started call has come to: the result, decoded when Kotlin completed the call.
pub(super) struct State<T> {
    pub(super) outcome: Option<Result<T>>,
    pub(super) waker: Option<Waker>,
}

pub(super) struct Shared<T> {
    pub(super) state: Mutex<State<T>>,
}

/// Kotlin completed the call. The result is decoded here, inside `nativeComplete`, while what it lends (a platform
/// object's or a `RexcBuffer`'s handle) is still valid: each decoded value holds a reference of its own, so a result
/// nobody awaits is dropped like any value and leaks nothing.
pub(super) unsafe extern "C" fn complete<T: Decode>(
    ctx: *mut c_void,
    ok: i32,
    data: *const u8,
    len: usize,
    code: *const c_char,
    message: *const c_char,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = Arc::from_raw(ctx as *const Shared<T>);
        let outcome = crate::error::catch_panic(|| {
            if ok != 0 {
                let bytes: &[u8] = if len == 0 { &[] } else { std::slice::from_raw_parts(data, len) };
                return T::decode(&mut Reader::new(bytes));
            }
            Err(Error::new(
                CStr::from_ptr(code).to_string_lossy().into_owned(),
                CStr::from_ptr(message).to_string_lossy().into_owned(),
            )
            .with_fields(super::error_fields(data, len)))
        });
        let waker = {
            let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            state.outcome = Some(outcome);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }));
}

pub(super) unsafe extern "C" fn release<T>(ctx: *mut c_void) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        drop(Arc::from_raw(ctx as *const Shared<T>));
    }));
}

/// A started async call. Await it for the result; drop it to cancel the Kotlin coroutine.
pub struct Pending<T> {
    pub(super) api: &'static rexc_api,
    pub(super) id: i64,
    pub(super) shared: Arc<Shared<T>>,
    pub(super) done: bool,
    pub(super) _result: PhantomData<fn() -> T>,
}

impl<T: Decode> Future for Pending<T> {
    type Output = Result<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let outcome = {
            let mut state = self.shared.state.lock().unwrap();
            match state.outcome.take() {
                Some(outcome) => outcome,
                None => {
                    state.waker = Some(cx.waker().clone());
                    return Poll::Pending;
                }
            }
        };
        self.done = true;
        Poll::Ready(outcome)
    }
}

impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        if !self.done {
            // Harmless if it already settled: the core forgets settled ids.
            unsafe { (self.api.cancel)(self.id) }
        }
    }
}

/// The future of an async member, started when the method was called (like a JavaScript promise). Dropping it
/// before it completes cancels the Kotlin coroutine.
pub struct AsyncCall<T> {
    pub(super) state: Option<Result<Pending<T>>>,
    /// A call that Rust answers (a mock's): its future, polled in place of Kotlin's result.
    pub(super) local: Option<crate::BoxFuture<T>>,
    /// A call that has already finished with `result`, avoiding `Box::pin`.
    pub(super) ready: Option<Result<T>>,
}

impl<T> Unpin for AsyncCall<T> {}

impl<T: Send + 'static> AsyncCall<T> {
    /// A call that Rust answers with `future`, such as a mock module's.
    pub fn from_future(future: impl Future<Output = Result<T>> + Send + 'static) -> AsyncCall<T> {
        AsyncCall { state: None, local: Some(Box::pin(future)), ready: None }
    }

    /// A call that has already finished with `result`.
    #[inline]
    pub fn ready(result: Result<T>) -> AsyncCall<T> {
        AsyncCall { state: None, local: None, ready: Some(result) }
    }
}

impl<T: Decode> Future for AsyncCall<T> {
    type Output = Result<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if let Some(result) = self.ready.take() {
            return Poll::Ready(result);
        }
        if let Some(local) = self.local.as_mut() {
            return local.as_mut().poll(cx);
        }
        match self.state.as_mut() {
            None => Poll::Ready(Err(Error::new(
                "ERR_REXC_POLLED_AFTER_COMPLETION",
                "an AsyncCall was polled after it completed",
            ))),
            Some(Err(_)) => match self.state.take() {
                Some(Err(error)) => Poll::Ready(Err(error)),
                _ => unreachable!(),
            },
            Some(Ok(pending)) => {
                let polled = Pin::new(pending).poll(cx);
                if polled.is_ready() {
                    self.state = None;
                }
                polled
            }
        }
    }
}

impl<T> Unpin for Pending<T> {}
