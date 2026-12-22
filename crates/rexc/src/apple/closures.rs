//! Rust closures that Swift calls: the closure parameters of `@Rexc` members.
//!
//! A generated method takes `&rexc::Closure<(A, B), R>` (or `&rexc::AsyncClosure`) for a Swift parameter of type
//! `(A, B) throws -> R` (or `async throws`). Swift calls the closure inline, on the thread that runs the member,
//! as often as it likes and for as long as it keeps it. Dropping the `Closure` revokes it: Swift's later calls get
//! the error `ERR_REXC_CLOSURE_DROPPED` and the closure is never called again, while the memory stays valid until
//! Swift lets go. A panic in the closure becomes the error `ERR_REXC_PANIC`.
use super::{CompleteFn, RexcBuf, REXC_DECODE_ERROR, REXC_ERROR, REXC_OK};
use crate::closure::{AsyncCallable, BoxFuture, Callable};
use crate::codec::{Encode, Reader, Writer};
use crate::{Args, Error, ErrorKind, Result};
use std::ffi::c_void;
use std::future::Future;
use std::marker::PhantomData;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::pin::Pin;
use std::sync::atomic::{fence, AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll, Wake, Waker};

/// The status of a call to a closure that its Rust owner dropped.
pub const REXC_DROPPED: i32 = 4;

type CallFn = extern "C" fn(*mut c_void, *const u8, usize, *mut RexcBuf) -> i32;
type AsyncFn = extern "C" fn(*mut c_void, *const u8, usize, *mut c_void, CompleteFn);
type DropFn = extern "C" fn(*mut c_void);
type RetainFn = extern "C" fn(*mut c_void);
type SlotsFn = extern "C" fn(*mut c_void, *const i64, *mut i64, *mut RexcBuf) -> i32;

extern "C" {
    fn malloc(size: usize) -> *mut c_void;
}

const REVOKED: usize = 1;
const DETACHED: usize = 2;
const ACTIVE_ONE: usize = 4;

struct ClosureSlot<F> {
    state: AtomicUsize,
    func: F,
}

struct CallGuard<'a> {
    state: Option<&'a AtomicUsize>,
}

impl Drop for CallGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        if let Some(state) = self.state {
            state.fetch_sub(ACTIVE_ONE, Ordering::Release);
        }
    }
}

impl<F> ClosureSlot<F> {
    #[inline]
    fn new(func: F) -> Arc<Self> {
        Arc::new(ClosureSlot { state: AtomicUsize::new(0), func })
    }

    #[inline]
    fn enter(&self) -> Option<CallGuard<'_>> {
        let s = self.state.load(Ordering::Acquire);
        if s & REVOKED != 0 {
            return None;
        }
        if s & DETACHED != 0 {
            return Some(CallGuard { state: None });
        }
        let prev = self.state.fetch_add(ACTIVE_ONE, Ordering::Acquire);
        if prev & REVOKED != 0 {
            self.state.fetch_sub(ACTIVE_ONE, Ordering::Release);
            return None;
        }
        Some(CallGuard { state: Some(&self.state) })
    }

    #[inline]
    fn revoke(&self) {
        self.state.fetch_or(REVOKED, Ordering::Release);
    }

    #[inline]
    fn detach(&self) {
        self.state.fetch_or(DETACHED, Ordering::Release);
    }

    #[inline]
    fn is_revoked(&self) -> bool {
        self.state.load(Ordering::Acquire) & REVOKED != 0
    }
}

trait SyncSlot<A, R>: Send + Sync {
    fn call(&self, args: A) -> Result<R>;
    fn revoke(&self);
    fn detach(&self);
    fn is_revoked(&self) -> bool;
    /// Adds the reference that a given closure carries.
    fn retain(&self);
    fn encode(&self, writer: &mut Writer);
}

