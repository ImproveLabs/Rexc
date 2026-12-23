//! Rust closures for function-typed parameters: `@Rexc fun onKey(handler: (KeyEvent) -> Boolean)`
//! takes a [`Closure`], and Kotlin receives the same plain `(KeyEvent) -> Boolean` it receives for a
//! JavaScript function.
//!
//! When Kotlin invokes the lambda, the closure runs inline on that thread: Kotlin writes the
//! arguments to the thread's binary buffer with the parameter's converters, librexc-core calls
//! [`call`] with them, and the result goes back on the same buffer. No thread hop, no latch.
//!
//! Lifetime: Rust holds the [`Closure`]; every Kotlin lambda made from it holds the closure too.
//! Dropping the `Closure` revokes it: a lambda Kotlin kept then throws `ERR_REXC_CLOSURE_DROPPED`
//! (a call already running finishes first). [`Closure::detach`] hands it to Kotlin instead: it lives
//! until Kotlin drops the last lambda, collected by the garbage collector. Either way the boxed Rust
//! closure is dropped exactly once, when nothing can call it any more.

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{c_void, CString};
use std::marker::PhantomData;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{fence, AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context as TaskContext, Poll, Wake, Waker};

use super::sys::{rexc_api, rexc_closure, rexc_error, REXC_PENDING};
use super::Host;
use crate::closure::{AsyncCallable, BorrowingCallable, BoxFuture, Callable, ClosureArgs};
use crate::codec::{Encode, Reader, Writer};
use crate::{Args, Error, ErrorKind, Result};

/// A Rust closure for a parameter of Kotlin type `(A...) -> R`. See the module docs for its lifetime.
pub struct Closure<A: ClosureArgs, R> {
    /// The closure librexc-core holds for Kotlin; `None` for one that only Rust calls (a mock build's).
    native: Option<Native>,
    body: Arc<dyn SyncBodyTrait<A, R>>,
    _types: PhantomData<fn(A) -> R>,
}

#[derive(Clone, Copy)]
struct Native {
    api: &'static rexc_api,
    raw: *mut rexc_closure,
}

unsafe impl<A: ClosureArgs, R> Send for Closure<A, R> {}
unsafe impl<A: ClosureArgs, R> Sync for Closure<A, R> {}

/// A closure body, shared directly by its Rust owner and librexc-core, and whether the owner revoked it.
struct Body<F> {
    api: Option<&'static rexc_api>,
    revoked: AtomicBool,
    function: F,
}

impl<F> Body<F> {
    #[inline]
    fn new(api: Option<&'static rexc_api>, function: F) -> Arc<Self> {
        Arc::new(Body { api, revoked: AtomicBool::new(false), function })
    }

    /// The function, unless the owner revoked it.
    #[inline]
    fn live(&self) -> Result<&F> {
        if self.revoked.load(Ordering::Acquire) {
            Err(dropped())
        } else {
            Ok(&self.function)
        }
    }

    #[inline]
    fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }
}

trait SyncBodyTrait<A: ClosureArgs, R>: Send + Sync {
    fn call(&self, args: A::Given<'_>) -> Result<R>;
    fn revoke(&self);
    fn is_revoked(&self) -> bool;
}

impl<A: ClosureArgs, R: Encode + 'static, F: for<'a> Fn(A::Given<'a>) -> Result<R> + Send + Sync + 'static>
    SyncBodyTrait<A, R> for Body<F>
{
    #[inline]
    fn call(&self, args: A::Given<'_>) -> Result<R> {
        (self.live()?)(args)
    }

    #[inline]
    fn revoke(&self) {
        Body::revoke(self);
    }

    #[inline]
    fn is_revoked(&self) -> bool {
        self.revoked.load(Ordering::Acquire)
    }
}

/// A primitive call of a closure whose types are not all JVM primitives: Kotlin never makes one, as the manifests agree.
#[cold]
fn not_primitive() -> Error {
    Error::new("ERR_REXC_CLOSURE", "the closure's arguments or result are not all JVM primitives")
}

#[cold]
fn dropped() -> Error {
    Error::with_kind(ErrorKind::ClosureDropped, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure was dropped by its owner")
}

unsafe extern "C" fn drop_body<F>(ctx: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        drop(Arc::from_raw(ctx as *const Body<F>));
    }));
}

