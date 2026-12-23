//! Rust closures that Swift calls: the closure parameters of `@Rexc` members.
//!
//! A generated method takes `&rexc::Closure<(A, B), R>` (or `&rexc::AsyncClosure`) for a Swift parameter of type
//! `(A, B) throws -> R` (or `async throws`). Swift calls the closure inline, on the thread that runs the member,
//! as often as it likes and for as long as it keeps it. Dropping the `Closure` revokes it: Swift's later calls get
//! the error `ERR_REXC_CLOSURE_DROPPED` and the closure is never called again, while the memory stays valid until
//! Swift lets go. A panic in the closure becomes the error `ERR_REXC_PANIC`.
use super::{CompleteFn, RexcBuf, REXC_CANCELLED, REXC_DECODE_ERROR, REXC_ERROR, REXC_OK};
use crate::closure::{AsyncCallable, BorrowingCallable, BoxFuture, Callable, ClosureArgs};
use crate::codec::{Encode, Reader, Writer};
use crate::{Args, Error, ErrorKind, Result};
use std::ffi::c_void;
use std::future::Future;
use std::marker::PhantomData;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::pin::Pin;
use std::sync::atomic::{fence, AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::task::{Context, Poll, Wake, Waker};

/// The status of a call to a closure that its Rust owner dropped.
pub const REXC_DROPPED: i32 = 4;

type CallFn = extern "C" fn(*mut c_void, *const u8, usize, *mut RexcBuf) -> i32;
type AsyncFn = extern "C" fn(*mut c_void, *const u8, usize, *mut c_void, CompleteFn) -> *mut c_void;
type TaskFn = extern "C" fn(*mut c_void, i32);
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

trait SyncSlot<A: ClosureArgs, R>: Send + Sync {
    fn call(&self, args: A::Given<'_>) -> Result<R>;
    fn revoke(&self);
    fn detach(&self);
    fn is_revoked(&self) -> bool;
    /// Adds the reference that a given closure carries.
    fn retain(&self);
    fn encode(&self, writer: &mut Writer);
}

impl<A: ClosureArgs, R: Encode + 'static, F: for<'a> Fn(A::Given<'a>) -> Result<R> + Send + Sync + 'static>
    SyncSlot<A, R> for ClosureSlot<F>
{
    #[inline]
    fn call(&self, args: A::Given<'_>) -> Result<R> {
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
pub struct Closure<A: ClosureArgs, R> {
    slot: Arc<dyn SyncSlot<A, R>>,
    _types: PhantomData<fn(A) -> R>,
}

impl<A: ClosureArgs, R: Encode + 'static> Closure<A, R> {
    /// A closure from a Rust function of the closure's arguments that can't fail.
    pub fn new<F: Callable<A, R>>(function: F) -> Self {
        Self::from_fn(move |args| Ok(function.call_with(args)))
    }

    /// A closure from a Rust function that can fail: its error is what the Swift closure throws.
    pub fn try_new<F: Callable<A, Result<R>>>(function: F) -> Self {
        Self::from_fn(move |args| function.call_with(args))
    }

    /// As [`Closure::new`], from a function that borrows the arguments the declaration borrows (`&[u8]`, `&str`): it
    /// reads them where Swift wrote them, for as long as the call lasts.
    pub fn borrowing<F: BorrowingCallable<A, R>>(function: F) -> Self {
        Self::from_fn(move |args| Ok(function.call_borrowing(args)))
    }

    /// As [`Closure::borrowing`], from a function that can fail.
    pub fn try_borrowing<F: BorrowingCallable<A, Result<R>>>(function: F) -> Self {
        Self::from_fn(move |args| function.call_borrowing(args))
    }

    /// Calls the closure from Rust, as the module would (a mock module calls the closures it is given so): its
    /// result, or `ERR_REXC_CLOSURE_DROPPED` once its owner dropped or revoked it.
    #[inline]
    pub fn call(&self, arguments: A::Given<'_>) -> Result<R> {
        self.slot.call(arguments)
    }

    fn from_fn<F: for<'a> Fn(A::Given<'a>) -> Result<R> + Send + Sync + 'static>(function: F) -> Self {
        Closure { slot: ClosureSlot::new(function), _types: PhantomData }
    }
}

impl<A: ClosureArgs, R> Closure<A, R> {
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

impl<A: ClosureArgs, R> Drop for Closure<A, R> {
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
pub struct HeldClosure<A: ClosureArgs, R> {
    slot: Arc<dyn SyncSlot<A, R>>,
}

impl<A: ClosureArgs, R> HeldClosure<A, R> {
    /// Calls the closure with its arguments as a tuple, on this thread: its result, or `ERR_REXC_CLOSURE_DROPPED` once
    /// its owner dropped or revoked it.
    #[inline]
    pub fn call(&self, arguments: A::Given<'_>) -> Result<R> {
        self.slot.call(arguments)
    }

    /// Whether the owner dropped or revoked the closure, so every call fails.
    #[inline]
    pub fn is_revoked(&self) -> bool {
        self.slot.is_revoked()
    }
}

impl<A: ClosureArgs, R> Clone for HeldClosure<A, R> {
    fn clone(&self) -> Self {
        HeldClosure { slot: self.slot.clone() }
    }
}

/// A call lends Swift the closure: Swift takes a reference of its own as it reads the argument, and releases it when it
/// lets go of the closure. A call refused before it read the closure leaves nothing behind.
impl<A: ClosureArgs, R: Encode + 'static> Encode for Closure<A, R> {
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

/// Writes bytes into the room `out` came with, on Swift's stack, when they fit; else into memory from malloc, which
/// Swift frees.
#[inline]
fn write_out(out: *mut RexcBuf, bytes: &[u8]) {
    let (mut ptr, mut cap) = unsafe { ((*out).ptr, (*out).cap) };
    if bytes.len() > cap {
        cap = bytes.len();
        ptr = unsafe { malloc(cap) } as *mut u8;
        if ptr.is_null() {
            std::alloc::handle_alloc_error(std::alloc::Layout::from_size_align(cap, 1).unwrap());
        }
    }
    unsafe {
        if !bytes.is_empty() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        }
        std::ptr::write(out, RexcBuf { ptr, len: bytes.len(), cap });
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

extern "C" fn call_sync<A: ClosureArgs, R: Encode, F: for<'a> Fn(A::Given<'a>) -> Result<R> + Send + Sync>(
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
    let called = catch_unwind(AssertUnwindSafe(|| {
        A::decode_with(&mut Reader::of_lent(input), |arguments| (slot.func)(arguments))
    }));
    match called {
        Ok(Err(error)) => write_error_out(out, REXC_DECODE_ERROR, &error.code, &error.message),
        Ok(Ok(result)) => write_outcome_out(out, Ok(result)),
        Err(payload) => write_outcome_out::<R>(out, Err(payload)),
    }
}

/// The same closure called with primitives (rexc_apple.h, `rexc_closure_slots_fn`): Swift's `callSlots`, for a closure of
/// `Bool`, `Int32`, `Int`, `Int64`, `Float` and `Double` only. Nothing is encoded or allocated unless it fails.
extern "C" fn call_slots<A: ClosureArgs, R: Encode, F: for<'a> Fn(A::Given<'a>) -> Result<R> + Send + Sync>(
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
    match catch_unwind(AssertUnwindSafe(|| A::slots_with(slots, |arguments| (slot.func)(arguments)))) {
        Ok(None) => not_primitive(error),
        Ok(Some(Ok(value))) => match value.to_slot() {
            Some(value) => {
                unsafe { std::ptr::write(result, value) };
                REXC_OK
            }
            None => not_primitive(error),
        },
        Ok(Some(Err(failure))) => write_error_out(error, REXC_ERROR, &failure.code, &failure.message),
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
        // In the place of a sync closure's slot function: Swift calls an async closure with encoded arguments.
        (end_task::<R> as TaskFn as usize as u64).encode(writer);
        (retain::<ClosureSlot<F>> as RetainFn as usize as u64).encode(writer);
    }
}

/// An async Rust closure for a closure parameter `(A...) async throws -> R` of a Swift member. Its future runs on the
/// spawner if one is set (`set_spawner`). Else it is first polled inline, then by whoever wakes it. Cancelling the
/// Swift task that awaits it drops the future, and the call throws `CancellationError`.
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

/// One call of an async closure. Whoever takes `completion` answers the call, so it is answered once, whichever of its
/// last poll and a cancel comes first.
struct AsyncTask<R> {
    future: Mutex<Option<BoxFuture<R>>>,
    /// A wake or a cancel arrived that no holder of `future` has seen yet.
    notified: AtomicBool,
    cancelled: AtomicBool,
    completion: Mutex<Option<Completion>>,
    /// The waker of the app's own task that polls this one, when there is a spawner. Only the future holds it: an
    /// executor can free a task whose last waker is gone, and that answers a call which nothing can finish.
    relay: Mutex<Weak<Relay>>,
}

/// The waker that a spawned [`AsyncTask`] gives its future.
struct Relay(Waker);

impl Wake for Relay {
    fn wake(self: Arc<Self>) {
        self.0.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.wake_by_ref();
    }
}

/// What one look at an [`AsyncTask`]'s future came to. A future that is done comes out of the task here, and is dropped
/// after the lock is released: until then it holds its waker, which can hold the task.
enum Step<R> {
    Pending,
    Over(Option<BoxFuture<R>>),
    Ready(Option<BoxFuture<R>>, std::thread::Result<Result<R>>),
}

/// Drops a future where a panic of its own must not go further.
fn discard<R>(future: Option<BoxFuture<R>>) {
    let _ = catch_unwind(AssertUnwindSafe(|| drop(future)));
}

impl<R: Encode + Send + 'static> AsyncTask<R> {
    fn new(future: BoxFuture<R>, completion: Completion) -> Arc<Self> {
        Arc::new(AsyncTask {
            future: Mutex::new(Some(future)),
            notified: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            completion: Mutex::new(Some(completion)),
            relay: Mutex::new(Weak::new()),
        })
    }

    /// Polls until the future is pending with no wake left unseen, ready or cancelled, and returns whether the task is
    /// over. Only one thread holds the future at a time: a wake or a cancel that finds it held leaves a note, and the
    /// holder looks again once it let go.
    fn run(&self, waker: impl Fn() -> Waker) -> bool {
        self.notified.store(true, Ordering::Release);
        loop {
            // Pairs with the fence below: either the holder sees the note, or this sees the lock free.
            fence(Ordering::SeqCst);
            let Ok(mut slot) = self.future.try_lock() else { return false };
            let step = self.step(&mut slot, &waker);
            drop(slot);
            match step {
                Step::Pending => {}
                Step::Over(future) => {
                    // Found before the future goes, which can be the last to hold it. The spawner's task then ends.
                    let relay = self.relay().upgrade();
                    discard(future);
                    if let Some(relay) = relay {
                        relay.0.wake_by_ref();
                    }
                    return true;
                }
                Step::Ready(future, output) => {
                    discard(future);
                    if let Some(completion) = self.take_completion() {
                        finish_outcome(completion, output);
                    }
                    return true;
                }
            }
            fence(Ordering::SeqCst);
            if !self.notified.load(Ordering::Acquire) {
                return false;
            }
        }
    }

    /// Handles the note left for the holder of `slot`: takes the future out if the call was cancelled, else polls it.
    fn step(&self, slot: &mut Option<BoxFuture<R>>, waker: &impl Fn() -> Waker) -> Step<R> {
        if !self.notified.swap(false, Ordering::AcqRel) {
            return Step::Pending;
        }
        if self.cancelled.load(Ordering::Acquire) {
            return Step::Over(slot.take());
        }
        let Some(future) = slot.as_mut() else { return Step::Over(None) };
        match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(&mut Context::from_waker(&waker())))) {
            Ok(Poll::Pending) => Step::Pending,
            Ok(Poll::Ready(output)) => Step::Ready(slot.take(), Ok(output)),
            Err(panic) => Step::Ready(slot.take(), Err(panic)),
        }
    }

    fn relay(&self) -> std::sync::MutexGuard<'_, Weak<Relay>> {
        self.relay.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Never answer a call with the lock held: Swift can hold its own lock as it cancels, and answering takes that one.
    fn take_completion(&self) -> Option<Completion> {
        self.completion.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Answers the call as cancelled, unless it was answered. Swift calls this from a cancellation handler, where it
    /// can hold its own locks, so the future, whose drop is the app's code, is left to [`AsyncTask::release`].
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(completion) = self.take_completion() {
            let error = Error::cancelled("the Swift task waiting for it was cancelled");
            finish_error(completion, REXC_CANCELLED, &error.code, &error.message);
        }
    }

    /// Swift is done with a call it cancelled: drops the future, or leaves that to the thread polling it now.
    fn release(&self) {
        self.run(|| unreachable!("a cancelled future is not polled"));
    }
}

