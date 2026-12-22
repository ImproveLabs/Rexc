//! Rexc buffers on Android: the frame-loop, call-scoped, lifetime, thread and drift scenarios the JVM and
//! ART tests run, and their benchmarks. The layouts are shaped like a
//! hand-tracking frame loop's: `Wrist` is a wrist packet and `Gesture` a gesture packet.
//!
//! The Kotlin views (`rexc.test.buffers`) are generated from these layouts by [`kotlin_views`] and
//! checked in; `cargo test` fails when they are out of date (`REXC_REGENERATE=1` rewrites them).

use std::alloc::{GlobalAlloc, Layout as AllocLayout, System};
use std::ffi::c_void;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rexc::android::{Call, Host, Kind};
use rexc::rexc_buffer::{self, Bound, Region, RegionExt};
use rexc::{AsyncClosure, Closure, RexcBuffer};

pub use crate::buffer_layouts::*;
use crate::generated::RexcBuffers;
use crate::{get_string, host, new_string, JNIEnv, JString};

// --- Counting allocations (Rust side) -----------------------------------------------------------

/// The test kit's allocator: the system's, counting while [`COUNTING`] is set.
pub struct Counting;

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);
/// Allocations less deallocations since [`live_allocations`] was first asked, which sets [`TRACKING`] for good.
static TRACKING: AtomicBool = AtomicBool::new(false);
static LIVE: AtomicI64 = AtomicI64::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: AllocLayout) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        if TRACKING.load(Ordering::Relaxed) {
            LIVE.fetch_add(1, Ordering::Relaxed);
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: AllocLayout) {
        if TRACKING.load(Ordering::Relaxed) {
            LIVE.fetch_sub(1, Ordering::Relaxed);
        }
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: AllocLayout, size: usize) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        System.realloc(ptr, layout, size)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// This library's allocations still alive among those made since the first call: compared with itself, whether something
/// piles up.
pub fn live_allocations() -> i64 {
    TRACKING.store(true, Ordering::SeqCst);
    LIVE.load(Ordering::SeqCst)
}

/// Runs `block` and returns its result with the Rust heap allocations it made (on any thread).
pub fn count_allocations<T>(block: impl FnOnce() -> T) -> (T, u64) {
    let before = ALLOCATIONS.load(Ordering::SeqCst);
    COUNTING.store(true, Ordering::SeqCst);
    let value = block();
    COUNTING.store(false, Ordering::SeqCst);
    (value, ALLOCATIONS.load(Ordering::SeqCst) - before)
}

// --- Scenarios ----------------------------------------------------------------------------------

fn line<T: std::fmt::Display>(out: &mut String, key: &str, value: T) {
    // Fixed width, so two reports that differ only in numbers are the same size (the frame-loop
    // test compares the Kotlin bytes of two runs).
    let _ = writeln!(out, "{key}={value:>16}");
}

/// The Rust-driven frame loop: one hand-over, then per frame one call (`exchange`: Kotlin checks the
/// last frame's commands and writes the next input) and Rust's computation over the shared memory.
pub fn frame_loop(host: &Host, frames: i32) -> rexc::Result<String> {
    let module = RexcBuffers::bind(host)?;
    let frame = Bound::<_, Frame>::new(module.fresh_frame()?).map_err(buffer_error)?;
    let view = frame.view();
    for tick in 1..=200 {
        module.exchange(tick)?;
        compute(&view);
    }
    module.reset_checks()?;
    // Kotlin's per-thread allocation counter read right around the loop; reading it costs the same
    // each time, so the cost of one read is measured and taken off.
    let k0 = module.allocated_bytes()?;
    let k1 = module.allocated_bytes()?;
    let start = Instant::now();
    let (status, allocations) = count_allocations(|| -> rexc::Result<()> {
        for tick in 201..=200 + frames {
            module.exchange(tick)?;
            compute(&view);
        }
        Ok(())
    });
    let elapsed = start.elapsed();
    let k2 = module.allocated_bytes()?;
    status?;
    let kotlin_bytes = if k0 < 0 { -1 } else { (k2 - k1) - (k1 - k0) };
    module.exchange(201 + frames)?; // Kotlin checks the last frame
    let mut out = String::new();
    line(&mut out, "frames", frames);
    line(&mut out, "checked", module.checked()?);
    line(&mut out, "errors", module.errors()?);
    line(&mut out, "first_error", module.first_error()?);
    line(&mut out, "rust_allocations", allocations);
    line(&mut out, "kotlin_bytes", kotlin_bytes);
    line(&mut out, "ns_per_frame", format!("{:.1}", elapsed.as_nanos() as f64 / frames as f64));
    Ok(out)
}

