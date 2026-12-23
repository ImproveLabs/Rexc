//! A Rust closure of primitives only (`Bool`, `Int32`, `Int`, `Int64`, `Float`, `Double`) is called by Swift with its
//! values in 64-bit slots: nothing is encoded and nothing allocated per call, on either side. A small result of any
//! other type is encoded into the caller's stack, so it allocates nothing either.
use rexc::{Closure, Error};
use rexc_apple_fixture::Callbacks;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// libmalloc calls `malloc_logger`, when set, for every allocation and free in the process, Swift's and Rust's alike.
type MallocLogger = extern "C" fn(u32, usize, usize, usize, usize, u32);
extern "C" {
    static mut malloc_logger: Option<MallocLogger>;
    fn pthread_self() -> usize;
}

const MALLOC_LOG_TYPE_ALLOCATE: u32 = 2;

/// The thread whose allocations are counted, and the count.
static COUNTED_THREAD: AtomicUsize = AtomicUsize::new(0);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

extern "C" fn count(kind: u32, _: usize, _: usize, _: usize, _: usize, _: u32) {
    if kind & MALLOC_LOG_TYPE_ALLOCATE != 0 && unsafe { pthread_self() } == COUNTED_THREAD.load(Ordering::Relaxed) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    }
}

/// The allocations `body` makes on this thread. One test counts at a time: the logger and the count are the process's.
fn allocations(body: impl FnOnce()) -> usize {
    static COUNTING: Mutex<()> = Mutex::new(());
    let _counting = COUNTING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    COUNTED_THREAD.store(unsafe { pthread_self() }, Ordering::Relaxed);
    ALLOCATIONS.store(0, Ordering::Relaxed);
    unsafe { malloc_logger = Some(count) };
    body();
    unsafe { malloc_logger = None };
    ALLOCATIONS.load(Ordering::Relaxed)
}

const CALLS: i64 = 100_000;

#[test]
fn a_closure_of_primitives_allocates_nothing_per_call() {
    let callbacks = Callbacks::get();
    let step = Closure::new(|value: i64| value + 1);
    let mix = Closure::new(|a: i32, b: i64, c: f32, d: f64, e: bool| {
        a as f64 + b.wrapping_sub(i64::MIN) as f64 + c as f64 + d + if e { 100.0 } else { 0.0 }
    });
    // Warm up: the first calls resolve symbols and fill caches.
    assert_eq!(callbacks.iterate(10, 0, &step).unwrap(), 10);
    assert_eq!(callbacks.mix(2, &mix).unwrap(), (-1.25 + 100.0) + -1.25);

    // The member call itself encodes its arguments and result: a few allocations, never one per closure call.
    let mut result = 0;
    let made = allocations(|| result = callbacks.iterate(CALLS, 0, &step).unwrap());
    assert_eq!(result, CALLS);
    let mut total = 0.0;
    let mixed = allocations(|| total = callbacks.mix(CALLS, &mix).unwrap());
    assert_eq!(total, -1.25 * CALLS as f64 + 100.0 * (CALLS / 2) as f64);
    println!("allocations for {CALLS} closure calls: (Int)->Int {made}, five kinds {mixed}");
    assert!(made < 16, "{made} allocations for {CALLS} calls of (Int) throws -> Int");
    assert!(mixed < 16, "{mixed} allocations for {CALLS} calls of (Int32, Int64, Float, Double, Bool) -> Double");

    // An optional is no primitive: it is encoded, into the caller's stack.
    let known = Closure::new(|value: i64| (value % 2 == 0).then_some(1.0));
    assert_eq!(callbacks.sum_known(10, &known).unwrap(), 5.0);
    let optional = allocations(|| total = callbacks.sum_known(CALLS, &known).unwrap());
    assert_eq!(total, (CALLS / 2) as f64);
    println!("allocations for {CALLS} closure calls: (Int)->Double? {optional}");
    assert!(optional < 16, "{optional} allocations for {CALLS} calls of (Int) throws -> Double?");

    // The measure counts: a closure of a String allocates on every call.
    let strings = Closure::new(|text: String| text);
    let input: Vec<String> = (0..1000).map(|index| index.to_string()).collect();
    let boxed = allocations(|| drop(callbacks.map(&input, &strings).unwrap()));
    assert!(boxed >= 1000, "a closure of String allocated only {boxed} times for 1000 calls: the count is broken");

    // Installed primitive closure: zero allocations per call, both when read once before the loop and on every call.
    callbacks.install_stepper(Closure::new(|value: i64| value + 1)).unwrap();
    assert_eq!(callbacks.iterate_installed(10, 0).unwrap(), 10);
    assert_eq!(callbacks.iterate_installed_lookup(10, 0).unwrap(), 10);
    let installed_cached = allocations(|| result = callbacks.iterate_installed(CALLS, 0).unwrap());
    assert_eq!(result, CALLS);
    let installed_lookup = allocations(|| result = callbacks.iterate_installed_lookup(CALLS, 0).unwrap());
    assert_eq!(result, CALLS);
    println!(
        "allocations for {CALLS} installed closure calls: cached {installed_cached}, per-call lookup {installed_lookup}"
    );
    assert!(installed_cached < 16, "{installed_cached} allocations for {CALLS} cached installed calls");
    assert!(installed_lookup < 16, "{installed_lookup} allocations for {CALLS} per-call lookup installed calls");
}