/// Runs `body` on a copy of `bytes` in memory that this thread keeps.
fn with_copy<T>(bytes: &[u8], body: impl FnOnce(&[u8]) -> T) -> T {
    thread_local! {
        static COPY: Cell<Vec<u8>> = const { Cell::new(Vec::new()) };
    }
    // A call inside this one finds it empty, and copies into memory of its own.
    let mut copy = COPY.take();
    copy.clear();
    copy.extend_from_slice(bytes);
    let result = body(&copy);
    COPY.set(copy);
    result
}

impl<A: ClosureArgs, R: Encode + 'static> Closure<A, R> {
    /// A closure from a Rust function of the closure's arguments that can't fail, on the process's host
    /// (`rexc::android::init`). Panics when there is no host yet: use [`Closure::new_in`] with one. With `rexc`'s
    /// `mock` feature it needs no host: only Rust calls it ([`Closure::call`]).
    pub fn new<F: Callable<A, R>>(function: F) -> Self {
        Self::from_fn(move |args| Ok(function.call_with(args)))
    }

    /// A closure from a Rust function that can fail: its error is what the Kotlin lambda throws.
    pub fn try_new<F: Callable<A, Result<R>>>(function: F) -> Self {
        Self::from_fn(move |args| function.call_with(args))
    }

    /// As [`Closure::new`], from a function that borrows the arguments the declaration borrows (`&[u8]`, `&str`): they
    /// are valid for the call and are not copied out of the memory they came in, but for one copy of what crosses on the
    /// thread's buffer, which a call back into Kotlin reuses.
    pub fn borrowing<F: BorrowingCallable<A, R>>(function: F) -> Self {
        Self::from_fn(move |args| Ok(function.call_borrowing(args)))
    }

    /// As [`Closure::borrowing`], from a function that can fail.
    pub fn try_borrowing<F: BorrowingCallable<A, Result<R>>>(function: F) -> Self {
        Self::from_fn(move |args| function.call_borrowing(args))
    }

    pub fn borrowing_in<F: BorrowingCallable<A, R>>(host: &Host, function: F) -> Self {
        Self::make(host, move |args| Ok(function.call_borrowing(args)))
    }

    pub fn try_borrowing_in<F: BorrowingCallable<A, Result<R>>>(host: &Host, function: F) -> Self {
        Self::make(host, move |args| function.call_borrowing(args))
    }

    pub fn new_in<F: Callable<A, R>>(host: &Host, function: F) -> Self {
        Self::make(host, move |args| Ok(function.call_with(args)))
    }

    pub fn try_new_in<F: Callable<A, Result<R>>>(host: &Host, function: F) -> Self {
        Self::make(host, move |args| function.call_with(args))
    }

    #[cfg(not(feature = "mock"))]
    fn from_fn<F: for<'a> Fn(A::Given<'a>) -> Result<R> + Send + Sync + 'static>(function: F) -> Self {
        Self::make(&super::host().unwrap_or_else(|error| panic!("{error}")), function)
    }

    /// With `mock`, the generated API calls mocks, never Kotlin: the closure stays in Rust.
    #[cfg(feature = "mock")]
    fn from_fn<F: for<'a> Fn(A::Given<'a>) -> Result<R> + Send + Sync + 'static>(function: F) -> Self {
        Closure { native: None, body: Body::new(None, function), _types: PhantomData }
    }

    /// Calls the closure from Rust, as Kotlin would (a mock module calls the closures it is given so): its result,
    /// or `ERR_REXC_CLOSURE_DROPPED` once it was revoked.
    #[inline]
    pub fn call(&self, arguments: A::Given<'_>) -> Result<R> {
        self.body.call(arguments)
    }

    fn make<F: for<'a> Fn(A::Given<'a>) -> Result<R> + Send + Sync + 'static>(host: &Host, function: F) -> Self {
        let body = Body::new(Some(host.api), function);
        let native = Self::register(host, body.clone());
        Closure { native: Some(native), body, _types: PhantomData }
    }

    fn register<F: for<'a> Fn(A::Given<'a>) -> Result<R> + Send + Sync + 'static>(
        host: &Host,
        body: Arc<Body<F>>,
    ) -> Native {
        unsafe extern "C" fn call<A: ClosureArgs, R: Encode, F: for<'a> Fn(A::Given<'a>) -> Result<R> + Send + Sync>(
            ctx: *mut c_void,
            data: *const u8,
            len: usize,
            error: *mut *mut rexc_error,
        ) -> i64 {
            let body = &*(ctx as *const Body<F>);
            let api = body.api.unwrap_unchecked();
            let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<R> {
                let bytes = if len == 0 { &[][..] } else { std::slice::from_raw_parts(data, len) };
                let run = |bytes: &[u8]| A::decode_with(&mut Reader::new(bytes), |args| (body.live()?)(args))?;
                // The closure may call back into Kotlin, which reuses the thread's buffer: owned arguments are out of it
                // by then, and borrowed ones need a copy. Arguments too large for it came in memory of their own.
                if A::BORROWS && std::ptr::eq(data, (api.buffer)(&mut 0)) {
                    with_copy(bytes, run)
                } else {
                    run(bytes)
                }
            }));
            let failure = match outcome {
                Ok(Ok(result)) => {
                    let mut capacity = 0usize;
                    let buffer = (api.buffer)(&mut capacity);
                    let mut writer = Writer::fixed(buffer, capacity);
                    result.encode(&mut writer);
                    if !writer.overflowed() {
                        return writer.position() as i64;
                    }
                    Error::new("ERR_REXC_RESULT_TOO_LARGE", "the closure's result does not fit the binary buffer")
                }
                Ok(Err(decode)) => decode,
                Err(panic) => Error::new("ERR_REXC_PANIC", crate::panic_message(&*panic)),
            };
            report(api, error, failure)
        }
        /// The primitive path: a Kotlin lambda of a `fun interface` whose types are all JVM primitives calls this, with
        /// its arguments in slots and nothing on the buffer (rexc_android.h, rexc_closure_slots_fn).
        unsafe extern "C" fn call_slots<
            A: ClosureArgs,
            R: Encode,
            F: for<'a> Fn(A::Given<'a>) -> Result<R> + Send + Sync,
        >(
            ctx: *mut c_void,
            slots: *const i64,
            out: *mut i64,
            error: *mut *mut rexc_error,
        ) -> i32 {
            let body = &*(ctx as *const Body<F>);
            let api = body.api.unwrap_unchecked();
            let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<i64> {
                let slots = &*(slots as *const [i64; crate::MAX_CLOSURE_ARGUMENTS]);
                let result = A::slots_with(slots, |args| (body.live()?)(args)).ok_or_else(not_primitive)??;
                result.to_slot().ok_or_else(not_primitive)
            }));
            let failure = match outcome {
                Ok(Ok(slot)) => {
                    *out = slot;
                    return 0;
                }
                Ok(Err(failure)) => failure,
                Err(panic) => Error::new("ERR_REXC_PANIC", crate::panic_message(&*panic)),
            };
            report(api, error, failure) as i32
        }

        let api = host.api;
        let ctx = Arc::into_raw(body) as *mut c_void;
        let raw =
            unsafe { (api.closure_new_slots)(ctx, call::<A, R, F>, call_slots::<A, R, F>, drop_body::<F>) };
        Native { api, raw }
    }
}

