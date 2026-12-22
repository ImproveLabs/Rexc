use std::ffi::{c_void, CStr};
use std::sync::Arc;

use super::async_call::{complete, end_task, AsyncCall, Shared};
use super::rexc_core::{rexc_apple_event_subscribe, rexc_apple_event_unsubscribe};
use super::shared_ref;
use super::status::{error_from_status, REXC_DECODE_ERROR, REXC_ERROR, REXC_OK};
use super::{Abi, AsyncThunk, BufferThunk, Kind, RexcBuf, SharedRef, VTable, ABI_VERSION, MAIN_ACTOR};
use crate::codec::{decode_all, decode_lent, Decode, Writer};
use crate::{Error, Result};

/// A bound member's thunk, which a call casts to its convention.
#[derive(Clone, Copy)]
pub struct Entry(*const c_void);

// A thunk is a function pointer, callable from any thread.
unsafe impl Send for Entry {}
unsafe impl Sync for Entry {}

impl Entry {
    #[inline]
    pub fn get(self) -> *const c_void {
        self.0
    }
}

// MARK: - Modules

/// A bound module: the instance that the Swift registry owns and its vtable.
pub struct Module {
    vtable: &'static VTable,
    instance: *const c_void,
    name: &'static str,
}

// The instance is a Swift class instance that the registry keeps for the process, and every `@Rexc`
// member is callable from any thread.
unsafe impl Send for Module {}
unsafe impl Sync for Module {}

impl Module {
    /// Binds a module: checks its vtable's version, then asks the Rexc registry for the instance (creating it if this is
    /// the first use). Each member is bound after, by name ([`Module::member`]).
    ///
    /// # Safety
    /// `vtable` must be what a `rexc_apple_<Class>_vtable` symbol returned.
    pub unsafe fn bind(vtable: *const VTable, module: &'static str) -> Result<Module> {
        let vtable = &*vtable;
        if vtable.abi_version != ABI_VERSION {
            return Err(Error::drift(format!(
                "Rexc module '{module}': vtable version {} (this crate speaks {ABI_VERSION}): rebuild the Swift side",
                vtable.abi_version
            )));
        }
        let instance = (vtable.instance)();
        Ok(Module { vtable, instance, name: module })
    }

