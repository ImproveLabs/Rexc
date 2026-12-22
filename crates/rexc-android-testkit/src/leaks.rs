//! What must not pile up: scenarios `LeakTest` runs over and over while it counts the JVM's global references, the
//! calls still pending and this library's live allocations (`liveAllocations`).

use std::ffi::c_void;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use rexc::android::{Call, Host};
use rexc::{block_on, AsyncClosure, Closure, RexcBuffer};

use crate::buffers::live_allocations;
use crate::generated::{Point, RexcBuffers, RexcTest, Tick};
use crate::jni::{get_string, host, new_string, JNIEnv, JString};

/// Futures of [`Never`] that are alive, and the wakers they left.
static FUTURES: AtomicI64 = AtomicI64::new(0);
static WAKERS: Mutex<Vec<Waker>> = Mutex::new(Vec::new());

/// Never ready; counted while it lives.
struct Never;

impl Never {
    fn new() -> Never {
        FUTURES.fetch_add(1, Ordering::SeqCst);
        Never
    }
}

impl Drop for Never {
    fn drop(&mut self) {
        FUTURES.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Future for Never {
    type Output = i32;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<i32> {
        WAKERS.lock().unwrap().push(cx.waker().clone());
        Poll::Pending
    }
}

/// Runs `scenario` `times` times and returns what the last one saw.
pub fn run(host: &Host, scenario: &str, times: i32) -> rexc::Result<String> {
    let rexc = RexcTest::bind(host)?;
    let buffers = RexcBuffers::bind(host)?;
    let mut seen = String::new();
    for _ in 0..times {
        seen = match scenario {
            // A result over 256 KiB, which crosses in a direct buffer of its own.
            "overflow" => rexc.many_points(20_000)?.len().to_string(),
            // A String result and a ByteArray result too large for a thread to keep.
            "large" => {
                let text = rexc.greet(&"x".repeat(300_000))?.len();
                format!("{text},{}", rexc.reversed_bytes(&vec![1; 300_000])?.len())
            }
            // The module hands the closure a list whose second element can't be read (`BufferModule.brokenFrames`).
            "refused arguments" => {
                let sizes = Closure::new_in(host, |buffers: Vec<RexcBuffer>| buffers.len() as i32);
                format!("{:?}", buffers.with_frames(&sizes).map_err(|e| e.code.clone()))
            }
            // Buffers inside a buffered argument, of a call that is then not made.
            "buffer list argument" => {
                let list = vec![buffers.frame()?, buffers.frame()?];
                let signature =
                    RexcTest::signatures().iter().find(|s| s.name == "centroid").unwrap().android().unwrap();
                let member = host.module("RexcTest")?.function("centroid", &signature)?;
                drop(Call::new(&member).arg(&list));
                list.len().to_string()
            }
            // A buffer Kotlin can't take: a closure's result.
            "buffer from a closure" => {
                let frame = buffers.frame()?;
                let make = Closure::new_in(host, move || frame.clone());
                buffers.with_made_frame(&make).unwrap_err().to_string()
            }
            // The event's start hook throws (`RexcTestModule.whenObserved`).
            "failed subscribe" => {
                format!("{:?}", rexc.on_tick(|_| {}).map(|_| ()).map_err(|e| e.code.clone()))
            }
            // An emit from inside a subscriber, larger than the payload the next subscriber is still to get.
            "nested emit" => nested_emit(host)?,
            // Results this large can't be handed over: `LeakTest` has taken the JVM's direct memory.
            "no memory for a result" => {
                let echo = AsyncClosure::new_in(host, |text: String| async move {
                    crate::async_closures::delay(5).await;
                    Ok(text.repeat(1_000_000))
                });
                format!("{:?}", block_on(rexc.await_text(&echo, "12345678")).map(|_| ()).map_err(|_| "error"))
            }
            other => panic!("no scenario {other}"),
        };
    }
    Ok(seen)
}

fn nested_emit(host: &Host) -> rexc::Result<String> {
    let rexc = Arc::new(RexcTest::bind(host)?);
    let labels = Arc::new(Mutex::new(Vec::new()));
    let subscribe = |inner: Option<Arc<RexcTest>>| {
        let labels = labels.clone();
        rexc.on_tick(move |tick| {
            let tick = tick.expect("payload");
            if let (Some(inner), true) = (&inner, tick.count == 1) {
                let _ = inner.echo_tick(&Tick { count: 2, label: "b".repeat(200_000), at: None });
            }
            let same = tick.label.bytes().all(|b| b == tick.label.as_bytes()[0]);
            labels.lock().unwrap().push(format!("{}:{}:{same}", tick.count, tick.label.len()));
        })
    };
    let first = subscribe(Some(rexc.clone()))?;
    let second = subscribe(None)?;
    rexc.echo_tick(&Tick { count: 1, label: "a".repeat(1_000), at: Some(Point { x: 1.0, y: 2.0 }) })?;
    drop((first, second));
    let seen = labels.lock().unwrap().join(" ");
    Ok(seen)
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_leakScenario(
    env: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
    scenario: JString,
    times: i32,
) -> JString {
    let scenario = get_string(env, scenario);
    let report = run(&host(api, h), &scenario, times).unwrap_or_else(|error| format!("Err({error})"));
    new_string(env, &report)
}

/// Rust allocations made since the first call of this and still alive, on every thread.
#[no_mangle]
pub extern "system" fn Java_rexc_test_RustKit_liveAllocations(_: JNIEnv, _: *mut c_void) -> i64 {
    live_allocations()
}

/// Gives `RexcTest` an async handler that never settles (`onAsync`), and that calls `blockFor` before it makes its
/// future: where a test can act in the middle of the call that starts it. The handle is for `dropNeverHandler`.
#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_installNeverHandler(
    _: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
) -> i64 {
    let host = host(api, h);
    let rexc = Arc::new(RexcTest::bind(&host).expect("bind"));
    let inner = rexc.clone();
    let never = AsyncClosure::new_in(&host, move |_: i32| {
        let _ = inner.block_for(0);
        let never = Never::new();
        async move { Ok(never.await) }
    });
    rexc.on_async(&never).expect("onAsync");
    Box::into_raw(Box::new(never)) as i64
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_dropNeverHandler(_: JNIEnv, _: *mut c_void, handle: i64) {
    drop(Box::from_raw(handle as *mut AsyncClosure<(i32,), i32>));
}

/// Wakes every future the never-settling handler left waiting.
#[no_mangle]
pub extern "system" fn Java_rexc_test_RustKit_wakeNever(_: JNIEnv, _: *mut c_void) {
    let wakers = std::mem::take(&mut *WAKERS.lock().unwrap());
    wakers.into_iter().for_each(Waker::wake);
}

/// `futures=.. pending=..`: futures of the never-settling handler still alive, and async closure calls still pending.
#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_neverReport(env: JNIEnv, _: *mut c_void) -> JString {
    WAKERS.lock().unwrap().clear();
    let report = format!("futures={} pending={}", FUTURES.load(Ordering::SeqCst), rexc::android::pending_async_calls());
    new_string(env, &report)
}