impl<A: ClosureArgs, R> Closure<A, R> {
    /// Leaves the closure to Kotlin: it stays callable until Kotlin drops the last lambda made from
    /// it, then it is dropped (on the thread that let go last, such as the collector's).
    /// In a `mock` build, where Kotlin holds nothing, it stays callable for every [`HeldClosure`] a mock keeps.
    pub fn detach(self) {
        if let Some(native) = self.native {
            unsafe { (native.api.closure_release)(native.raw, 0) };
        }
        // Not revoked: Kotlin's lambdas (or a mock's held references) keep calling the body, which
        // librexc-core's context and the holders own now.
        let this = std::mem::ManuallyDrop::new(self);
        drop(unsafe { std::ptr::read(&this.body) });
    }

    /// Revokes the closure now, as dropping it does: a later call from Kotlin or Rust fails with
    /// `ERR_REXC_CLOSURE_DROPPED`.
    pub fn revoke(&self) {
        self.body.revoke();
    }

    /// A reference to the closure as Kotlin holds one: what a mock keeps to call the closure later, from
    /// any thread, after the member that received it returned. See [`HeldClosure`].
    pub fn hold(&self) -> HeldClosure<A, R> {
        HeldClosure { body: self.body.clone() }
    }
}

/// What a module holds of a [`Closure`] it received, as a value a test can keep: [`Closure::hold`] makes
/// one, and a mock stores it to call the closure later, on any thread, as Kotlin would after the member
/// returned.
///
/// It sees what Kotlin sees. While the owner keeps the `Closure`, [`HeldClosure::call`] runs it. Once the
/// owner drops or revokes it, a call fails with `ERR_REXC_CLOSURE_DROPPED`. After [`Closure::detach`] it
/// stays callable until the last holder lets go: dropping every `HeldClosure` (and every lambda Kotlin
/// holds) drops the Rust function, as the collector freeing the last lambda does. Each clone is one more
/// holder.
pub struct HeldClosure<A: ClosureArgs, R> {
    body: Arc<dyn SyncBodyTrait<A, R>>,
}

