//! Rexc buffers on Apple platforms, end to end: Rust and the Swift `RexcBuffers` module share memory with no
//! copy. One test function runs the scenarios in order, because the module is one instance per process.
//! Allocations are counted with libmalloc's `malloc_logger` hook, which sees every malloc in the process
//! (Swift's, Rust's and C's) and is filtered to the threads a scenario runs on.
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use rexc::rexc_buffer::{Bound, Region, RegionExt};
use rexc::{ErrorKind, RexcBuffer};
use rexc_apple_fixture::buffer_layouts::{compute, Frame, Wrist};
use rexc_apple_fixture::RexcBuffers;

const FRAMES: i64 = 10_000;
/// Zero allocation per frame is a property of optimized builds: an unoptimized Swift build (check-expo builds
/// with -Onone, with a debug Rust build) boxes per call. Debug runs print the counts and check the rest.
const OPTIMIZED: bool = !cfg!(debug_assertions);

// --- Allocation counting ----------------------------------------------------------------------------

type MallocLogger = unsafe extern "C" fn(u32, usize, usize, usize, usize, u32);
extern "C" {
    static mut malloc_logger: Option<MallocLogger>;
    fn pthread_self() -> usize;
}
const MALLOC_LOG_TYPE_ALLOCATE: u32 = 2;
static WATCHED: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn count(kind: u32, _: usize, _: usize, _: usize, _: usize, _: u32) {
    if kind & MALLOC_LOG_TYPE_ALLOCATE != 0 {
        let me = pthread_self();
        if WATCHED.iter().any(|t| t.load(Ordering::Relaxed) == me) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Counts every malloc on this thread (and on `other`, a thread id from `this_thread`) while `body` runs.
fn allocations<T>(other: usize, body: impl FnOnce() -> T) -> (T, u64) {
    WATCHED[0].store(unsafe { pthread_self() }, Ordering::SeqCst);
    WATCHED[1].store(other, Ordering::SeqCst);
    ALLOCATIONS.store(0, Ordering::SeqCst);
    unsafe { malloc_logger = Some(count) };
    let value = body();
    unsafe { malloc_logger = None };
    WATCHED[0].store(0, Ordering::SeqCst);
    WATCHED[1].store(0, Ordering::SeqCst);
    (value, ALLOCATIONS.load(Ordering::SeqCst))
}

fn this_thread() -> usize {
    unsafe { pthread_self() }
}

// --- Rust's half of a Swift-driven frame -------------------------------------------------------------

/// What Swift calls once per frame: Rust's half over the shared frame (a plain C call, no Rexc encoding).
extern "C" fn step(context: *mut c_void) {
    let frame = unsafe { &*(context as *const Bound<RexcBuffer, Frame>) };
    compute(&frame.view());
}

#[test]
fn buffers() {
    let module = RexcBuffers::get();

    // The counter sees allocations at all (else every zero below would mean nothing).
    let (_, seen) = allocations(0, || std::hint::black_box(Vec::<u8>::with_capacity(64)));
    assert!(seen >= 1, "malloc_logger saw no allocation");
    let (_, seen) = allocations(0, || module.echo_bytes(&vec![1; 100]));
    assert!(seen >= 2, "malloc_logger saw {seen} allocations for a Data round trip");

    // Optional Data, nil for None: arguments, results (also async) and a property.
    for data in [None, Some(&[][..]), Some(&[1, 2, 255][..])] {
        let expected = data.map(<[u8]>::to_vec);
        assert_eq!(module.maybe_bytes(data).unwrap(), expected);
        assert_eq!(rexc::block_on(module.maybe_bytes_later(data)).unwrap(), expected);
        module.set_attachment(data).unwrap();
        assert_eq!(module.attachment().unwrap(), expected);
    }

    rust_driven(&module);
    swift_driven(&module, false);
    swift_driven(&module, true);
    no_call(&module);
    call_scoped(&module, 1 << 20);
    call_scoped(&module, 16 << 20);
    lifetime(&module);
    drift(&module);
    phase(&module);
    rust_threads(&module);
}

/// Rust drives: one direct Rexc call per frame (Swift checks the last frame's commands and writes the next
/// input through generated views), Rust computes over the same memory.
fn rust_driven(module: &RexcBuffers) {
    let frame = Bound::<RexcBuffer, Frame>::new(module.frame().unwrap()).unwrap();
    let view = frame.view();
    for tick in 1..=200 {
        module.exchange(tick).unwrap();
        compute(&view);
    }
    module.reset_checks().unwrap();
    let start = Instant::now();
    let ((), allocated) = allocations(0, || {
        for tick in 201..=200 + FRAMES as i32 {
            module.exchange(tick).unwrap();
            compute(&view);
        }
    });
    let ns = start.elapsed().as_nanos() as f64 / FRAMES as f64;
    module.exchange(201 + FRAMES as i32).unwrap();
    println!(
        "REXC-BUFFERS apple rust-driven: checked {}, errors {}, allocations {allocated}, {ns:.1} ns/frame",
        module.checked().unwrap(),
        module.errors().unwrap()
    );
    assert_eq!(module.errors().unwrap(), 0, "{}", module.first_error().unwrap());
    assert_eq!(module.checked().unwrap(), FRAMES + 1);
    assert!(!OPTIMIZED || allocated == 0, "allocations over {FRAMES} frames");
}

/// Swift drives: one plain C call into Rust per frame, through views or a snapshot.
fn swift_driven(module: &RexcBuffers, snapshot: bool) {
    let frame = Box::new(Bound::<RexcBuffer, Frame>::new(module.frame().unwrap()).unwrap());
    let context = &*frame as *const _ as u64;
    let step = step as extern "C" fn(*mut c_void) as usize as u64;
    assert_eq!(module.swift_driven(20_000, 1, step, context, snapshot).unwrap(), 0);
    let mut runs = Vec::new();
    for i in 0..3 {
        let start = Instant::now();
        let (errors, allocated) =
            allocations(0, || module.swift_driven(FRAMES, 20_001 + i * FRAMES, step, context, snapshot).unwrap());
        runs.push((errors, allocated, start.elapsed().as_nanos() as f64 / FRAMES as f64));
    }
    println!(
        "REXC-BUFFERS apple swift-driven ({}): (errors, allocations, ns/frame) {runs:?}",
        if snapshot { "snapshot" } else { "views" }
    );
    assert!(runs.iter().all(|r| r.0 == 0));
    assert!(!OPTIMIZED || runs.iter().all(|r| r.1 == 0), "allocations over {FRAMES} frames: {runs:?}");
}

/// No call per frame: Swift publishes with a Release store of `seq`, a Rust thread answers with `ack`.
fn no_call(module: &RexcBuffers) {
    let buffer = RexcBuffer::allocate(Frame::SIZE).unwrap();
    let other = buffer.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    let total = 3 * FRAMES as u32 + 2_000;
    let responder = std::thread::spawn(move || {
        sender.send(this_thread()).unwrap();
        let frame = Bound::<RexcBuffer, Frame>::new(other).unwrap();
        let view = frame.view();
        for tick in 1..=total {
            while view.seq().load_acquire() != tick {
                std::hint::spin_loop();
            }
            compute(&view);
            view.ack().store_release(tick);
        }
    });
    let responder_thread = receiver.recv().unwrap();
    assert_eq!(module.no_call(&buffer, 2_000, 1).unwrap(), 0);
    let mut runs = Vec::new();
    // N frames, then 2N: what one call allocates (its arguments, the decoded buffer object) is the same in
    // both, so any difference would be per frame.
    for (from, frames) in [(2_001, FRAMES), (2_001 + FRAMES, 2 * FRAMES)] {
        let start = Instant::now();
        let (errors, allocated) = allocations(responder_thread, || module.no_call(&buffer, frames, from).unwrap());
        runs.push((errors, allocated, start.elapsed().as_nanos() as f64 / frames as f64));
    }
    responder.join().unwrap();
    println!("REXC-BUFFERS apple no-call: (errors, allocations incl. one call's arguments, ns/frame) {runs:?}");
    assert!(runs.iter().all(|r| r.0 == 0));
    assert!(!OPTIMIZED || runs[0].1 == runs[1].1, "allocations per frame: {runs:?}");
}

/// A buffer crosses a call both ways at the same address, at `len` bytes, beside the copying `Data` path.
fn call_scoped(module: &RexcBuffers, len: usize) {
    let buffer = RexcBuffer::allocate(len).unwrap();
    let bytes = buffer.bytes();
    let mut expected = 0i64;
    for offset in (0..len).step_by(4096) {
        bytes.write(offset, &[(offset / 4096 % 251) as u8]).unwrap();
        expected += (offset / 4096 % 251) as i64;
    }
    let returned = module.touch(&buffer, 7, 42).unwrap();
    assert_eq!(returned.as_ptr(), buffer.as_ptr(), "the same memory came back");
    assert_eq!(module.last_address().unwrap(), buffer.as_ptr() as i64, "Swift saw Rust's address");
    let mut byte = [0u8];
    buffer.bytes().read(7, &mut byte).unwrap();
    assert_eq!(byte[0], 42, "Rust sees Swift's write");
    assert_eq!(module.sum(&buffer, 4096).unwrap(), expected, "Swift reads what Rust wrote");
    drop(returned);

    let start = Instant::now();
    for _ in 0..100 {
        drop(module.echo(&buffer).unwrap());
    }
    let echo_ns = start.elapsed().as_nanos() as f64 / 100.0;
    let data = vec![1; len];
    let start = Instant::now();
    for _ in 0..3 {
        drop(module.echo_bytes(&data));
    }
    let echo_bytes_ns = start.elapsed().as_nanos() as f64 / 3.0;
    println!("REXC-BUFFERS apple call-scoped {} MB: same address true, echo(RexcBuffer) {echo_ns:.1} ns, echoBytes(Data) {echo_bytes_ns:.1} ns", len >> 20);
    assert_eq!(buffer.holders(), 1, "the call's references were all released");
}

fn code<T>(result: Result<T, rexc::Error>) -> String {
    match result {
        Ok(_) => "ok".into(),
        Err(error) => error.code.clone(),
    }
}

fn lifetime(module: &RexcBuffers) {
    let baseline = RexcBuffer::live_blocks();

    // Rust closes: views made before keep working; no new view; no hand-over (sync or async).
    let buffer = RexcBuffer::allocate(Frame::SIZE).unwrap();
    let early = buffer.view::<Frame>().unwrap();
    buffer.close();
    early.seq().set(7);
    assert_eq!(early.seq().get(), 7);
    assert_eq!(buffer.view::<Frame>().err().unwrap().code, "ERR_REXC_BUFFER_CLOSED");
    let refused = module.take(&buffer).unwrap_err();
    assert_eq!((refused.kind, refused.code.as_str()), (ErrorKind::Decode, "ERR_REXC_BUFFER_CLOSED"));
    assert_eq!(code(rexc::block_on(module.sum_later(&buffer))), "ERR_REXC_BUFFER_CLOSED");
    let open = RexcBuffer::allocate(64).unwrap();
    open.bytes().write(0, &[3]).unwrap();
    assert_eq!(rexc::block_on(module.sum_later(&open)).unwrap(), 3);
    assert_eq!(module.view_status(&RexcBuffer::allocate(8).unwrap()).unwrap(), "ERR_REXC_BUFFER_CLOSED");
    let _ = early;
    drop(buffer);
    drop(open);

    // Swift closes while Rust holds it.
    let frame = module.fresh_frame().unwrap();
    let held = frame.view::<Frame>().unwrap();
    module.close_frame().unwrap();
    held.ack().set(9);
    assert_eq!(held.ack().get(), 9);
    assert_eq!(frame.view::<Frame>().err().unwrap().code, "ERR_REXC_BUFFER_CLOSED");
    assert_eq!(code(module.frame()), "ok", "Swift still returns its own closed frame");
    let _ = held;
    drop(frame);

    // Swift drops every reference while Rust holds one: the memory stays Rust's to use, freed when Rust lets go.
    let kept = module.fresh_frame().unwrap();
    let before = RexcBuffer::live_blocks();
    let kept_view = kept.view::<Frame>().unwrap();
    kept_view.wrist().limit().set(2.5);
    module.forget_frame().unwrap();
    assert!(module.frame_released().unwrap(), "Swift's object went at once (ARC)");
    assert_eq!(RexcBuffer::live_blocks(), before, "the block stays while Rust holds it");
    kept_view.wrist().limit().set(kept_view.wrist().limit().get() * 2.0);
    assert_eq!(kept_view.wrist().limit().get(), 5.0);
    let clone = kept.clone();
    let _ = kept_view;
    drop(kept);
    assert_eq!(RexcBuffer::live_blocks(), before, "a clone still holds it");
    drop(clone);
    assert_eq!(RexcBuffer::live_blocks(), before - 1, "freed after Rust's last reference");
    // A buffer result that is decoded and dropped at once leaves nothing behind.
    drop(module.fresh_frame().unwrap());
    module.forget_frame().unwrap();
    assert_eq!(RexcBuffer::live_blocks(), baseline - 1, "only the first frame (closed, still Swift's) is gone");

    // An async member's buffer result: held by Rust as a synchronous one is, awaited or not; a closed one refused.
    let later = rexc::block_on(module.frame_later()).unwrap();
    later.view::<Frame>().unwrap().seq().set(11);
    module.forget_frame().unwrap();
    assert_eq!(RexcBuffer::live_blocks(), baseline, "Rust's reference keeps the async result");
    drop(later);
    assert_eq!(RexcBuffer::live_blocks(), baseline - 1, "freed when Rust lets go");
    let unawaited = module.frame_later();
    while !unawaited.is_complete() {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    module.forget_frame().unwrap();
    drop(unawaited);
    assert_eq!(RexcBuffer::live_blocks(), baseline - 1, "a completed, unawaited result leaks nothing");
    // A closed buffer as a result arrives closed, as from a synchronous member (`frame()` above).
    let closed = rexc::block_on(module.closed_later()).unwrap();
    assert!(closed.is_closed());
    drop(closed);
    assert_eq!(RexcBuffer::live_blocks(), baseline - 1, "released with Rust's reference");
    println!("REXC-BUFFERS apple lifetime: ok (live blocks {baseline} -> {})", RexcBuffer::live_blocks());
    // Leave a fresh frame for the scenarios after this one.
    drop(module.fresh_frame().unwrap());
}

fn drift(module: &RexcBuffers) {
    // Rust binds first, then a stale Swift view.
    let buffer = RexcBuffer::allocate(Wrist::SIZE).unwrap();
    buffer.view::<Wrist>().unwrap();
    let stale = module.stale_view(&buffer).unwrap();
    // A stale Swift view first, then Rust.
    let buffer = RexcBuffer::allocate(Wrist::SIZE).unwrap();
    assert_eq!(module.stale_view(&buffer).unwrap(), "ok");
    let rust = buffer.view::<Wrist>().err().unwrap();
    // A current Swift view agrees with Rust; too small fails.
    let buffer = RexcBuffer::allocate(Wrist::SIZE).unwrap();
    assert_eq!(module.wrist_view(&buffer).unwrap(), "ok");
    assert!(buffer.view::<Wrist>().is_ok());
    let small = RexcBuffer::allocate(16).unwrap().view::<Wrist>().err().unwrap();
    println!("REXC-BUFFERS apple drift: swift: {stale}\nREXC-BUFFERS apple drift: rust: {}: {}", rust.code, rust.message);
    assert_eq!(
        stale,
        "ERR_REXC_LAYOUT_DRIFT: layout Wrist: field 'time' is i64 at 8 in this view but u64 at 8 on Rust or another view; regenerate the views"
    );
    assert_eq!(rust.code, "ERR_REXC_LAYOUT_DRIFT");
    assert!(
        rust.message.starts_with("layout Wrist: field 'time' is u64 at 8 in Rust but i64 at 8 on the Swift side"),
        "{}",
        rust.message
    );
    assert_eq!(small.code, "ERR_REXC_BUFFER_TOO_SMALL");
}

fn phase(module: &RexcBuffers) {
    let frame = Box::new(Bound::<RexcBuffer, Frame>::new(module.fresh_frame().unwrap()).unwrap());
    let context = &*frame as *const _ as u64;
    let step = step as extern "C" fn(*mut c_void) as usize as u64;
    let report = module.phase_checks(step, context).unwrap();
    println!("REXC-BUFFERS apple phase:\n{report}");
    let get = |key: &str| report.lines().find_map(|l| l.strip_prefix(&format!("{key}="))).unwrap_or("").to_string();
    assert!(get("commit_without_load").starts_with("ERR_REXC_PHASE: commit() without load()"));
    assert_eq!(get("commit"), "ok");
    assert_eq!(get("view_after_commit"), "4.5,77");
    assert!(get("rust_wrote_during").starts_with("ERR_REXC_PHASE: layout Frame: Rust wrote out field '"), "{report}");
    assert!(get("lost_update").starts_with("ERR_REXC_PHASE: another snapshot committed"));
    assert!(get("swift_wrote_out").starts_with("ERR_REXC_PHASE: layout Frame: Swift wrote out field 'wrist.result.tx'"));
    assert_eq!(get("unchecked"), "ok");
    assert_eq!(get("unchecked_values"), "3.0,true");
    assert!(get("closed_commit").starts_with("ERR_REXC_BUFFER_CLOSED"));
    assert!(get("closed_load").starts_with("ERR_REXC_BUFFER_CLOSED"));
    drop(module.fresh_frame().unwrap());
}

/// Two Rust threads share one Swift buffer through its sync words.
fn rust_threads(module: &RexcBuffers) {
    let buffer = module.fresh_frame().unwrap();
    let other = buffer.clone();
    let frames = 100_000u32;
    let responder = std::thread::spawn(move || {
        let frame = Bound::<RexcBuffer, Frame>::new(other).unwrap();
        let view = frame.view();
        for tick in 1..=frames {
            while view.seq().load_acquire() != tick {
                std::hint::spin_loop();
            }
            view.gesture().result().set(view.gesture().input().get() * 2);
            view.ack().store_release(tick);
        }
    });
    let frame = Bound::<RexcBuffer, Frame>::new(buffer).unwrap();
    let view = frame.view();
    let mut errors = 0;
    for tick in 1..=frames {
        view.gesture().input().set(tick as i32);
        view.seq().store_release(tick);
        while view.ack().load_acquire() != tick {
            std::hint::spin_loop();
        }
        if view.gesture().result().get() != tick as i32 * 2 {
            errors += 1;
        }
    }
    responder.join().unwrap();
    println!("REXC-BUFFERS apple rust threads: errors {errors} over {frames} frames");
    assert_eq!(errors, 0);
}