fn buffer_error(error: rexc_buffer::Error) -> rexc::Error {
    rexc::Error::new(&error.code, &error.message)
}

/// The call-scoped path: Rust allocates `len` bytes (Kotlin's memory), writes a pattern, passes the
/// buffer to a `@Rexc` member that writes into it and returns it. Checks that Kotlin saw Rust's bytes,
/// Rust sees Kotlin's, and both saw one address.
pub fn call_scoped(host: &Host, len: usize) -> rexc::Result<String> {
    let module = RexcBuffers::bind(host)?;
    let buffer = RexcBuffer::allocate_in(host, len)?;
    let address = buffer.as_ptr() as i64;
    // A pattern Kotlin sums: one byte per 4 KiB page.
    let bytes = buffer.bytes();
    let mut expected = 0i64;
    for (page, offset) in (0..len).step_by(4096).enumerate() {
        let value = (page % 251) as u8;
        bytes.write(offset, &[value]).map_err(buffer_error)?;
        expected += value as i64;
    }
    let kotlin_sum = module.sum(&buffer, 4096)?;
    let returned = module.touch(&buffer, (len - 1) as i32, 0x5a)?;
    let kotlin_address = module.last_address()?;
    let mut last = [0u8];
    returned.bytes().read(len - 1, &mut last).map_err(buffer_error)?;
    let mut out = String::new();
    line(&mut out, "len", len);
    line(&mut out, "same_address_in_kotlin", kotlin_address == address);
    line(&mut out, "same_address_returned", returned.as_ptr() as i64 == address);
    line(&mut out, "kotlin_saw_rust_bytes", kotlin_sum == expected);
    line(&mut out, "rust_sees_kotlin_byte", last[0] == 0x5a);
    // Time the call itself: the same cost at any size, since nothing is copied.
    let n = 20_000;
    let start = Instant::now();
    for _ in 0..n {
        drop(module.echo(&buffer)?);
    }
    line(&mut out, "echo_ns", format!("{:.1}", start.elapsed().as_nanos() as f64 / n as f64));
    // The copying path beside it: a ByteArray in and out (two copies of `len` bytes).
    let data = vec![1u8; len];
    let copies = if len > 4 << 20 { 20 } else { 200 };
    let start = Instant::now();
    for _ in 0..copies {
        std::hint::black_box(module.echo_bytes(&data)?);
    }
    line(&mut out, "echo_bytes_ns", format!("{:.1}", start.elapsed().as_nanos() as f64 / copies as f64));
    Ok(out)
}