#[test]
fn a_closure_that_borrows_its_arguments_copies_nothing_out() {
    let callbacks = Callbacks::get();
    let bytes: Vec<u8> = (0..100_000).map(|index| index as u8).collect();
    let visit = |bytes: &[u8], name: &str, index: i32| (bytes.len() + name.len()) as i32 + bytes[1] as i32 + index;
    let borrowing = Closure::borrowing(visit);
    let owning = Closure::borrowing(move |bytes: &[u8], name: &str, index: i32| {
        let (bytes, name) = (bytes.to_vec(), name.to_string());
        visit(&bytes, &name, index)
    });
    let expected = 3 * (100_009 + 1) + 1 + 2;
    assert_eq!(callbacks.visit_blob(&bytes, "\u{1F980} crab", 3, &borrowing).unwrap(), expected);
    assert_eq!(callbacks.visit_blob(&bytes, "\u{1F980} crab", 3, &owning).unwrap(), expected);
    assert_eq!(borrowing.call((&bytes, "\u{1F980} crab", 0)).unwrap(), 100_009 + 1);

    let calls = 1_000;
    let borrowed = allocations(|| assert!(callbacks.visit_blob(&bytes, "crab", calls, &borrowing).is_ok()));
    let owned = allocations(|| assert!(callbacks.visit_blob(&bytes, "crab", calls, &owning).is_ok()));
    println!("allocations for {calls} calls with a blob and a name: borrowed {borrowed}, owned {owned}");
    assert!(owned >= borrowed + 2 * calls as usize, "{borrowed} allocations borrowed, {owned} owned");
}

/// The results on both sides of the room that Swift's call has for one.
#[test]
fn a_closure_result_of_any_size_arrives_whole() {
    let callbacks = Callbacks::get();
    let sizes = [0, 1, 255, 1019, 1020, 1021, 1024, 1025, 5_000, 300_000];
    let items: Vec<String> = sizes.iter().map(|size| size.to_string()).collect();
    let texts = Closure::new(|size: String| "x".repeat(size.parse().unwrap()));
    let mapped = callbacks.map(&items, &texts).unwrap();
    assert_eq!(mapped.iter().map(String::len).collect::<Vec<_>>(), sizes);
    assert!(mapped.iter().all(|text| text.bytes().all(|byte| byte == b'x')));

    for size in sizes {
        let failing = Closure::try_new(move |_: String| -> rexc::Result<String> {
            Err(Error::new("ERR_NOPE", "y".repeat(size)))
        });
        let error = callbacks.map(&items[..1], &failing).unwrap_err();
        assert_eq!((error.code.as_str(), error.message.len()), ("ERR_NOPE", size));
    }
}

#[test]
fn a_closure_of_primitives_still_fails_with_its_code() {
    let callbacks = Callbacks::get();
    let failing =
        Closure::try_new(|value: i64| -> rexc::Result<i64> { Err(Error::new("ERR_NOPE", format!("no {value}"))) });
    let error = callbacks.iterate(3, 7, &failing).unwrap_err();
    assert_eq!((error.code.as_str(), error.message.as_str()), ("ERR_NOPE", "no 7"));

    let panicking = Closure::new(|value: i64| -> i64 { panic!("boom {value}") });
    let error = callbacks.iterate(1, 5, &panicking).unwrap_err();
    assert_eq!(error.code, "ERR_REXC_PANIC");
    assert!(error.message.contains("boom 5"), "{}", error.message);
}