impl<A: ClosureArgs, R> HeldClosure<A, R> {
    /// Calls the closure with its arguments as a tuple, on this thread: its result, or
    /// `ERR_REXC_CLOSURE_DROPPED` once its owner dropped or revoked it.
    #[inline]
    pub fn call(&self, arguments: A::Given<'_>) -> Result<R> {
        self.body.call(arguments)
    }

    /// Whether the owner dropped or revoked the closure, so every call fails.
    #[inline]
    pub fn is_revoked(&self) -> bool {
        self.body.is_revoked()
    }
}

impl<A: ClosureArgs, R> Clone for HeldClosure<A, R> {
    fn clone(&self) -> Self {
        HeldClosure { body: self.body.clone() }
    }
}

impl<A: ClosureArgs, R> Drop for Closure<A, R> {
    fn drop(&mut self) {
        self.revoke();
        if let Some(native) = self.native {
            unsafe { (native.api.closure_release)(native.raw, 1) };
        }
    }
}

/// What a call argument of a function-typed parameter (shape code `f`) carries: a [`Closure`] or an
/// [`AsyncClosure`]. Null for one that only Rust calls (a `mock` build's), which no Kotlin call receives.
pub trait ClosureArg {
    fn raw_closure(&self) -> *mut c_void;
}

impl<A: ClosureArgs, R> ClosureArg for Closure<A, R> {
    #[inline]
    fn raw_closure(&self) -> *mut c_void {
        self.native.map_or(std::ptr::null_mut(), |native| native.raw as *mut c_void)
    }
}

impl<A, R> ClosureArg for AsyncClosure<A, R> {
    #[inline]
    fn raw_closure(&self) -> *mut c_void {
        self.native.map_or(std::ptr::null_mut(), |native| native.raw as *mut c_void)
    }
}

#[cold]
fn panic_error(panic: Box<dyn std::any::Any + Send>) -> Error {
    Error::new("ERR_REXC_PANIC", crate::panic_message(&*panic))
}

#[cold]
unsafe fn report(api: &rexc_api, error: *mut *mut rexc_error, failure: Error) -> i64 {
    let code = CString::new(failure.code.replace('\0', "?")).unwrap();
    let message = CString::new(failure.message.replace('\0', "?")).unwrap();
    *error = (api.error_new)(code.as_ptr(), message.as_ptr());
    -1
}

trait AsyncBodyTrait<A, R>: Send + Sync {
    fn call(&self, args: A) -> BoxFuture<R>;
    fn revoke(&self);
    fn is_revoked(&self) -> bool;
}