/// Lifetime: what closing and dropping on each side do.
pub fn lifetime(host: &Host) -> rexc::Result<String> {
    let module = RexcBuffers::bind(host)?;
    let mut out = String::new();

    // A buffer Rust closes: views made before keep working; no new view; no hand-over.
    let buffer = RexcBuffer::allocate_in(host, Frame::SIZE)?;
    let early = buffer.view::<Frame>().map_err(buffer_error)?;
    buffer.close();
    early.seq().set(7);
    line(&mut out, "early_view_after_close", early.seq().get());
    line(&mut out, "view_after_close", code(buffer.view::<Frame>().map(|_| ()).map_err(buffer_error)));
    line(&mut out, "hand_over_after_close", code(module.take(&buffer)));
    line(&mut out, "kotlin_view_after_close", module.view_status(&RexcBuffer::allocate_in(host, 8)?)?);
    line(&mut out, "async_hand_over_after_close", code(rexc::block_on(module.sum_later(&buffer))));
    let open = RexcBuffer::allocate_in(host, 64)?;
    unsafe { *open.as_ptr() = 3 };
    line(&mut out, "async_hand_over_open", show_ok(rexc::block_on(module.sum_later(&open))));

    // A buffer Kotlin closes while Rust holds it.
    let frame = module.frame()?;
    let held = frame.view::<Frame>().map_err(buffer_error)?;
    module.close_frame()?;
    held.ack().set(9);
    line(&mut out, "rust_view_after_kotlin_close", held.ack().get());
    line(&mut out, "rust_new_view_after_kotlin_close", code(frame.view::<Frame>().map(|_| ()).map_err(buffer_error)));
    line(&mut out, "kotlin_hands_closed_buffer", code(module.frame().map(|_| ())));

    // Kotlin drops every reference while Rust holds one: the memory stays, and stays Rust's to use.
    let kept = module.fresh_frame()?;
    let kept_view = kept.view::<Frame>().map_err(buffer_error)?;
    kept_view.wrist().limit().set(2.5);
    module.forget_frame()?;
    line(&mut out, "collected_while_rust_holds", module.frame_collected()?);
    kept_view.wrist().limit().set(kept_view.wrist().limit().get() * 2.0);
    line(&mut out, "rust_value_after_kotlin_forgot", kept_view.wrist().limit().get());
    let clone = kept.clone();
    drop(kept);
    line(&mut out, "collected_while_a_clone_holds", module.frame_collected()?);
    drop(clone);
    line(&mut out, "collected_after_rust_let_go", module.frame_collected()?);

    // A buffer result Rust never reads: dropping the Outcome releases its reference.
    let raw = host.module(RexcBuffers::NAME)?;
    let fresh = raw.bind(
        Kind::Function,
        "freshFrame",
        &RexcBuffers::signatures().iter().find(|s| s.name == "freshFrame").unwrap().android().unwrap(),
    )?;
    drop(Call::new(&fresh).invoke()?); // the Outcome, unread
    module.forget_frame()?;
    line(&mut out, "collected_after_unread_result", module.frame_collected()?);

    // A suspend member's buffer result: Rust holds it as it holds a non-suspend one, and lets go when it drops it.
    let later = rexc::block_on(module.frame_later())?;
    let later_view = later.view::<Frame>().map_err(buffer_error)?;
    later_view.seq().set(11);
    module.forget_frame()?;
    line(
        &mut out,
        "async_result",
        format!("seq={} collected_while_held={}", later_view.seq().get(), module.frame_collected()?),
    );
    drop(later);
    line(&mut out, "async_result_collected_after_drop", module.frame_collected()?);
    // One that completed before anybody awaited it, then dropped unawaited: nothing is left holding the buffer.
    let unawaited = module.frame_now();
    module.forget_frame()?;
    drop(unawaited);
    line(&mut out, "async_result_unawaited_collected", module.frame_collected()?);
    line(&mut out, "async_result_closed", code(rexc::block_on(module.closed_later())));

    // A buffer lent to a closure is held for the call alone, however it crosses: as an argument, inside a list, or
    // to an async closure.
    let size = Closure::new_in(host, |buffer: RexcBuffer, tick: i32| buffer.len() as i32 + tick);
    line(&mut out, "closure_argument", module.with_frame(&size, 1)?);
    module.forget_frame()?;
    line(&mut out, "closure_argument_collected", module.frame_collected()?);
    let sizes = Closure::new_in(host, |buffers: Vec<RexcBuffer>| buffers.iter().map(|b| b.len() as i32).sum::<i32>());
    line(&mut out, "closure_list", module.with_frames(&sizes)?);
    module.forget_frame()?;
    line(&mut out, "closure_list_collected", module.frame_collected()?);
    let later = AsyncClosure::new_in(host, |buffer: RexcBuffer| async move { Ok(buffer.len() as i32) });
    line(&mut out, "async_closure_argument", rexc::block_on(module.with_frame_later(&later))?);
    module.forget_frame()?;
    line(&mut out, "async_closure_argument_collected", module.frame_collected()?);

    // One Rust keeps from a closure's argument outlives the call, until Rust drops it.
    let kept: Arc<Mutex<Option<RexcBuffer>>> = Arc::default();
    let keep = kept.clone();
    let hold = Closure::new_in(host, move |buffer: RexcBuffer, tick: i32| {
        *keep.lock().unwrap() = Some(buffer);
        tick
    });
    module.with_frame(&hold, 1)?;
    module.forget_frame()?;
    line(&mut out, "closure_argument_kept", !module.frame_collected()?);
    drop(kept.lock().unwrap().take());
    line(&mut out, "closure_argument_collected_after_drop", module.frame_collected()?);
    Ok(out)
}

fn show_ok<T: std::fmt::Debug>(result: rexc::Result<T>) -> String {
    match result {
        Ok(value) => format!("{value:?}"),
        Err(error) => error.code.clone(),
    }
}

fn code<T>(result: rexc::Result<T>) -> String {
    match result {
        Ok(_) => "ok".into(),
        Err(error) => error.code.clone(),
    }
}