impl<R: Encode + Send + 'static> Wake for AsyncTask<R> {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.run(|| Waker::from(self.clone()));
    }
}

/// An [`AsyncTask`] as the task that the app's spawner runs. It alone keeps the call's task: a spawner that drops it
/// unfinished has the call answered as cancelled.
struct Spawned<R>(Arc<AsyncTask<R>>);

impl<R: Encode + Send + 'static> Future for Spawned<R> {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let relay = {
            let mut last = self.0.relay();
            match last.upgrade() {
                Some(relay) if relay.0.will_wake(cx.waker()) => relay,
                _ => {
                    let relay = Arc::new(Relay(cx.waker().clone()));
                    *last = Arc::downgrade(&relay);
                    relay
                }
            }
        };
        let over = self.0.run(|| Waker::from(relay.clone()));
        // A cancel that holds the future right now, so that this look didn't get it, drops the future itself. The fence
        // makes the flag it set before that visible here.
        fence(Ordering::SeqCst);
        if over || self.0.cancelled.load(Ordering::Acquire) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

/// What Swift does with the task that [`call_async`] returned (rexc_apple.h, `rexc_closure_task_fn`).
const TASK_CANCEL: i32 = 1;

/// Swift's reference to a task is weak, so it doesn't keep a task alive that nothing else can finish. A cancel makes it
/// strong: the future is then dropped by the release at the earliest, never inside Swift's cancellation handler.
extern "C" fn end_task<R: Encode + Send + 'static>(task: *mut c_void, action: i32) {
    let weak = std::mem::ManuallyDrop::new(unsafe { Weak::from_raw(task as *const AsyncTask<R>) });
    let Some(task) = weak.upgrade() else {
        if action != TASK_CANCEL {
            drop(std::mem::ManuallyDrop::into_inner(weak));
        }
        return;
    };
    if action == TASK_CANCEL {
        task.cancel();
        std::mem::forget(task);
        return;
    }
    drop(std::mem::ManuallyDrop::into_inner(weak));
    if task.cancelled.load(Ordering::Acquire) {
        // The cancel's own reference.
        unsafe { Arc::decrement_strong_count(Arc::as_ptr(&task)) };
        task.release();
    }
}