impl<A: Args, R: Encode + Send + 'static, F: AsyncCallable<A, R>> AsyncBodyTrait<A, R> for Body<F> {
    fn call(&self, args: A) -> BoxFuture<R> {
        match self.live() {
            Ok(function) => function.start_with(args),
            Err(error) => Box::pin(std::future::ready(Err(error))),
        }
    }

    #[inline]
    fn revoke(&self) {
        Body::revoke(self);
    }

    #[inline]
    fn is_revoked(&self) -> bool {
        self.revoked.load(Ordering::Acquire)
    }
}

/// A Rust async closure for a parameter of Kotlin type `suspend (A...) -> R` or `(A...) -> Promise<R>`.
///
/// When Kotlin invokes the lambda, the closure is called inline and its future is polled once on that
/// thread. Ready: Kotlin gets the result without suspending. Pending: the future is polled again on
/// whichever thread wakes it (no executor), and Kotlin resumes when it settles. Cancelling the Kotlin
/// coroutine drops the future; the future returning [`Error::cancelled`] cancels the coroutine (or
/// rejects the promise with a `CancellationException`). Lifetime as for [`Closure`]: dropping this
/// revokes the lambda for new calls, while calls already pending run to the end and settle.
pub struct AsyncClosure<A, R> {
    /// As [`Closure`]'s: `None` for one that only Rust calls.
    native: Option<Native>,
    body: Arc<dyn AsyncBodyTrait<A, R>>,
    _types: PhantomData<fn(A) -> R>,
}

unsafe impl<A, R> Send for AsyncClosure<A, R> {}
unsafe impl<A, R> Sync for AsyncClosure<A, R> {}

/// A pending call's future, polled where it is woken.
struct Task<R> {
    api: &'static rexc_api,
    call: i64,
    future: Mutex<Option<BoxFuture<R>>>,
    /// A wake or a cancel arrived that no holder of `future` has seen yet.
    notified: AtomicBool,
    cancelled: AtomicBool,
}

/// What one look at a [`Task`]'s future came to. A future that is done comes out of the task here, and is dropped
/// after the lock is released: until then it holds its waker, which holds the task.
enum Step<R> {
    Pending,
    Cancelled(#[allow(dead_code)] Option<BoxFuture<R>>),
    Ready(Option<BoxFuture<R>>, Result<R>),
}

trait Cancel: Send + Sync {
    fn cancel(&self);
}

/// Pending async closure calls by the core's call id, for cancellation from Kotlin. Whoever takes a call out of here
/// settles it, so it is settled exactly once, whichever of its last poll and a cancel comes first.
fn pending() -> &'static Mutex<HashMap<i64, Arc<dyn Cancel>>> {
    static PENDING: OnceLock<Mutex<HashMap<i64, Arc<dyn Cancel>>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Async closure calls still pending: for tests.
pub fn pending_async_calls() -> usize {
    pending().lock().unwrap_or_else(|e| e.into_inner()).len()
}

impl<R: Encode + Send + 'static> Task<R> {
    /// Polls until the future is pending with no wake left unseen, ready or cancelled. Only one thread holds the
    /// future at a time: a wake or a cancel that finds it held leaves a note, and the holder looks again once it let
    /// go. With `inline`, a ready outcome is returned instead of settled through `closure_settle`.
    fn run(self: &Arc<Self>, inline: bool) -> Option<Result<R>> {
        self.notified.store(true, Ordering::Release);
        loop {
            // Pairs with the fence below: either the holder sees the note, or this sees the lock free.
            fence(Ordering::SeqCst);
            let Ok(mut slot) = self.future.try_lock() else { return None };
            let step = self.step(&mut slot);
            drop(slot);
            if let Step::Ready(future, output) = step {
                drop(future);
                if pending().lock().unwrap_or_else(|e| e.into_inner()).remove(&self.call).is_none() {
                    return None; // Cancelled, which settled it.
                }
                if inline {
                    return Some(output);
                }
                settle(self.api, self.call, output);
                return None;
            }
            drop(step);
            fence(Ordering::SeqCst);
            if !self.notified.load(Ordering::Acquire) {
                return None;
            }
        }
    }