/// Layout drift, both ways round, on buffers Kotlin made.
pub fn drift(host: &Host) -> rexc::Result<String> {
    let module = RexcBuffers::bind(host)?;
    let mut out = String::new();
    // Rust binds first, then a stale Kotlin view.
    let buffer = RexcBuffer::allocate_in(host, Wrist::SIZE)?;
    buffer.view::<Wrist>().map_err(buffer_error)?;
    line(&mut out, "kotlin_stale_after_rust", module.stale_view(&buffer)?);
    // A stale Kotlin view first, then Rust.
    let buffer = RexcBuffer::allocate_in(host, Wrist::SIZE)?;
    line(&mut out, "kotlin_stale_first", module.stale_view(&buffer)?);
    match buffer.view::<Wrist>() {
        Ok(_) => line(&mut out, "rust_after_stale", "ok"),
        Err(error) => line(&mut out, "rust_after_stale", format!("{}: {}", error.code, error.message)),
    }
    // A current Kotlin view agrees with Rust.
    let buffer = RexcBuffer::allocate_in(host, Wrist::SIZE)?;
    line(&mut out, "kotlin_current_first", module.wrist_view(&buffer)?);
    line(&mut out, "rust_after_current", code(buffer.view::<Wrist>().map(|_| ()).map_err(buffer_error)));
    // Too small.
    let small = RexcBuffer::allocate_in(host, 16)?;
    line(&mut out, "rust_too_small", code(small.view::<Wrist>().map(|_| ()).map_err(buffer_error)));
    // Remembered: the buffer keeps the last Rust layout it checked, so a second view of it skips the text; another
    // layout still drifts, the remembered one still binds, and a closed buffer still refuses.
    let buffer = RexcBuffer::allocate_in(host, Wrist::SIZE.max(Frame::SIZE))?;
    let wrist = |buffer: &RexcBuffer| code(buffer.view::<Wrist>().map(|_| ()).map_err(buffer_error));
    let first = wrist(&buffer);
    line(&mut out, "rust_remembered", format!("{first} {}", wrist(&buffer)));
    line(&mut out, "rust_other_after_remembered", code(buffer.view::<Frame>().map(|_| ()).map_err(buffer_error)));
    line(&mut out, "rust_remembered_after_other", wrist(&buffer));
    buffer.close();
    line(&mut out, "rust_remembered_closed", wrist(&buffer));
    Ok(out)
}

/// Two Rust threads sharing one Kotlin buffer, each with its own view, each frame's fields written by
/// one and read by the other through the `seq`/`ack` words (no call, no lock).
pub fn rust_threads(host: &Host, frames: u32) -> rexc::Result<String> {
    let buffer = RexcBuffer::allocate_in(host, Frame::SIZE)?;
    let other = buffer.clone();
    let responder = std::thread::spawn(move || {
        let frame = Bound::<_, Frame>::new(other).expect("bind");
        let view = frame.view();
        for tick in 1..=frames {
            while view.seq().load_acquire() != tick {
                std::hint::spin_loop();
            }
            compute(&view);
            view.ack().store_release(tick);
        }
    });
    let view = buffer.view::<Frame>().map_err(buffer_error)?;
    let mut errors = 0;
    for tick in 1..=frames {
        view.wrist().op().set(tick as i32);
        view.wrist().time().set(tick as u64 * 3);
        view.gesture().input().set(tick as i32);
        view.seq().store_release(tick);
        while view.ack().load_acquire() != tick {
            std::hint::spin_loop();
        }
        let first = view.commands().at(0).unwrap();
        if view.wrist().step().get() != tick as i32 + (tick as i32 * 3 % 7)
            || view.gesture().result().get() != tick as i32 * 2
            || first.frame().get() != tick
        {
            errors += 1;
        }
    }
    responder.join().map_err(|_| rexc::Error::new("ERR_PANIC", "responder"))?;
    Ok(format!("frames={frames}\nerrors={errors}\n"))
}

/// A Rust responder thread for the no-call mode: it answers each `seq` Kotlin publishes with `ack`,
/// computing the frame in between, until stopped.
pub struct Responder {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<u64>>,
}

pub fn start_responder(buffer: RexcBuffer) -> Responder {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let thread = std::thread::spawn(move || {
        let frame = Bound::<_, Frame>::new(buffer).expect("bind");
        let view = frame.view();
        let mut last = view.ack().get();
        let mut answered = 0u64;
        while !flag.load(Ordering::Relaxed) {
            let seq = view.seq().load_acquire();
            if seq == last {
                std::hint::spin_loop();
                continue;
            }
            compute(&view);
            view.ack().store_release(seq);
            last = seq;
            answered += 1;
        }
        answered
    });
    Responder { stop, thread: Some(thread) }
}