impl<A: Args, R: Encode + 'static, F: Fn(A) -> Result<R> + Send + Sync + 'static> SyncSlot<A, R>
    for ClosureSlot<F>
{
    #[inline]
    fn call(&self, args: A) -> Result<R> {
        match self.enter() {
            Some(_guard) => (self.func)(args),
            None => Err(closure_dropped()),
        }
    }

    #[inline]
    fn revoke(&self) {
        ClosureSlot::revoke(self);
    }

    #[inline]
    fn detach(&self) {
        ClosureSlot::detach(self);
    }

    #[inline]
    fn is_revoked(&self) -> bool {
        ClosureSlot::is_revoked(self)
    }

    fn retain(&self) {
        unsafe { Arc::increment_strong_count(self as *const Self) };
    }

    fn encode(&self, writer: &mut Writer) {
        (self as *const Self as usize as u64).encode(writer);
        (call_sync::<A, R, F> as CallFn as usize as u64).encode(writer);
        (release::<ClosureSlot<F>> as DropFn as usize as u64).encode(writer);
        (call_slots::<A, R, F> as SlotsFn as usize as u64).encode(writer);
        (retain::<ClosureSlot<F>> as RetainFn as usize as u64).encode(writer);
    }
}

/// A sync Rust closure for a closure parameter `(A...) throws -> R` of a Swift member.
pub struct Closure<A, R> {
    slot: Arc<dyn SyncSlot<A, R>>,
    _types: PhantomData<fn(A) -> R>,
}

impl<A: Args, R: Encode + 'static> Closure<A, R> {
    /// A closure from a Rust function of the closure's arguments that can't fail.
    pub fn new<F: Callable<A, R>>(function: F) -> Self {
        Self::from_fn(move |args| Ok(function.call_with(args)))
    }

    /// A closure from a Rust function that can fail: its error is what the Swift closure throws.
    pub fn try_new<F: Callable<A, Result<R>>>(function: F) -> Self {
        Self::from_fn(move |args| function.call_with(args))
    }

    /// Calls the closure from Rust, as the module would (a mock module calls the closures it is given so): its
    /// result, or `ERR_REXC_CLOSURE_DROPPED` once its owner dropped or revoked it.
    #[inline]
    pub fn call(&self, arguments: A) -> Result<R> {
        self.slot.call(arguments)
    }

    fn from_fn<F: Fn(A) -> Result<R> + Send + Sync + 'static>(function: F) -> Self {
        Closure { slot: ClosureSlot::new(function), _types: PhantomData }
    }
}

impl<A, R> Closure<A, R> {
    /// A reference to the closure as the module holds one: what a mock keeps to call the closure later, from any
    /// thread, after the member that received it returned. See [`HeldClosure`].
    pub fn hold(&self) -> HeldClosure<A, R> {
        HeldClosure { slot: self.slot.clone() }
    }

    /// Revokes the closure now, as dropping it does.
    pub fn revoke(&self) {
        self.slot.revoke();
    }

    /// Leaves the closure to whoever holds it (Swift, from an earlier call; nothing in a mock): it stays callable
    /// until they let go of it, as Android's `detach` leaves it to Kotlin. Code that hands a module a closure for
    /// good reads the same on every backend.
    pub fn detach(self) {
        self.slot.detach();
        let this = std::mem::ManuallyDrop::new(self);
        // Rust's reference only, not revoked: Swift's references keep the body.
        drop(unsafe { std::ptr::read(&this.slot) });
    }
}

impl<A, R> Drop for Closure<A, R> {
    fn drop(&mut self) {
        // Swift may keep calling; the slot stays (it holds an Arc) and answers "dropped".
        self.slot.revoke();
    }
}