    /// Handles the note left for the holder of `slot`: drops the future if the call was cancelled, else polls it.
    fn step(self: &Arc<Self>, slot: &mut Option<BoxFuture<R>>) -> Step<R> {
        if !self.notified.swap(false, Ordering::AcqRel) {
            return Step::Pending;
        }
        if self.cancelled.load(Ordering::Acquire) {
            return Step::Cancelled(slot.take());
        }
        let Some(future) = slot.as_mut() else { return Step::Pending };
        let waker = Waker::from(self.clone());
        match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(&mut TaskContext::from_waker(&waker)))) {
            Ok(Poll::Pending) => Step::Pending,
            Ok(Poll::Ready(output)) => Step::Ready(slot.take(), output),
            Err(panic) => Step::Ready(slot.take(), Err(panic_error(panic))),
        }
    }
}

impl<R: Encode + Send + 'static> Wake for Task<R> {
    fn wake(self: Arc<Self>) {
        self.run(false);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.run(false);
    }
}

impl<R: Encode + Send + 'static> Cancel for Task<R> {
    /// Called once, by whoever took the call out of [`pending`]: drops the future, or leaves that to the thread
    /// polling it right now, and settles the call, which lets Kotlin forget it.
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.notified.store(true, Ordering::Release);
        fence(Ordering::SeqCst);
        let future = self.future.try_lock().ok().and_then(|mut slot| slot.take());
        settle::<R>(self.api, self.call, Err(Error::cancelled("the Kotlin coroutine waiting for it was cancelled")));
        drop(future);
    }
}

/// Hands the outcome of a pending call to Kotlin: any size, encoded into TLS scratch memory.
fn settle<R: Encode>(api: &rexc_api, call: i64, output: Result<R>) {
    match output {
        Ok(value) => {
            Writer::with_tls_scratch(|writer| {
                value.encode(writer);
                let bytes = writer.bytes();
                unsafe { (api.closure_settle)(call, 1, bytes.as_ptr(), bytes.len(), std::ptr::null(), std::ptr::null()) };
            });
        }
        Err(failure) => {
            let code = CString::new(failure.code.replace('\0', "?")).unwrap();
            let message = CString::new(failure.message.replace('\0', "?")).unwrap();
            unsafe { (api.closure_settle)(call, 0, std::ptr::null(), 0, code.as_ptr(), message.as_ptr()) };
        }
    }
}

