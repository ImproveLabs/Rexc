//! Closures JavaScript keeps by id, for the tests of what frees them.

use std::future::poll_fn;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

/// How many closure functions are alive: each captures one of these.
static LIVE: AtomicI32 = AtomicI32::new(0);

struct Captured;

impl Captured {
    fn new() -> Self {
        LIVE.fetch_add(1, Ordering::Relaxed);
        Captured
    }
}

impl Drop for Captured {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

enum Kept {
    Sync(rexc::Closure<(i32,), i32>, rexc::HeldClosure<(i32,), i32>),
    Async(rexc::AsyncClosure<(i32,), i32>, rexc::HeldAsyncClosure<(i32,), i32>),
}

static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
static HELD: Mutex<Vec<Box<dyn Fn() -> bool + Send>>> = Mutex::new(Vec::new());
static GATE: Mutex<(bool, Vec<Waker>)> = Mutex::new((false, Vec::new()));

pub(crate) fn live() -> i32 {
    LIVE.load(Ordering::Relaxed)
}

/// Makes a closure and keeps it: the id JavaScript calls it by.
pub(crate) fn keep(is_async: bool) -> i32 {
    let captured = Arc::new(Captured::new());
    let (id, kept) = if is_async {
        let closure = rexc::AsyncClosure::new(move |n: i32| {
            let captured = captured.clone();
            async move {
                poll_fn(|context| {
                    let mut gate = GATE.lock().unwrap();
                    if gate.0 {
                        return Poll::Ready(());
                    }
                    gate.1.push(context.waker().clone());
                    Poll::Pending
                })
                .await;
                let _captured = captured;
                if n < 0 {
                    return Err(rexc::Error::new("ERR_NEGATIVE", "negative"));
                }
                Ok(n + 1)
            }
        });
        let held = closure.hold();
        (closure.js_id(), Kept::Async(closure, held))
    } else {
        let closure = rexc::Closure::try_new(move |n: i32| {
            let _captured = &captured;
            if n < 0 {
                return Err(rexc::Error::new("ERR_NEGATIVE", "negative"));
            }
            Ok(n + 1)
        });
        let held = closure.hold();
        (closure.js_id(), Kept::Sync(closure, held))
    };
    KEPT.lock().unwrap().push(kept);
    id
}

/// Drops or detaches every closure, with a `Held` one left behind for each when `hold`.
pub(crate) fn let_go(detach: bool, hold: bool) {
    let kept = std::mem::take(&mut *KEPT.lock().unwrap());
    for closure in kept {
        match closure {
            Kept::Sync(closure, held) => {
                if hold {
                    let held = held.clone();
                    HELD.lock().unwrap().push(Box::new(move || held.call((1,)).is_ok_and(|n| n == 2)));
                }
                if detach {
                    closure.detach();
                }
            }
            Kept::Async(closure, held) => {
                if hold {
                    let held = held.clone();
                    HELD.lock().unwrap().push(Box::new(move || !held.is_revoked()));
                }
                if detach {
                    closure.detach();
                }
            }
        }
    }
}

/// How many held closures can still be called; lets go of them all.
pub(crate) fn drop_held() -> i32 {
    let held = std::mem::take(&mut *HELD.lock().unwrap());
    held.iter().filter(|callable| callable()).count() as i32
}

/// Lets the async closures' futures finish, or makes later ones wait.
pub(crate) fn set_gate(open: bool) {
    let wakers = {
        let mut gate = GATE.lock().unwrap();
        gate.0 = open;
        std::mem::take(&mut gate.1)
    };
    wakers.into_iter().for_each(Waker::wake);
}