#[cold]
fn closure_dropped() -> Error {
    Error::with_kind(ErrorKind::ClosureDropped, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure was dropped by its owner")
}

/// What a module holds of a [`Closure`] it received, as a value a test can keep: [`Closure::hold`] makes one, and a
/// mock stores it to call the closure later, on any thread, as Swift or Kotlin would after the member returned.
///
/// It sees what the module sees. While the owner keeps the `Closure`, [`HeldClosure::call`] runs it. Once the owner
/// drops or revokes it, a call fails with `ERR_REXC_CLOSURE_DROPPED`. After [`Closure::detach`] the closure stays
/// callable until the last holder lets go: dropping every `HeldClosure` (and every reference a module holds) drops the
/// Rust function, as the platform letting go of it does. Clone it freely; each clone is one more holder.
pub struct HeldClosure<A, R> {
    slot: Arc<dyn SyncSlot<A, R>>,
}

impl<A, R> HeldClosure<A, R> {
    /// Calls the closure with its arguments as a tuple, on this thread: its result, or `ERR_REXC_CLOSURE_DROPPED` once
    /// its owner dropped or revoked it.
    #[inline]
    pub fn call(&self, arguments: A) -> Result<R> {
        self.slot.call(arguments)
    }

    /// Whether the owner dropped or revoked the closure, so every call fails.
    #[inline]
    pub fn is_revoked(&self) -> bool {
        self.slot.is_revoked()
    }
}

impl<A, R> Clone for HeldClosure<A, R> {
    fn clone(&self) -> Self {
        HeldClosure { slot: self.slot.clone() }
    }
}

/// A call lends Swift the closure: Swift takes a reference of its own as it reads the argument, and releases it when it
/// lets go of the closure. A call refused before it read the closure leaves nothing behind.
impl<A: Args, R: Encode + 'static> Encode for Closure<A, R> {
    fn encode(&self, writer: &mut Writer) {
        writer.handle(|| self.slot.retain(), || self.slot.clone());
        self.slot.encode(writer);
    }
}

extern "C" fn retain<S>(context: *mut c_void) {
    unsafe { Arc::increment_strong_count(context as *const S) };
}

extern "C" fn release<S>(context: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        drop(unsafe { Arc::from_raw(context as *const S) });
    }));
}

/// Writes bytes into `out` with malloc, which Swift frees.
#[inline]
fn write_out(out: *mut RexcBuf, bytes: &[u8]) {
    if bytes.is_empty() {
        unsafe { std::ptr::write(out, RexcBuf { ptr: std::ptr::null_mut(), len: 0, cap: 0 }) };
        return;
    }
    let ptr = unsafe { malloc(bytes.len()) } as *mut u8;
    if ptr.is_null() {
        std::alloc::handle_alloc_error(std::alloc::Layout::from_size_align(bytes.len(), 1).unwrap());
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        std::ptr::write(out, RexcBuf { ptr, len: bytes.len(), cap: bytes.len() });
    }
}

#[cold]
fn write_error_out(out: *mut RexcBuf, status: i32, code: &str, message: &str) -> i32 {
    Writer::with_tls_scratch(|writer| {
        code.encode(writer);
        message.encode(writer);
        write_out(out, writer.bytes());
    });
    status
}

#[inline]
fn write_outcome_out<R: Encode>(out: *mut RexcBuf, result: std::thread::Result<Result<R>>) -> i32 {
    match result {
        Ok(Ok(value)) => {
            Writer::with_tls_scratch(|writer| {
                value.encode(writer);
                write_out(out, writer.bytes());
            });
            REXC_OK
        }
        Ok(Err(error)) => write_error_out(out, REXC_ERROR, &error.code, &error.message),
        Err(payload) => write_error_out(out, REXC_ERROR, "ERR_REXC_PANIC", &crate::panic_message(&*payload)),
    }
}

#[cold]
fn finish_error(completion: Completion, status: i32, code: &str, message: &str) {
    Writer::with_tls_scratch(|writer| {
        code.encode(writer);
        message.encode(writer);
        completion.finish(status, writer.bytes());
    });
}

