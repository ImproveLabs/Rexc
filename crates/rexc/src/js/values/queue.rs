//! Completions and listeners' calls from any thread, on their way to the page.
use super::call::ValueCall;
use crate::js::abi::{Job, Raw};
use crate::js::host::Event;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Runs on whatever thread gave the page something, once until the page's thread takes it.
pub(super) type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct State {
    waiting: VecDeque<Event>,
    closed: bool,
}

pub(super) struct Queue {
    state: Mutex<State>,
    wake: Wake,
}

pub(super) struct Ticket {
    queue: Arc<Queue>,
    id: u64,
    listener: bool,
}

impl Queue {
    pub fn new(wake: Wake) -> Arc<Self> {
        Arc::new(Self { state: Mutex::default(), wake })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, event: Event) {
        let mut state = self.lock();
        if state.closed {
            drop(state);
            // Releasing the job can drop a Rust listener, which pushes again.
            drop(event);
            return;
        }
        state.waiting.push_back(event);
        let first = state.waiting.len() == 1;
        drop(state);
        if first {
            (self.wake)();
        }
    }

    /// The oldest events, `most` at most. The rest wake the page's thread again.
    pub fn take(&self, most: usize) -> Vec<Event> {
        let mut state = self.lock();
        let count = state.waiting.len().min(most);
        let taken = state.waiting.drain(..count).collect();
        let more = !state.waiting.is_empty();
        drop(state);
        if more {
            (self.wake)();
        }
        taken
    }

    /// Discards what waits. Later posts are released at once.
    pub fn close(&self) {
        let discarded = {
            let mut state = self.lock();
            state.closed = true;
            std::mem::take(&mut state.waiting)
        };
        drop(discarded);
    }
}

/// # Safety
/// `raw` must be a ticket from `listen` or `start` that has not been released.
pub(super) unsafe extern "C" fn post(raw: Raw, method: u32, job: Job) {
    let ticket = &*raw.cast::<Ticket>();
    let event = Event { id: ticket.id, listener: ticket.listener, method, job: Some(job) };
    let _ = catch_unwind(AssertUnwindSafe(|| ticket.queue.push(event)));
}

/// # Safety
/// `raw` must be a ticket from `listen` or `start`, released once after its final post.
pub(super) unsafe extern "C" fn release(raw: Raw) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let ticket = Box::from_raw(raw.cast::<Ticket>());
        if ticket.listener {
            ticket.queue.push(Event { id: ticket.id, listener: true, method: 0, job: None });
        }
    }));
}

pub(super) fn ticket(call: &ValueCall<'_>, id: u64, listener: bool) -> Raw {
    Box::into_raw(Box::new(Ticket { queue: Arc::clone(&call.scope.queue), id, listener })).cast()
}
