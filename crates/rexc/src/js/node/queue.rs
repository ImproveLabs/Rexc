//! Completions and listener calls from any thread reach the JavaScript thread through one thread-safe function per
//! environment, which drains the queue in batches. Tickets held on other threads never point at an engine value.
use super::call::{ok, NodeCall};
use super::scope::Scope;
use crate::js::abi::{Job, Raw};
use napi_sys::{self as sys, napi_env, napi_value, ThreadsafeFunctionCallMode, ThreadsafeFunctionReleaseMode};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

pub(super) struct Event {
    pub id: u64,
    pub listener: bool,
    pub method: u32,
    /// None for a released listener.
    pub job: Option<Job>,
}

// The job's payload is Send by construction (Target::send requires it), and run is a plain function.
unsafe impl Send for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            unsafe { (job.payload.release)(job.payload.data) }
        }
    }
}

struct State {
    pending: Vec<Event>,
    function: sys::napi_threadsafe_function,
}

// The thread-safe function may be called from any thread; it is released only under the lock.
unsafe impl Send for State {}

pub(super) struct Queue {
    state: Mutex<State>,
}

pub(super) struct Ticket {
    pub queue: Arc<Queue>,
    pub id: u64,
    pub listener: bool,
}

impl Queue {
    /// One thread-safe function per environment. It starts unreferenced: only pending calls and held listeners keep
    /// the event loop alive.
    pub fn new(env: napi_env) -> Option<Arc<Self>> {
        let mut function = std::ptr::null_mut();
        let name = super::call::string(env, "rexc");
        let created = ok(unsafe {
            sys::napi_create_threadsafe_function(
                env,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                name,
                0,
                1,
                std::ptr::null_mut(),
                None,
                std::ptr::null_mut(),
                Some(drain),
                &mut function,
            )
        });
        if !created {
            return None;
        }
        unsafe { sys::napi_unref_threadsafe_function(env, function) };
        Some(Arc::new(Self { state: Mutex::new(State { pending: Vec::new(), function }) }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn push(&self, event: Event) {
        let mut state = self.lock();
        if state.function.is_null() {
            drop(state);
            // Releasing the job can drop a Rust listener, which pushes again.
            drop(event);
            return;
        }
        state.pending.push(event);
        if state.pending.len() == 1 {
            let status = unsafe {
                sys::napi_call_threadsafe_function(
                    state.function,
                    std::ptr::null_mut(),
                    ThreadsafeFunctionCallMode::nonblocking,
                )
            };
            if status == sys::Status::napi_closing {
                // The environment is going, and nothing will drain the queue again. The function may not be used after
                // this status, which also counts as this thread's release of it.
                state.function = std::ptr::null_mut();
                let discarded = std::mem::take(&mut state.pending);
                drop(state);
                drop(discarded);
            }
        }
    }

    /// On the JavaScript thread.
    pub fn set_alive(&self, env: napi_env, alive: bool) {
        let state = self.lock();
        if state.function.is_null() {
            return;
        }
        unsafe {
            if alive {
                sys::napi_ref_threadsafe_function(env, state.function);
            } else {
                sys::napi_unref_threadsafe_function(env, state.function);
            }
        }
    }

    /// Discards what is queued. Later posts are released at once.
    pub fn close(&self) {
        let discarded = {
            let mut state = self.lock();
            let function = std::mem::replace(&mut state.function, std::ptr::null_mut());
            if !function.is_null() {
                unsafe { sys::napi_release_threadsafe_function(function, ThreadsafeFunctionReleaseMode::abort) };
            }
            std::mem::take(&mut state.pending)
        };
        drop(discarded);
    }

    fn take(&self) -> Vec<Event> {
        std::mem::take(&mut self.lock().pending)
    }
}

unsafe extern "C" fn drain(env: napi_env, _: napi_value, _: *mut c_void, _: *mut c_void) {
    if env.is_null() {
        return;
    }
    let Some(scope) = Scope::get(env) else { return };
    let batch = scope.queue.take();
    let mut events = batch.into_iter().peekable();
    while events.peek().is_some() && !scope.closed.get() {
        let mut handles = std::ptr::null_mut();
        sys::napi_open_handle_scope(env, &mut handles);
        for _ in 0..256 {
            if scope.closed.get() {
                break;
            }
            let Some(mut event) = events.next() else { break };
            let _ = catch_unwind(AssertUnwindSafe(|| scope.deliver(&mut event)));
        }
        sys::napi_close_handle_scope(env, handles);
    }
    drop(events);
}

/// # Safety
/// `raw` must be a ticket from `listen` or `start` that has not been released.
pub(super) unsafe extern "C" fn post(raw: *mut c_void, method: u32, job: Job) {
    let ticket = &*raw.cast::<Ticket>();
    let event = Event { id: ticket.id, listener: ticket.listener, method, job: Some(job) };
    let _ = catch_unwind(AssertUnwindSafe(|| ticket.queue.push(event)));
}

/// # Safety
/// `raw` must be a ticket from `listen` or `start`, released once after its final post.
pub(super) unsafe extern "C" fn release(raw: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let ticket = Box::from_raw(raw.cast::<Ticket>());
        if ticket.listener {
            ticket.queue.push(Event { id: ticket.id, listener: true, method: 0, job: None });
        }
    }));
}

pub(super) fn ticket(call: &NodeCall, id: u64, listener: bool) -> Raw {
    Box::into_raw(Box::new(Ticket { queue: call.scope().queue.clone(), id, listener })).cast()
}