#[inline]
fn finish_outcome<R: Encode>(completion: Completion, result: std::thread::Result<Result<R>>) {
    match result {
        Ok(Ok(value)) => {
            Writer::with_tls_scratch(|writer| {
                value.encode(writer);
                completion.finish(REXC_OK, writer.bytes());
            });
        }
        Ok(Err(error)) => finish_error(completion, REXC_ERROR, &error.code, &error.message),
        Err(payload) => finish_error(completion, REXC_ERROR, "ERR_REXC_PANIC", &crate::panic_message(&*payload)),
    }
}

extern "C" fn call_sync<A: Args, R: Encode, F: Fn(A) -> Result<R> + Send + Sync>(
    context: *mut c_void,
    args: *const u8,
    len: usize,
    out: *mut RexcBuf,
) -> i32 {
    let slot = unsafe { &*(context as *const ClosureSlot<F>) };
    let Some(_guard) = slot.enter() else {
        return write_error_out(out, REXC_DROPPED, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure was dropped by its owner");
    };
    let input = if args.is_null() || len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(args, len) } };
    let decoded = catch_unwind(AssertUnwindSafe(|| A::decode_args(&mut Reader::of_lent(input))));
    match decoded {
        Err(payload) => write_error_out(out, REXC_ERROR, "ERR_REXC_PANIC", &crate::panic_message(&*payload)),
        Ok(Err(error)) => write_error_out(out, REXC_DECODE_ERROR, &error.code, &error.message),
        Ok(Ok(arguments)) => write_outcome_out(out, catch_unwind(AssertUnwindSafe(|| (slot.func)(arguments)))),
    }
}

/// The same closure called with primitives (rexc_apple.h, `rexc_closure_slots_fn`): Swift's `callSlots`, for a closure of
/// `Bool`, `Int32`, `Int`, `Int64`, `Float` and `Double` only. Nothing is encoded or allocated unless it fails.
extern "C" fn call_slots<A: Args, R: Encode, F: Fn(A) -> Result<R> + Send + Sync>(
    context: *mut c_void,
    slots: *const i64,
    result: *mut i64,
    error: *mut RexcBuf,
) -> i32 {
    let slot = unsafe { &*(context as *const ClosureSlot<F>) };
    let Some(_guard) = slot.enter() else {
        return write_error_out(error, REXC_DROPPED, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure was dropped by its owner");
    };
    let slots = unsafe { &*(slots as *const [i64; crate::MAX_CLOSURE_ARGUMENTS]) };
    let Some(arguments) = A::from_slots(slots) else {
        return not_primitive(error);
    };
    match catch_unwind(AssertUnwindSafe(|| (slot.func)(arguments))) {
        Ok(Ok(value)) => match value.to_slot() {
            Some(value) => {
                unsafe { std::ptr::write(result, value) };
                REXC_OK
            }
            None => not_primitive(error),
        },
        Ok(Err(failure)) => write_error_out(error, REXC_ERROR, &failure.code, &failure.message),
        Err(payload) => write_error_out(error, REXC_ERROR, "ERR_REXC_PANIC", &crate::panic_message(&*payload)),
    }
}

/// Swift called the slot function of a closure whose types are not all primitives: a Rexc bug, never an author's.
#[cold]
fn not_primitive(out: *mut RexcBuf) -> i32 {
    write_error_out(out, REXC_DECODE_ERROR, "ERR_REXC_DECODE", "a closure of other than primitives was called with slots")
}

// MARK: - Async closures

trait AsyncSlot<A, R>: Send + Sync {
    fn call(&self, args: A) -> BoxFuture<R>;
    fn revoke(&self);
    fn detach(&self);
    fn is_revoked(&self) -> bool;
    fn retain(&self);
    fn encode(&self, writer: &mut Writer);
}

impl<A: Args, R: Encode + Send + 'static, F: AsyncCallable<A, R>> AsyncSlot<A, R> for ClosureSlot<F> {
    fn call(&self, args: A) -> BoxFuture<R> {
        match self.enter() {
            Some(_guard) => self.func.start_with(args),
            None => Box::pin(std::future::ready(Err(closure_dropped()))),
        }
    }

    #[inline]
    fn revoke(&self) {
        ClosureSlot::revoke(self);
    }

    #[inline]
    fn detach(&self) {
        ClosureSlot::detach(self);
    }

    #[inline]
    fn is_revoked(&self) -> bool {
        ClosureSlot::is_revoked(self)
    }

    fn retain(&self) {
        unsafe { Arc::increment_strong_count(self as *const Self) };
    }

    fn encode(&self, writer: &mut Writer) {
        (self as *const Self as usize as u64).encode(writer);
        (call_async::<A, R, F> as AsyncFn as usize as u64).encode(writer);
        (release::<ClosureSlot<F>> as DropFn as usize as u64).encode(writer);
        // No slot function: Swift calls an async closure with encoded arguments.
        0u64.encode(writer);
        (retain::<ClosureSlot<F>> as RetainFn as usize as u64).encode(writer);
    }
}

