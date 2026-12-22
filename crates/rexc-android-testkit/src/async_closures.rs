use crate::generated::RexcTest;
use crate::jni::{host, new_string, show, JNIEnv, JString};
use rexc::android::Host;
use rexc::{block_on, poll_once, AsyncClosure, Closure};
use std::ffi::c_void;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

// --- Async closures and Promise results ------------------------------------------------------------

/// A future that is ready `ms` after its first poll, woken from a thread of its own (not a JVM thread).
pub(crate) struct Delay {
    ms: u64,
    started: Option<Arc<AtomicBool>>,
}

pub(crate) fn delay(ms: u64) -> Delay {
    Delay { ms, started: None }
}

impl std::future::Future for Delay {
    type Output = ();
    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        match &self.started {
            Some(done) if done.load(Ordering::SeqCst) => std::task::Poll::Ready(()),
            Some(_) => std::task::Poll::Pending,
            None => {
                let done = Arc::new(AtomicBool::new(false));
                let (flag, waker, ms) = (done.clone(), cx.waker().clone(), self.ms);
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    flag.store(true, Ordering::SeqCst);
                    waker.wake();
                });
                self.started = Some(done);
                std::task::Poll::Pending
            }
        }
    }
}

/// Counts futures dropped before they finished.
static ASYNC_DROPPED: AtomicUsize = AtomicUsize::new(0);

struct DropCounter(bool);

impl Drop for DropCounter {
    fn drop(&mut self) {
        if !self.0 {
            ASYNC_DROPPED.fetch_add(1, Ordering::SeqCst);
        }
    }
}

fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !condition() {
        if std::time::Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    true
}

pub fn async_closure_report(host: &Host) -> String {
    let mut out = String::new();
    let rexc = RexcTest::bind(host).expect("bind");
    let error = |e: rexc::Error| format!("Err({})", e.code);

    // 1. Ready at the first poll: Kotlin gets the value without suspending.
    let ready = AsyncClosure::new_in(host, |x: i32| async move { Ok(x + 1) });
    let _ = writeln!(out, "ready: {}", show(block_on(rexc.await_closure(&ready, 41, 0))));

    // 2. Pending, then woken from a non-JVM thread; Kotlin resumes there.
    let later = AsyncClosure::new_in(host, |x: i32| async move {
        delay(20).await;
        Ok(x * 2)
    });
    let _ = writeln!(out, "pending: {}", show(block_on(rexc.await_closure(&later, 42, 0))));

    // 3. Errors, ready and late: a coded RexcCallException in Kotlin.
    let failing = AsyncClosure::new_in(host, |x: i32| async move {
        if x > 0 {
            delay(5).await;
        }
        Err::<i32, _>(rexc::Error::new("E_ASYNC", &format!("bad {x}")))
    });
    let _ = writeln!(out, "error now: {}", show(block_on(rexc.await_closure(&failing, 0, 0))));
    let _ = writeln!(out, "error later: {}", show(block_on(rexc.await_closure(&failing, 1, 0))));

    // 4. Rust gives up: the Kotlin coroutine is cancelled.
    let giving_up = AsyncClosure::new_in(host, |_: i32| async move {
        delay(5).await;
        Err::<i32, _>(rexc::Error::cancelled("rust gave up"))
    });
    let _ = writeln!(out, "rust cancels: {}", show(block_on(rexc.await_closure(&giving_up, 1, 0))));

    // 5. Kotlin gives up (withTimeout): the Rust future is dropped, not settled.
    ASYNC_DROPPED.store(0, Ordering::SeqCst);
    let slow = AsyncClosure::new_in(host, |x: i32| async move {
        let mut guard = DropCounter(false);
        delay(5_000).await;
        guard.0 = true;
        Ok(x)
    });
    let _ = writeln!(out, "kotlin cancels: {}", show(block_on(rexc.await_closure(&slow, 1, 50))));
    let dropped = wait_until(|| ASYNC_DROPPED.load(Ordering::SeqCst) == 1);
    let _ = writeln!(out, "future dropped: {dropped} pending={}", rexc::android::pending_async_calls());

    // 6. The closure dropped while a call is pending: that call finishes; new calls fail.
    let held = AsyncClosure::new_in(host, |x: i32| async move {
        delay(30).await;
        Ok(x * 10)
    });
    let _ = writeln!(out, "onAsync: {}", show(rexc.on_async(&held)));
    let mut first = Box::pin(rexc.call_async_handler(5));
    let started = poll_once(&mut first).is_pending();
    drop(held);
    let _ = writeln!(out, "dropped while pending: started={started} result={}", show(block_on(first)));
    let _ = writeln!(out, "after drop: {}", show(block_on(rexc.call_async_handler(6))));

    // 7. Promise results: a Promise<Int> member settled later on a Kotlin thread.
    let _ = writeln!(out, "tripleLater: {}", show(block_on(rexc.triple_later(4, 10))));
    let _ = writeln!(out, "tripleLater rejects: {}", block_on(rexc.triple_later(-1, 5)).map_err(error).unwrap_err());
    let mut abandoned = Box::pin(rexc.triple_later(9, 30));
    let _ = poll_once(&mut abandoned);
    drop(abandoned);
    let _ = writeln!(out, "after abandoning one: {}", show(block_on(rexc.triple_later(2, 0))));

    // 8. (Int) -> Promise<Int>: the module hands the closure's promise back; Rust awaits it.
    let _ = writeln!(out, "relay now: {}", show(block_on(rexc.relay(&ready, 6))));
    let _ = writeln!(out, "relay later: {}", show(block_on(rexc.relay(&later, 7))));
    let _ = writeln!(out, "relay error: {}", block_on(rexc.relay(&failing, 1)).map_err(error).unwrap_err());
    let _ = writeln!(out, "relay rust cancels: {}", block_on(rexc.relay(&giving_up, 1)).map_err(error).unwrap_err());

    // 9. Over 256 KiB: a closure argument both ways, and an async result ready now and later.
    let big = "x".repeat(300_000);
    let length = Closure::new_in(host, |text: String| text.len() as i32);
    let _ = writeln!(out, "sync closure 300 KB argument: {}", show(rexc.text_length(&length, &big)));
    let echo_now = AsyncClosure::new_in(host, |text: String| async move { Ok(format!("{text}{text}")) });
    let echo_later = AsyncClosure::new_in(host, |text: String| async move {
        delay(5).await;
        Ok(format!("{text}{text}"))
    });
    let _ = writeln!(out, "async 300 KB in, 600 KB out now: {}", show(block_on(rexc.await_text(&echo_now, &big))));
    let _ = writeln!(out, "async 300 KB in, 600 KB out later: {}", show(block_on(rexc.await_text(&echo_later, &big))));
    let _ = writeln!(out, "small after: {}", show(block_on(rexc.await_closure(&ready, 1, 0))));
    let _ = writeln!(out, "pending at end: {}", rexc::android::pending_async_calls());
    out
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_asyncClosures(
    env: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
) -> JString {
    new_string(env, &async_closure_report(&host(api, h)))
}