impl Responder {
    pub fn stop(mut self) -> u64 {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().map(|t| t.join().unwrap_or(0)).unwrap_or(0)
    }
}

// --- Benchmarks (Rust side) ---------------------------------------------------------------------

fn time_ns(n: usize, mut body: impl FnMut(usize)) -> f64 {
    for i in 0..n / 10 {
        body(i);
    }
    let start = Instant::now();
    for i in 0..n {
        body(i);
    }
    start.elapsed().as_nanos() as f64 / n as f64
}

/// Field access through a typed view beside a bare pointer, the hand-over call, and the per-frame
/// exchange beside the copying path.
pub fn bench(host: &Host, iterations: usize) -> rexc::Result<String> {
    let module = RexcBuffers::bind(host)?;
    let mut out = String::new();
    let buffer = RexcBuffer::allocate_in(host, Frame::SIZE)?;
    let view = buffer.view::<Frame>().map_err(buffer_error)?;
    let limit = view.wrist().limit();
    let raw = limit.as_ptr() as *mut f32;

    // Per-field write then read, through the view and through a bare pointer.
    let ns = time_ns(iterations, |i| {
        limit.set(i as f32);
        std::hint::black_box(limit.get());
    });
    line(&mut out, "rust_view_field_set_get_ns", format!("{ns:.2}"));
    let ns = time_ns(iterations, |i| unsafe {
        std::ptr::write_volatile(raw, i as f32);
        std::hint::black_box(std::ptr::read_volatile(raw));
    });
    line(&mut out, "rust_bare_pointer_set_get_ns", format!("{ns:.2}"));

    // Rust's half of a frame alone (no crossing): its floor.
    let ns = time_ns(iterations, |_| compute(std::hint::black_box(&view)));
    line(&mut out, "rust_compute_only_ns", format!("{ns:.1}"));

    // The hand-over: Kotlin returns a buffer (Rust takes a global reference, then drops it), and Rust
    // passes one to Kotlin.
    let ns = time_ns(iterations / 10, |_| drop(module.frame().expect("frame")));
    line(&mut out, "handover_kotlin_to_rust_ns", format!("{ns:.1}"));
    let ns = time_ns(iterations / 10, |_| module.take(&buffer).expect("take"));
    line(&mut out, "handover_rust_to_kotlin_ns", format!("{ns:.1}"));
    let ns = time_ns(iterations / 10, |i| {
        module.nop(i as i32).expect("nop");
    });
    line(&mut out, "floor_rexc_call_int_ns", format!("{ns:.1}"));

    // A frame: one call, Kotlin's half (check + write input), Rust's half over the shared memory.
    let frame = Bound::<_, Frame>::new(module.fresh_frame()?).map_err(buffer_error)?;
    let shared = frame.view();
    let mut tick = 1;
    let ns = time_ns(iterations / 10, |_| {
        module.exchange(tick).expect("exchange");
        compute(&shared);
        tick += 1;
    });
    line(&mut out, "frame_shared_ns", format!("{ns:.1}"));

    // The copying path: the same exchange as ByteArrays (input bytes back, commands bytes in).
    let mut commands = vec![0u8; Frame::SIZE];
    let ns = time_ns(iterations / 10, |i| {
        let input = module.exchange_bytes(&commands, i as i32).expect("bytes");
        commands[..input.len().min(64)].copy_from_slice(&input[..input.len().min(64)]);
    });
    line(&mut out, "frame_copying_bytearray_ns", format!("{ns:.1}"));
    Ok(out)
}

// --- JNI entries (rexc.test.BufferKit) -----------------------------------------------------------