/// An async Rust closure for a closure parameter `(A...) async throws -> R` of a Swift member. Rust polls the future
/// inline first; if pending, it runs on the spawner (`set_spawner`) if set, otherwise with an executor-free wake
/// task. Cancelling the Swift task doesn't cancel the future.
pub struct AsyncClosure<A, R> {
    slot: Arc<dyn AsyncSlot<A, R>>,
    _types: PhantomData<fn(A) -> R>,
}

impl<A: Args, R: Encode + Send + 'static> AsyncClosure<A, R> {
    /// An async closure from a Rust async function of the closure's arguments.
    pub fn new<F: AsyncCallable<A, R>>(function: F) -> Self {
        AsyncClosure { slot: ClosureSlot::new(function), _types: PhantomData }
    }

    pub fn revoke(&self) {
        self.slot.revoke();
    }

    /// Leaves the closure to whoever holds it, unrevoked, as [`Closure::detach`] does.
    pub fn detach(self) {
        self.slot.detach();
        let this = std::mem::ManuallyDrop::new(self);
        drop(unsafe { std::ptr::read(&this.slot) });
    }

    /// Calls the closure from Rust, as the module would: its future, or `ERR_REXC_CLOSURE_DROPPED` once its owner
    /// dropped or revoked it.
    pub fn call(&self, arguments: A) -> BoxFuture<R> {
        self.slot.call(arguments)
    }
}

impl<A, R> AsyncClosure<A, R> {
    /// A reference to the closure as the module holds one, as [`Closure::hold`]: see [`HeldAsyncClosure`].
    pub fn hold(&self) -> HeldAsyncClosure<A, R> {
        HeldAsyncClosure { slot: self.slot.clone() }
    }
}

impl<A, R> Drop for AsyncClosure<A, R> {
    fn drop(&mut self) {
        self.slot.revoke();
    }
}

/// What a module holds of an [`AsyncClosure`], as [`HeldClosure`] is for a [`Closure`]: [`AsyncClosure::hold`] makes
/// one, with the same lifetime rules.
pub struct HeldAsyncClosure<A, R> {
    slot: Arc<dyn AsyncSlot<A, R>>,
}

impl<A, R: Send + 'static> HeldAsyncClosure<A, R> {
    /// Starts the closure with its arguments as a tuple: its future, or `ERR_REXC_CLOSURE_DROPPED` once its owner
    /// dropped or revoked it.
    pub fn call(&self, arguments: A) -> BoxFuture<R> {
        self.slot.call(arguments)
    }

    /// Whether the owner dropped or revoked the closure, so every call fails.
    pub fn is_revoked(&self) -> bool {
        self.slot.is_revoked()
    }
}

impl<A, R> Clone for HeldAsyncClosure<A, R> {
    fn clone(&self) -> Self {
        HeldAsyncClosure { slot: self.slot.clone() }
    }
}