extern "C" fn call_async<A: Args, R: Encode + Send + 'static, F: AsyncCallable<A, R>>(
    context: *mut c_void,
    args: *const u8,
    len: usize,
    complete_context: *mut c_void,
    complete: CompleteFn,
) -> *mut c_void {
    let over = std::ptr::null_mut();
    let slot = unsafe { &*(context as *const ClosureSlot<F>) };
    let completion = Completion { context: complete_context as usize, complete };
    let Some(_guard) = slot.enter() else {
        finish_error(completion, REXC_DROPPED, "ERR_REXC_CLOSURE_DROPPED", "the Rust closure was dropped by its owner");
        return over;
    };
    let input = if args.is_null() || len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(args, len) } };
    let arguments = match catch_unwind(AssertUnwindSafe(|| A::decode_args(&mut Reader::of_lent(input)))) {
        Ok(Ok(arguments)) => arguments,
        Ok(Err(error)) => {
            finish_error(completion, REXC_DECODE_ERROR, &error.code, &error.message);
            return over;
        }
        Err(payload) => {
            finish_outcome::<R>(completion, Err(payload));
            return over;
        }
    };
    // Creating the future runs the closure up to its first await: a panic there is reported too.
    let future = match catch_unwind(AssertUnwindSafe(|| slot.func.call_async(arguments))) {
        Ok(future) => future,
        Err(payload) => {
            finish_outcome::<R>(completion, Err(payload));
            return over;
        }
    };
    let task = AsyncTask::new(Box::pin(future), completion);
    let swifts = Arc::downgrade(&task);
    if let Some(spawner) = SPAWNER.get() {
        spawner(Box::pin(Spawned(task)));
    } else if task.run(|| Waker::from(task.clone())) {
        return over;
    }
    swifts.into_raw() as *mut c_void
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

    /// What Swift got as the answers to one call: how many, and the last one's status.
    #[derive(Default)]
    struct Answers(AtomicUsize, std::sync::atomic::AtomicI32);

    impl Answers {
        extern "C" fn complete(context: *mut c_void, status: i32, _: *const u8, _: usize) {
            let answers = unsafe { &*(context as *const Answers) };
            answers.1.store(status, Ordering::SeqCst);
            answers.0.fetch_add(1, Ordering::SeqCst);
        }

        fn completion(&self) -> Completion {
            Completion { context: self as *const Answers as usize, complete: Answers::complete }
        }

        fn get(&self) -> (usize, i32) {
            (self.0.load(Ordering::SeqCst), self.1.load(Ordering::SeqCst))
        }
    }

    /// A future that is ready once its flag is set, and keeps its waker as a timer does. `Arc::strong_count` tells
    /// whether it still lives.
    struct Gate(Arc<(AtomicBool, Mutex<Option<Waker>>)>);

    impl Future for Gate {
        type Output = Result<i32>;

        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<i32>> {
            *self.0 .1.lock().unwrap() = Some(cx.waker().clone());
            if self.0 .0.load(Ordering::SeqCst) {
                Poll::Ready(Ok(1))
            } else {
                Poll::Pending
            }
        }
    }

    const RELEASE: i32 = 0;

    #[test]
    fn a_cancel_answers_the_call_and_the_release_drops_its_future() {
        let gate = Arc::new((AtomicBool::new(false), Mutex::new(None)));
        let answers = Answers::default();
        let task = AsyncTask::new(Box::pin(Gate(gate.clone())), answers.completion());
        assert!(!task.run(|| Waker::from(task.clone())));
        let swifts = Arc::downgrade(&task).into_raw() as *mut c_void;
        // Only the future's waker holds the task now.
        drop(task);

        end_task::<i32>(swifts, TASK_CANCEL);
        assert_eq!(answers.get(), (1, REXC_CANCELLED));
        assert_eq!(Arc::strong_count(&gate), 2, "the future was dropped inside the cancellation handler");
        end_task::<i32>(swifts, RELEASE);
        assert_eq!(Arc::strong_count(&gate), 1, "the future of a cancelled call lives on");

        // The timer fires after all: nothing is left for it to wake.
        gate.0.store(true, Ordering::SeqCst);
        let waker = gate.1.lock().unwrap().take();
        waker.unwrap().wake();
        assert_eq!(answers.get(), (1, REXC_CANCELLED));
    }

    #[test]
    fn a_future_that_lost_its_waker_after_the_cancel_is_dropped_by_the_release() {
        let gate = Arc::new((AtomicBool::new(false), Mutex::new(None)));
        let answers = Answers::default();
        let task = AsyncTask::new(Box::pin(Gate(gate.clone())), answers.completion());
        assert!(!task.run(|| Waker::from(task.clone())));
        let swifts = Arc::downgrade(&task).into_raw() as *mut c_void;
        end_task::<i32>(swifts, TASK_CANCEL);
        drop(task);
        gate.1.lock().unwrap().take();
        assert_eq!(Arc::strong_count(&gate), 2);
        end_task::<i32>(swifts, RELEASE);
        assert_eq!(Arc::strong_count(&gate), 1);
        assert_eq!(answers.get().0, 1);
    }

    /// The waker of a spawner's task: counts its wakes.
    struct Executor(AtomicUsize);

    impl Wake for Executor {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn a_cancel_ends_the_task_of_a_spawner() {
        let gate = Arc::new((AtomicBool::new(false), Mutex::new(None)));
        let answers = Answers::default();
        let task = AsyncTask::new(Box::pin(Gate(gate.clone())), answers.completion());
        let swifts = Arc::downgrade(&task).into_raw() as *mut c_void;
        let mut spawned = Box::pin(Spawned(task));
        let executor = Arc::new(Executor(AtomicUsize::new(0)));
        let waker = Waker::from(executor.clone());
        let mut cx = Context::from_waker(&waker);
        assert!(spawned.as_mut().poll(&mut cx).is_pending());
        assert!(spawned.as_mut().poll(&mut cx).is_pending());

        end_task::<i32>(swifts, TASK_CANCEL);
        end_task::<i32>(swifts, RELEASE);
        assert_eq!((answers.get(), Arc::strong_count(&gate)), ((1, REXC_CANCELLED), 1));
        assert_eq!(executor.0.load(Ordering::SeqCst), 1, "the spawner doesn't learn that its task is over");
        assert!(spawned.as_mut().poll(&mut cx).is_ready());
        drop(spawned);
        gate.1.lock().unwrap().take();
        drop(waker);
        assert_eq!(Arc::strong_count(&executor), 1, "something keeps the spawner's waker");
    }

    #[test]
    fn a_spawned_task_does_not_keep_its_own_waker() {
        let answers = Answers::default();
        let task = AsyncTask::<i32>::new(Box::pin(std::future::pending()), answers.completion());
        let mut spawned = Box::pin(Spawned(task));
        let executor = Arc::new(Executor(AtomicUsize::new(0)));
        let waker = Waker::from(executor.clone());
        assert!(spawned.as_mut().poll(&mut Context::from_waker(&waker)).is_pending());
        drop(waker);
        assert_eq!(Arc::strong_count(&executor), 1, "an executor can't see that nothing will wake this task");
        drop(spawned);
        assert_eq!(answers.get(), (1, REXC_ERROR));
    }

    #[test]
    fn a_call_polled_woken_and_cancelled_at_once_is_answered_once_and_leaves_nothing() {
        const ROUNDS: usize = 20_000;
        type Shared = (Arc<(AtomicBool, Mutex<Option<Waker>>)>, usize);
        for spawned in [false, true] {
            let turn = std::sync::Barrier::new(3);
            let shared: Mutex<Option<Shared>> = Mutex::new(None);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    for _ in 0..ROUNDS {
                        turn.wait();
                        let gate = shared.lock().unwrap().as_ref().unwrap().0.clone();
                        gate.0.store(true, Ordering::SeqCst);
                        let waker = gate.1.lock().unwrap().take();
                        if let Some(waker) = waker {
                            waker.wake();
                        }
                        drop(gate);
                        turn.wait();
                    }
                });
                scope.spawn(|| {
                    for _ in 0..ROUNDS {
                        turn.wait();
                        let swifts = shared.lock().unwrap().as_ref().unwrap().1;
                        end_task::<i32>(swifts as *mut c_void, TASK_CANCEL);
                        end_task::<i32>(swifts as *mut c_void, RELEASE);
                        turn.wait();
                    }
                });
                for round in 0..ROUNDS {
                    let gate = Arc::new((AtomicBool::new(false), Mutex::new(None)));
                    let answers = Answers::default();
                    let task = AsyncTask::new(Box::pin(Gate(gate.clone())), answers.completion());
                    let swifts = Arc::downgrade(&task).into_raw() as usize;
                    let executor = Arc::new(Executor(AtomicUsize::new(0)));
                    *shared.lock().unwrap() = Some((gate.clone(), swifts));
                    turn.wait();
                    let mut stuck = false;
                    if spawned {
                        let waker = Waker::from(executor.clone());
                        let mut task = Box::pin(Spawned(task));
                        let mut wakes = 0;
                        let mut over = task.as_mut().poll(&mut Context::from_waker(&waker)).is_ready();
                        turn.wait();
                        // What an executor does: it polls once more for the wakes since the last poll.
                        while !over && executor.0.load(Ordering::SeqCst) != wakes {
                            wakes = executor.0.load(Ordering::SeqCst);
                            over = task.as_mut().poll(&mut Context::from_waker(&waker)).is_ready();
                        }
                        stuck = !over;
                    } else {
                        task.run(|| Waker::from(task.clone()));
                        drop(task);
                        turn.wait();
                    }
                    *shared.lock().unwrap() = None;
                    // A last poll that found the gate open left its waker there, as a timer that fired doesn't.
                    gate.1.lock().unwrap().take();
                    let left = (answers.get().0, Arc::strong_count(&gate), Arc::strong_count(&executor), stuck);
                    if left != (1, 1, 1, false) {
                        // The other threads wait at the barrier for good if this one unwinds.
                        eprintln!("round {round}, spawned {spawned}: (answers, gate, executor, stuck) = {left:?}");
                        std::process::exit(1);
                    }
                }
            });
        }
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