impl<A: Args, R: Encode + Send + 'static> AsyncClosure<A, R> {
    /// An async closure from a Rust async function of the closure's arguments, on the process's host
    /// (`rexc::android::init`). Panics when there is no host yet: use [`AsyncClosure::new_in`] with one.
    /// With `rexc`'s `mock` feature it needs no host: only Rust calls it ([`AsyncClosure::call`]).
    pub fn new<F: AsyncCallable<A, R>>(function: F) -> Self {
        #[cfg(feature = "mock")]
        return AsyncClosure { native: None, body: Body::new(None, function), _types: PhantomData };
        #[cfg(not(feature = "mock"))]
        Self::make(&super::host().unwrap_or_else(|error| panic!("{error}")), function)
    }

    pub fn new_in<F: AsyncCallable<A, R>>(host: &Host, function: F) -> Self {
        Self::make(host, function)
    }

    /// Calls the closure from Rust, as Kotlin would: its future, or `ERR_REXC_CLOSURE_DROPPED` once it was revoked.
    #[inline]
    pub fn call(&self, arguments: A) -> BoxFuture<R> {
        self.body.call(arguments)
    }

    fn make<F: AsyncCallable<A, R>>(host: &Host, function: F) -> Self {
        unsafe extern "C" fn start<A: Args, R: Encode + Send + 'static, F: AsyncCallable<A, R>>(
            ctx: *mut c_void,
            data: *const u8,
            len: usize,
            call: i64,
            error: *mut *mut rexc_error,
        ) -> i64 {
            let body = &*(ctx as *const Body<F>);
            let api = body.api.unwrap_unchecked();
            let started = catch_unwind(AssertUnwindSafe(|| -> Result<F::Future> {
                let args = {
                    let bytes = if len == 0 { &[][..] } else { std::slice::from_raw_parts(data, len) };
                    A::decode_args(&mut Reader::new(bytes))?
                };
                Ok(body.live()?.call_async(args))
            }));
            let future = match started {
                Ok(Ok(future)) => future,
                Ok(Err(failure)) => return report(api, error, failure),
                Err(panic) => return report(api, error, panic_error(panic)),
            };
            let boxed: BoxFuture<R> = Box::pin(future);
            let task = Arc::new(Task {
                api,
                call,
                future: Mutex::new(Some(boxed)),
                notified: AtomicBool::new(false),
                cancelled: AtomicBool::new(false),
            });
            pending().lock().unwrap_or_else(|e| e.into_inner()).insert(call, task.clone());
            match task.run(true) {
                None => REXC_PENDING,
                Some(Ok(value)) => {
                    let mut capacity = 0usize;
                    let buffer = (api.buffer)(&mut capacity);
                    let mut writer = Writer::spilling(buffer, capacity);
                    value.encode(&mut writer);
                    match writer.spilled() {
                        None => writer.position() as i64,
                        Some(spilled) => {
                            (api.closure_settle)(
                                call,
                                1,
                                spilled.as_ptr(),
                                spilled.len(),
                                std::ptr::null(),
                                std::ptr::null(),
                            );
                            REXC_PENDING
                        }
                    }
                }
                Some(Err(failure)) => {
                    settle::<R>(api, call, Err(failure));
                    REXC_PENDING
                }
            }
        }
        unsafe extern "C" fn cancel(_: *mut c_void, call: i64) {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                let task = pending().lock().unwrap_or_else(|e| e.into_inner()).remove(&call);
                if let Some(task) = task {
                    task.cancel();
                }
            }));
        }

        let api = host.api;
        let body = Body::new(Some(api), function);
        let ctx = Arc::into_raw(body.clone()) as *mut c_void;
        let raw = unsafe { (api.async_closure_new)(ctx, start::<A, R, F>, cancel, drop_body::<F>) };
        AsyncClosure { native: Some(Native { api, raw }), body, _types: PhantomData }
    }
}

impl<A, R> AsyncClosure<A, R> {
    /// As [`Closure::detach`].
    pub fn detach(self) {
        if let Some(native) = self.native {
            unsafe { (native.api.closure_release)(native.raw, 0) };
        }
        let this = std::mem::ManuallyDrop::new(self);
        drop(unsafe { std::ptr::read(&this.body) });
    }

    /// As [`Closure::revoke`].
    pub fn revoke(&self) {
        self.body.revoke();
    }

    /// As [`Closure::hold`]: see [`HeldAsyncClosure`].
    pub fn hold(&self) -> HeldAsyncClosure<A, R> {
        HeldAsyncClosure { body: self.body.clone() }
    }
}

/// What a module holds of an [`AsyncClosure`], as [`HeldClosure`] is for a [`Closure`]:
/// [`AsyncClosure::hold`] makes one, with the same lifetime rules.
pub struct HeldAsyncClosure<A, R> {
    body: Arc<dyn AsyncBodyTrait<A, R>>,
}

impl<A, R: Send + 'static> HeldAsyncClosure<A, R> {
    /// Starts the closure with its arguments as a tuple: its future, or `ERR_REXC_CLOSURE_DROPPED` once
    /// its owner dropped or revoked it.
    pub fn call(&self, arguments: A) -> BoxFuture<R> {
        self.body.call(arguments)
    }

    /// Whether the owner dropped or revoked the closure, so every call fails.
    pub fn is_revoked(&self) -> bool {
        self.body.is_revoked()
    }
}

impl<A, R> Clone for HeldAsyncClosure<A, R> {
    fn clone(&self) -> Self {
        HeldAsyncClosure { body: self.body.clone() }
    }
}