impl<A: Args, R: Encode + Send + 'static> Encode for AsyncClosure<A, R> {
    fn encode(&self, writer: &mut Writer) {
        writer.handle(|| self.slot.retain(), || self.slot.clone());
        self.slot.encode(writer);
    }
}

/// Swift's side of one call, which waits until it is finished: once, and always. Dropped unfinished (a spawner that
/// drops its tasks, a future that nothing will wake again), it finishes the call as cancelled, which also releases what
/// Swift holds for it.
struct Completion {
    context: usize,
    complete: CompleteFn,
}

impl Completion {
    #[inline]
    fn finish(self, status: i32, bytes: &[u8]) {
        let this = std::mem::ManuallyDrop::new(self);
        (this.complete)(this.context as *mut c_void, status, bytes.as_ptr(), bytes.len());
    }
}

impl Drop for Completion {
    #[cold]
    fn drop(&mut self) {
        let unfinished = Completion { context: self.context, complete: self.complete };
        let error = Error::cancelled("the async closure's future was dropped before it finished");
        // Not to unwind out of a drop.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            finish_error(unfinished, REXC_ERROR, &error.code, &error.message);
        }));
    }
}

struct AsyncTask<R> {
    future: Mutex<Option<BoxFuture<R>>>,
    notified: AtomicBool,
    completion: Mutex<Option<Completion>>,
}

impl<R: Encode + Send + 'static> AsyncTask<R> {
    fn run(self: &Arc<Self>) {
        self.notified.store(true, Ordering::Release);
        // Either the `try_lock` below sees the future free, or the thread polling it sees this notice after it lets go:
        // the two fences order each side's write before its read of the other's.
        fence(Ordering::SeqCst);
        loop {
            let Ok(mut slot) = self.future.try_lock() else { return };
            if !self.notified.swap(false, Ordering::AcqRel) {
                return;
            }
            let Some(future) = slot.as_mut() else { return };
            let waker = Waker::from(self.clone());
            let polled = catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(&mut Context::from_waker(&waker))));
            let output = match polled {
                Ok(Poll::Pending) => {
                    drop(slot);
                    fence(Ordering::SeqCst);
                    if self.notified.load(Ordering::Acquire) {
                        continue;
                    }
                    return;
                }
                Ok(Poll::Ready(output)) => Ok(output),
                Err(payload) => Err(payload),
            };
            *slot = None;
            drop(slot);
            if let Some(completion) = self.completion.lock().unwrap_or_else(|e| e.into_inner()).take() {
                finish_outcome(completion, output);
            }
            return;
        }
    }
}

impl<R: Encode + Send + 'static> Wake for AsyncTask<R> {
    fn wake(self: Arc<Self>) {
        self.run();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.run();
    }
}

extern "C" fn call_async<A: Args, R: Encode + Send + 'static, F: AsyncCallable<A, R>>(
    context: *mut c_void,
    args: *const u8,
    len: usize,
    complete_context: *mut c_void,
    complete: CompleteFn,
) {
    let slot = unsafe { &*(context as *const ClosureSlot<F>) };
    let completion = Completion { context: complete_context as usize, complete };
    let Some(_guard) = slot.enter() else {
        return finish_error(completion, REXC_DROPPED, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure was dropped by its owner");
    };
    let input = if args.is_null() || len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(args, len) } };
    let arguments = match catch_unwind(AssertUnwindSafe(|| A::decode_args(&mut Reader::of_lent(input)))) {
        Ok(Ok(arguments)) => arguments,
        Ok(Err(error)) => {
            return finish_error(completion, REXC_DECODE_ERROR, &error.code, &error.message);
        }
        Err(payload) => {
            return finish_outcome::<R>(completion, Err(payload));
        }
    };
    // Creating the future runs the closure up to its first await: a panic there is reported too.
    let future = match catch_unwind(AssertUnwindSafe(|| slot.func.call_async(arguments))) {
        Ok(future) => future,
        Err(payload) => {
            return finish_outcome::<R>(completion, Err(payload));
        }
    };
    let boxed: BoxFuture<R> = Box::pin(future);
    if let Some(spawner) = SPAWNER.get() {
        spawner(Box::pin(async move {
            let output = CatchUnwind(boxed).await;
            finish_outcome(completion, output);
        }));
    } else {
        let task = Arc::new(AsyncTask {
            future: Mutex::new(Some(boxed)),
            notified: AtomicBool::new(false),
            completion: Mutex::new(Some(completion)),
        });
        task.run();
    }
}