    /// Binds one member: the one named `name` of `kind`, whose fingerprint must be that of `text`, the canonical text
    /// this Rust code was compiled from, and whose convention `abi`. Else `ERR_REXC_NO_MEMBER` or `ERR_REXC_DRIFT`,
    /// naming the member.
    pub fn member(&self, name: &str, kind: Kind, text: &str, abi: Option<(Abi, bool)>) -> Result<Entry> {
        let members = unsafe { std::slice::from_raw_parts(self.vtable.members, self.vtable.count as usize) };
        let found = members.iter().find(|m| unsafe { CStr::from_ptr(m.name) }.to_bytes() == name.as_bytes());
        let Some(found) = found.filter(|m| m.kind == kind as u32) else {
            return Err(Error::new(
                "ERR_REXC_NO_MEMBER",
                format!("the Swift module '{}' has no {kind:?} '{name}': rebuild it from the declaration", self.name),
            ));
        };
        let expected = crate::wire::fingerprint(text);
        if found.fingerprint != expected {
            return Err(Error::drift(format!(
                "'{}.{name}' was declared differently when the Swift side was built (fingerprint {:016x}; this Rust\x20
                 code has {expected:016x}, of `{text}`): build both from one revision of the declaration",
                self.name, found.fingerprint
            )));
        }
        if let Some((abi, main_actor)) = abi {
            let wanted = abi as u32 | if main_actor { MAIN_ACTOR } else { 0 };
            if found.abi != wanted {
                return Err(Error::drift(format!(
                    "'{}.{name}': the Swift thunk's convention is {:#x}, this Rust code calls {wanted:#x}",
                    self.name, found.abi
                )));
            }
        }
        Ok(Entry(found.entry))
    }

    #[inline]
    pub fn instance(&self) -> *const c_void {
        self.instance
    }

    /// The result of a direct call: `Err` with what the thunk wrote into `error`, if it wrote anything.
    #[inline]
    pub fn direct<R>(value: R, error: RexcBuf) -> Result<R> {
        if error.ptr.is_null() {
            std::mem::forget(error);
            Ok(value)
        } else {
            let status = if error.cap == isize::MAX as usize { REXC_DECODE_ERROR } else { REXC_ERROR };
            Err(error_from_status(status, error.as_slice()))
        }
    }

    /// Calls a buffer thunk with encoded arguments and decodes its result.
    #[inline]
    pub fn call<R: Decode>(&self, entry: Entry, arguments: &Writer) -> Result<R> {
        let thunk: BufferThunk = unsafe { std::mem::transmute(entry.get()) };
        let bytes = arguments.bytes();
        super::rexc_buf::with_stack_buf(|out| {
            let status = thunk(self.instance, bytes.as_ptr(), bytes.len(), out);
            if status != REXC_OK {
                return Err(error_from_status(status, out.as_slice()));
            }
            decode_all(out.as_slice())
        })
    }

    /// Calls a buffer thunk whose result is a platform object (`SharedRef<T>`), which Swift gives with a retain that
    /// the returned [`SharedRef`] adopts.
    pub fn call_shared_ref(&self, entry: Entry, arguments: &Writer) -> Result<SharedRef> {
        self.call::<shared_ref::Given>(entry, arguments).map(|given| given.0)
    }

    /// [`Module::call_shared_ref`] for an optional result (`SharedRef<T>?`).
    pub fn call_opt_shared_ref(&self, entry: Entry, arguments: &Writer) -> Result<Option<SharedRef>> {
        self.call::<shared_ref::GivenOptional>(entry, arguments).map(|given| given.0)
    }

    /// Starts an async member. The call starts now, like a JavaScript promise; dropping the future
    /// before it completes cancels the Swift task.
    pub fn call_async<R: Decode>(&self, entry: Entry, arguments: &Writer) -> AsyncCall<R> {
        self.start_async(entry, arguments, decode_all::<R>)
    }

    /// [`Module::call_async`] for a member whose result is a platform object (`SharedRef<T>`), which Swift gives with
    /// a retain that the result adopts.
    pub fn call_async_shared_ref(&self, entry: Entry, arguments: &Writer) -> AsyncCall<SharedRef> {
        self.start_async(entry, arguments, |bytes| decode_all::<shared_ref::Given>(bytes).map(|given| given.0))
    }

    /// [`Module::call_async_shared_ref`] for an optional result (`SharedRef<T>?`).
    pub fn call_async_opt_shared_ref(&self, entry: Entry, arguments: &Writer) -> AsyncCall<Option<SharedRef>> {
        self.start_async(entry, arguments, |bytes| decode_all::<shared_ref::GivenOptional>(bytes).map(|given| given.0))
    }

    fn start_async<R>(&self, entry: Entry, arguments: &Writer, decode: fn(&[u8]) -> Result<R>) -> AsyncCall<R> {
        let thunk: AsyncThunk = unsafe { std::mem::transmute(entry.get()) };
        let shared = Shared::new(decode);
        let context = Arc::into_raw(shared.clone()) as *mut c_void;
        let bytes = arguments.bytes();
        let handle = thunk(self.instance, bytes.as_ptr(), bytes.len(), context, complete::<R>);
        AsyncCall::remote(shared, handle, Some(end_task))
    }

    /// Calls a buffer thunk on the main queue and resolves with its result: the async form of a synchronous
    /// `@MainActor` member. It runs when the main thread next drains its queue (its run loop, or `dispatch_main`); the
    /// thunk then finds itself on the main thread. Dropping the future first doesn't stop the call.
    pub fn call_on_main<R: Decode>(&self, entry: Entry, arguments: &mut Writer) -> AsyncCall<R> {
        self.call_on_main_keeping(entry, arguments, Vec::new())
    }

    /// [`Module::call_on_main`] for arguments that lend platform objects ([`lend`](super::lend)): `kept` holds a
    /// retain of each until the member has run, since the call outlives the caller's borrow. The buffers and closures
    /// among the arguments are kept by `arguments` ([`Writer::keep_handles`]).
    pub fn call_on_main_keeping<R: Decode>(
        &self,
        entry: Entry,
        arguments: &mut Writer,
        kept: Vec<Option<SharedRef>>,
    ) -> AsyncCall<R> {
        self.on_main(entry, arguments, kept, decode_all::<R>)
    }

    /// [`Module::call_on_main_keeping`] for a member whose result is a platform object (`SharedRef<T>`).
    pub fn call_on_main_shared_ref(
        &self,
        entry: Entry,
        arguments: &mut Writer,
        kept: Vec<Option<SharedRef>>,
    ) -> AsyncCall<SharedRef> {
        self.on_main(entry, arguments, kept, |bytes| decode_all::<shared_ref::Given>(bytes).map(|given| given.0))
    }

    /// [`Module::call_on_main_shared_ref`] for an optional result (`SharedRef<T>?`).
    pub fn call_on_main_opt_shared_ref(
        &self,
        entry: Entry,
        arguments: &mut Writer,
        kept: Vec<Option<SharedRef>>,
    ) -> AsyncCall<Option<SharedRef>> {
        self.on_main(entry, arguments, kept, |bytes| {
            decode_all::<shared_ref::GivenOptional>(bytes).map(|given| given.0)
        })
    }

    fn on_main<R>(
        &self,
        entry: Entry,
        arguments: &mut Writer,
        kept: Vec<Option<SharedRef>>,
        decode: fn(&[u8]) -> Result<R>,
    ) -> AsyncCall<R> {
        struct Job {
            complete: extern "C" fn(*mut c_void, i32, *const u8, usize),
            thunk: BufferThunk,
            instance: usize,
            arguments: Vec<u8>,
            context: *mut c_void,
            _kept: (Vec<Option<SharedRef>>, Vec<Box<dyn std::any::Any + Send>>),
        }
        extern "C" fn run(job: *mut c_void) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let job = unsafe { Box::from_raw(job as *mut Job) };
                super::rexc_buf::with_stack_buf(|out| {
                    let status =
                        (job.thunk)(job.instance as *const c_void, job.arguments.as_ptr(), job.arguments.len(), out);
                    let bytes = out.as_slice();
                    (job.complete)(job.context, status, bytes.as_ptr(), bytes.len());
                });
            }));
        }
        extern "C" {
            static _dispatch_main_q: c_void;
            fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
        }
        let shared = Shared::new(decode);
        let job = Box::new(Job {
            complete: complete::<R>,
            thunk: unsafe { std::mem::transmute::<*const c_void, BufferThunk>(entry.get()) },
            instance: self.instance as usize,
            arguments: arguments.bytes().to_vec(),
            context: Arc::into_raw(shared.clone()) as *mut c_void,
            _kept: (kept, arguments.take_kept()),
        });
        unsafe { dispatch_async_f(&_dispatch_main_q, Box::into_raw(job) as *mut c_void, run) };
        AsyncCall::remote(shared, std::ptr::null_mut(), None)
    }

    /// Runs a direct-ABI sync `@MainActor` thunk on the main dispatch queue without encoding/decoding a buffer.
    #[doc(hidden)]
    pub fn run_on_main_direct<R, F>(&self, run_thunk: F) -> AsyncCall<R>
    where
        R: Send + 'static,
        F: FnOnce(*const c_void) -> Result<R> + Send + 'static,
    {
        struct Job<R, F> {
            shared: Arc<Shared<R>>,
            instance: usize,
            run_thunk: F,
        }
        extern "C" fn run<R, F: FnOnce(*const c_void) -> Result<R>>(job: *mut c_void) {
            let Job { shared, instance, run_thunk } = *unsafe { Box::from_raw(job as *mut Job<R, F>) };
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_thunk(instance as *const c_void)
            })) {
                Ok(result) => result,
                Err(panic) => Err(Error::new("ERR_REXC_PANIC", crate::panic_message(&*panic))),
            };
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                shared.complete_direct(result);
            }));
        }
        extern "C" {
            static _dispatch_main_q: c_void;
            fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
        }
        let shared = Shared::new_direct();
        let job = Box::new(Job { shared: shared.clone(), instance: self.instance as usize, run_thunk });
        unsafe { dispatch_async_f(&_dispatch_main_q, Box::into_raw(job) as *mut c_void, run::<R, F>) };
        AsyncCall::remote(shared, std::ptr::null_mut(), None)
    }

    /// Adds a listener of a Swift `@Event`. It runs on the thread that sends the event, with the payload or the error
    /// of decoding it; dropping the subscription removes it, and no delivery starts after that.
    pub fn subscribe<P, F>(&self, event: &str, listener: F) -> Subscription
    where
        P: Decode,
        F: Fn(Result<P>) + Send + Sync + 'static,
    {
        extern "C" fn deliver<P: Decode, F: Fn(Result<P>) + Send + Sync>(
            context: *mut c_void,
            ptr: *const u8,
            len: usize,
        ) {
            let listener = unsafe { &*(context as *const F) };
            let bytes = if ptr.is_null() || len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(ptr, len) } };
            // A panic must not unwind into Swift.
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| listener(decode_lent::<P>(bytes)))).is_err() {
                eprintln!("Rexc: an event listener panicked");
            }
        }
        extern "C" fn drop_listener<F>(context: *mut c_void) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                drop(unsafe { Box::from_raw(context as *mut F) });
            }));
        }
        unsafe fn unsubscribe(instance: *const c_void, token: u64) {
            rexc_apple_event_unsubscribe(instance, token);
        }

        let context = Box::into_raw(Box::new(listener)) as *mut c_void;
        let token = unsafe {
            rexc_apple_event_subscribe(
                self.instance,
                event.as_ptr(),
                event.len(),
                context,
                deliver::<P, F>,
                drop_listener::<F>,
            )
        };
        Subscription {
            inner: Some(SubscriptionInner::Apple { instance: self.instance as usize, token, unsubscribe }),
        }
    }
}

enum SubscriptionInner {
    Apple { instance: usize, token: u64, unsubscribe: unsafe fn(*const c_void, u64) },
    Fn(Box<dyn FnOnce() + Send + Sync>),
}

/// A listener of a Swift `@Event`. Dropping it removes the listener.
pub struct Subscription {
    inner: Option<SubscriptionInner>,
}

impl Subscription {
    /// A subscription to a listener that Rust keeps, such as a mock module's: dropping it runs `remove`.
    pub fn from_fn(remove: impl FnOnce() + Send + Sync + 'static) -> Subscription {
        Subscription { inner: Some(SubscriptionInner::Fn(Box::new(remove))) }
    }
}

unsafe impl Send for Subscription {}
unsafe impl Sync for Subscription {}

impl Drop for Subscription {
    fn drop(&mut self) {
        match self.inner.take() {
            Some(SubscriptionInner::Apple { instance, token, unsubscribe }) => unsafe {
                unsubscribe(instance as *const c_void, token);
            },
            Some(SubscriptionInner::Fn(remove)) => remove(),
            None => {}
        }
    }
}