fn report(env: JNIEnv, result: rexc::Result<String>) -> JString {
    let text = match result {
        Ok(text) => text,
        Err(error) => format!("error={}: {}\n", error.code, error.message),
    };
    unsafe { new_string(env, &text) }
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_frameLoop(
    env: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
    frames: i32,
) -> JString {
    report(env, frame_loop(&host(api, h), frames))
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_callScoped(
    env: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
    len: i32,
) -> JString {
    report(env, call_scoped(&host(api, h), len as usize))
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_lifetime(
    env: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
) -> JString {
    report(env, lifetime(&host(api, h)))
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_drift(env: JNIEnv, _: *mut c_void, api: i64, h: i64) -> JString {
    report(env, drift(&host(api, h)))
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_rustThreads(
    env: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
    frames: i32,
) -> JString {
    report(env, rust_threads(&host(api, h), frames as u32))
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_bench(
    env: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
    iterations: i32,
) -> JString {
    report(env, bench(&host(api, h), iterations as usize))
}

/// The memory address of a direct ByteBuffer, as JNI reports it (what Kotlin "sees").
#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_address(env: JNIEnv, _: *mut c_void, buffer: *mut c_void) -> i64 {
    let get_address: unsafe extern "system" fn(JNIEnv, *mut c_void) -> *mut c_void =
        std::mem::transmute(crate::env_fn(env, 230));
    get_address(env, buffer) as i64
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_kotlinViews(env: JNIEnv, _: *mut c_void) -> JString {
    new_string(env, &kotlin_views())
}

/// The Kotlin-driven frame (the usual shape without Rexc): Kotlin hands a buffer over once and gets a handle;
/// then per frame it writes the input and calls [`Java_rexc_test_BufferKit_step`], one JNI call.
#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_bind(
    _: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
    buffer: *mut c_void,
) -> i64 {
    match RexcBuffer::adopt(&host(api, h), buffer)
        .map_err(|e| e.code.clone())
        .and_then(|b| Bound::<_, Frame>::new(b).map_err(|e| e.code.clone()))
    {
        Ok(bound) => Box::into_raw(Box::new(bound)) as i64,
        Err(_) => 0,
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_step(_: JNIEnv, _: *mut c_void, handle: i64) {
    let bound = &*(handle as *const Bound<RexcBuffer, Frame>);
    compute(&bound.view());
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_unbind(_: JNIEnv, _: *mut c_void, handle: i64) {
    if handle != 0 {
        drop(Box::from_raw(handle as *mut Bound<RexcBuffer, Frame>));
    }
}

/// Rust heap allocations made while Kotlin ran `iterations` steps (the counter is process-wide).
#[no_mangle]
pub extern "system" fn Java_rexc_test_BufferKit_countAllocations(_: JNIEnv, _: *mut c_void, on: u8) -> i64 {
    if on != 0 {
        ALLOCATIONS.store(0, Ordering::SeqCst);
        COUNTING.store(true, Ordering::SeqCst);
        0
    } else {
        COUNTING.store(false, Ordering::SeqCst);
        ALLOCATIONS.load(Ordering::SeqCst) as i64
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_startResponder(
    _: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
    buffer: *mut c_void,
) -> i64 {
    match RexcBuffer::adopt(&host(api, h), buffer) {
        Ok(buffer) => Box::into_raw(Box::new(start_responder(buffer))) as i64,
        Err(_) => 0,
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_stopResponder(_: JNIEnv, _: *mut c_void, handle: i64) -> i64 {
    if handle == 0 {
        return -1;
    }
    Box::from_raw(handle as *mut Responder).stop() as i64
}

#[allow(dead_code)]
unsafe fn _string(env: JNIEnv, value: JString) -> String {
    get_string(env, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_writes_every_output() {
        let region = rexc_buffer::HeapRegion::new(Frame::SIZE).unwrap();
        let view = region.view::<Frame>().unwrap();
        view.wrist().op().set(2);
        view.wrist().time().set(10);
        view.gesture().input().set(5);
        view.seq().set(3);
        compute(&view);
        assert_eq!(view.wrist().step().get(), 2 + 3);
        assert_eq!(view.gesture().result().get(), 10);
        assert_eq!(view.commands().at(1).unwrap().frame().get(), 3);
    }
}

/// The copying path for the Kotlin-driven frame (what an app does without shared memory): the
/// packet is copied into Rust's memory, computed on, and copied back out, per frame.
#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_BufferKit_stepCopy(
    env: JNIEnv,
    _: *mut c_void,
    handle: i64,
    packet: *mut c_void,
) -> i32 {
    type Region = unsafe extern "system" fn(JNIEnv, *mut c_void, i32, i32, *mut u8);
    let get: Region = std::mem::transmute(crate::env_fn(env, 200)); // GetByteArrayRegion
    let set: Region = std::mem::transmute(crate::env_fn(env, 208)); // SetByteArrayRegion
    let bound = &*(handle as *const Bound<RexcBuffer, Frame>);
    let memory = bound.region().as_ptr();
    get(env, packet, 0, Frame::SIZE as i32, memory);
    compute(&bound.view());
    set(env, packet, 0, Frame::SIZE as i32, memory);
    bound.view().wrist().step().get()
}