impl<A, R> Drop for AsyncClosure<A, R> {
    fn drop(&mut self) {
        self.revoke();
        if let Some(native) = self.native {
            unsafe { (native.api.closure_release)(native.raw, 1) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::mem::MaybeUninit;
    use std::pin::Pin;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Barrier;

    static SETTLED: AtomicUsize = AtomicUsize::new(0);
    static LIVE: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn count_settled(
        _: i64,
        _: i32,
        _: *const u8,
        _: usize,
        _: *const std::ffi::c_char,
        _: *const std::ffi::c_char,
    ) {
        SETTLED.fetch_add(1, Ordering::SeqCst);
    }

    /// The core's table with `closure_settle` counted; the test calls nothing else of it.
    fn api() -> &'static rexc_api {
        extern "C" fn unexpected() {
            std::process::abort()
        }
        let api = Box::leak(Box::new(MaybeUninit::<rexc_api>::uninit()));
        let words = api.as_mut_ptr().cast::<usize>();
        for word in 0..std::mem::size_of::<rexc_api>() / std::mem::size_of::<usize>() {
            unsafe { words.add(word).write(unexpected as *const () as usize) };
        }
        unsafe {
            (&raw mut (*api.as_mut_ptr()).closure_settle).write(count_settled);
            api.assume_init_ref()
        }
    }

    /// Ready once told so; counted while it lives.
    struct Gate(Arc<(AtomicBool, Mutex<Option<Waker>>)>);

    impl Future for Gate {
        type Output = Result<i32>;
        fn poll(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<Self::Output> {
            *self.0 .1.lock().unwrap() = Some(context.waker().clone());
            if self.0 .0.load(Ordering::SeqCst) {
                return Poll::Ready(Ok(1));
            }
            Poll::Pending
        }
    }

    impl Drop for Gate {
        fn drop(&mut self) {
            LIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// The first poll, the wake that makes the future ready and Kotlin's cancel, each on its own thread at once.
    /// Whatever their order, the call is settled once and its future is gone. It guards the fences in `run` and `cancel`:
    /// without them a wake or a cancel that finds the future being polled could be lost, though too rarely to see here.
    #[test]
    fn a_call_polled_woken_and_cancelled_at_once_settles_once_and_leaves_nothing() {
        const ROUNDS: usize = 20_000;
        let api = api();
        for cancels in [false, true] {
            let turn = Barrier::new(3);
            let shared: Mutex<Option<(Arc<Task<i32>>, Arc<(AtomicBool, Mutex<Option<Waker>>)>)>> = Mutex::new(None);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    for _ in 0..ROUNDS {
                        turn.wait();
                        let gate = shared.lock().unwrap().as_ref().unwrap().1.clone();
                        gate.0.store(true, Ordering::SeqCst);
                        let waker = gate.1.lock().unwrap().take();
                        if let Some(waker) = waker {
                            waker.wake();
                        }
                        turn.wait();
                    }
                });
                scope.spawn(|| {
                    for _ in 0..ROUNDS {
                        turn.wait();
                        if cancels {
                            let call = shared.lock().unwrap().as_ref().unwrap().0.call;
                            let task = pending().lock().unwrap().remove(&call);
                            if let Some(task) = task {
                                task.cancel();
                            }
                        }
                        turn.wait();
                    }
                });
                for round in 0..ROUNDS {
                    let call = -1 - round as i64;
                    let gate = Arc::new((AtomicBool::new(false), Mutex::new(None)));
                    LIVE.fetch_add(1, Ordering::SeqCst);
                    let task = Arc::new(Task {
                        api,
                        call,
                        future: Mutex::new(Some(Box::pin(Gate(gate.clone())) as BoxFuture<i32>)),
                        notified: AtomicBool::new(false),
                        cancelled: AtomicBool::new(false),
                    });
                    pending().lock().unwrap().insert(call, task.clone());
                    SETTLED.store(0, Ordering::SeqCst);
                    *shared.lock().unwrap() = Some((task.clone(), gate));
                    turn.wait();
                    task.run(false);
                    turn.wait();
                    let left = (
                        SETTLED.load(Ordering::SeqCst),
                        LIVE.load(Ordering::SeqCst),
                        pending().lock().unwrap().contains_key(&call),
                    );
                    if left != (1, 0, false) {
                        // The other threads wait at the barrier for good if this one unwinds.
                        eprintln!("round {round}, cancels {cancels}: (settled, live, pending) = {left:?}");
                        std::process::exit(1);
                    }
                }
            });
        }
    }
}