/// Polls a future, turning a panic into the error of `outcome`.
struct CatchUnwind<O>(Pin<Box<dyn Future<Output = O> + Send>>);

impl<O> Future for CatchUnwind<O> {
    type Output = std::thread::Result<O>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match catch_unwind(AssertUnwindSafe(|| self.0.as_mut().poll(cx))) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(value)) => Poll::Ready(Ok(value)),
            Err(payload) => Poll::Ready(Err(payload)),
        }
    }
}

/// A task that runs an async closure's future to completion.
pub type Task = Pin<Box<dyn Future<Output = ()> + Send>>;

static SPAWNER: OnceLock<fn(Task)> = OnceLock::new();

/// Sets how the futures of async closures run, once, before the first one is called (for example on the app's tokio
/// runtime). By default each runs on an executor-free wake task.
pub fn set_spawner(spawner: fn(Task)) -> std::result::Result<(), fn(Task)> {
    SPAWNER.set(spawner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_whose_future_nothing_can_finish_is_answered_once() {
        use std::sync::atomic::AtomicI32;
        extern "C" fn complete(context: *mut c_void, status: i32, _: *const u8, _: usize) {
            let answers = unsafe { &*(context as *const (AtomicUsize, AtomicI32)) };
            answers.0.fetch_add(1, Ordering::SeqCst);
            answers.1.store(status, Ordering::SeqCst);
        }
        type Pending = std::future::Pending<Result<i32>>;
        fn call<F: AsyncCallable<(i32,), i32>>(slot: &ClosureSlot<F>, answers: &(AtomicUsize, AtomicI32)) {
            let context = answers as *const _ as *mut c_void;
            let arguments = 1i32.to_le_bytes();
            let slot = slot as *const _ as *mut c_void;
            call_async::<(i32,), i32, F>(slot, arguments.as_ptr(), arguments.len(), context, complete);
        }
        let answers = (AtomicUsize::new(0), AtomicI32::new(0));
        call(&ClosureSlot::new(|_: i32| -> Pending { std::future::pending() }), &answers);
        assert_eq!((answers.0.load(Ordering::SeqCst), answers.1.load(Ordering::SeqCst)), (1, REXC_ERROR));

        // A finished call is not answered again as its task goes.
        let answers = (AtomicUsize::new(0), AtomicI32::new(REXC_ERROR));
        call(&ClosureSlot::new(|x: i32| std::future::ready(Ok(x))), &answers);
        assert_eq!((answers.0.load(Ordering::SeqCst), answers.1.load(Ordering::SeqCst)), (1, REXC_OK));
    }

    #[test]
    fn a_detached_closure_stays_callable_for_its_holder_and_a_dropped_one_does_not() {
        let detached = Closure::new(|x: i32| x + 1);
        let held = detached.hold();
        detached.detach();
        assert_eq!(held.call((1,)).unwrap(), 2);

        let dropped = Closure::new(|x: i32| x + 1);
        let held = dropped.hold();
        drop(dropped);
        assert!(held.is_revoked());

        let later = AsyncClosure::new(|x: i32| async move { Ok(x * 2) });
        let held = later.hold();
        later.detach();
        assert!(!held.is_revoked(), "the detached async closure was revoked");
        assert_eq!(crate::block_on(held.call((4,))).unwrap(), 8);
    }
}
