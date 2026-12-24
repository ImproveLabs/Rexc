//! Platform objects (`SharedRef<T>`) between Swift and Rust (DESIGN.md, "Platform objects"), through the fixture's
//! `Handles` module: a Swift object Rust keeps and hands back, through members, a property, closures and an event; the
//! wrong class refused before the member runs; and lifetime, read from Swift (`isAlive`), which holds its objects
//! weakly: an object stays alive while Rust holds a reference, on any thread, and is released when the last goes.
//!
//! A test binary of its own (`harness = false`): its main thread runs a CFRunLoop, which drains the main queue, so the
//! async form of a sync `@MainActor` member completes while a worker thread makes the calls.
use rexc::{block_on, Closure, SharedRef};
use rexc_apple_fixture::Handles;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRunLoopRun();
    fn CFStringCreateWithCString(allocator: *const c_void, text: *const i8, encoding: u32) -> *mut c_void;
    fn CFGetRetainCount(object: *const c_void) -> isize;
}

/// An object of a class no Swift member declares (a heap CFString): one Rust made, not Swift.
fn rust_object() -> SharedRef {
    let object = unsafe { CFStringCreateWithCString(std::ptr::null(), c"made by Rust".as_ptr(), 0x0800_0100) };
    unsafe { SharedRef::from_retained(object) }.unwrap()
}

fn retains(object: &SharedRef) -> isize {
    unsafe { CFGetRetainCount(object.as_ptr()) }
}

fn checks() {
    let m = Handles::get();
    let alive = |name: &str| m.is_alive(name).unwrap();
    // For an object an async call held: Swift's task completes the call, and lets go of what it held a moment later.
    let released_soon = |name: &str| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while alive(name) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        !alive(name)
    };

    // A member's result: Rust holds the only reference, so the object lives exactly as long as it does.
    let token = m.make_token("a").unwrap();
    assert!(alive("a"), "Rust's reference keeps the object alive");
    assert_eq!(m.token_name(Some(&token)).unwrap(), "a", "handed back as an argument");
    let clone = token.clone();
    drop(token);
    assert!(alive("a"), "a clone is a reference of its own");
    std::thread::spawn(move || drop(clone)).join().unwrap();
    assert!(!alive("a"), "released when the last reference goes, on another thread");

    // Optional results and arguments.
    assert!(m.maybe_token(None).unwrap().is_none());
    let some = m.maybe_token(Some("b")).unwrap().expect("a token");
    assert_eq!(m.token_name(Some(&some)).unwrap(), "b");
    assert_eq!(m.token_name(None).unwrap(), "none");
    drop(some);
    assert!(!alive("b"));

    // Kept by the module and handed back: the same object, through a member and a property.
    let kept = m.make_token("kept").unwrap();
    m.hold(Some(&kept)).unwrap();
    let back = m.held_token().unwrap().expect("held");
    assert_eq!(back.as_ptr(), kept.as_ptr(), "the same object back");
    assert_eq!(m.current().unwrap().map(|r| r.as_ptr()), Some(kept.as_ptr()), "through a property");
    assert!(m.is_held(&back).unwrap());
    drop((kept, back));
    assert!(alive("kept"), "the module's own reference");
    m.hold(None).unwrap();
    assert!(m.held_token().unwrap().is_none());
    assert!(!alive("kept"), "no reference left on either side");

    // The wrong class: refused before the member runs, with nothing leaked or freed early.
    let stranger = m.make_stranger("s").unwrap();
    let ran = m.described_count().unwrap();
    let error = m.token_name(Some(&stranger)).unwrap_err();
    assert_eq!((error.code.as_str(), error.kind()), ("ERR_ARGUMENT_CAST", rexc::ErrorKind::Decode), "{error}");
    assert!(error.message.contains("Stranger"), "{error}");
    assert_eq!(m.described_count().unwrap(), ran, "the member didn't run");
    assert_eq!(m.is_held(&stranger).unwrap_err().code, "ERR_ARGUMENT_CAST");
    let foreign = rust_object();
    let before = retains(&foreign);
    assert_eq!(m.token_name(Some(&foreign)).unwrap_err().code, "ERR_ARGUMENT_CAST");
    assert_eq!(retains(&foreign), before, "Swift released its reference to the refused object");
    assert!(alive("s"));
    drop(stranger);
    assert!(!alive("s"));

    // A closure's argument is lent for the call; the reference Rust takes keeps it after the call returns.
    let saved: Arc<Mutex<Option<SharedRef>>> = Arc::default();
    let save = saved.clone();
    let use_token = Closure::new(move |token: SharedRef| {
        *save.lock().unwrap() = Some(token);
        "used".to_string()
    });
    assert_eq!(m.with_token("lent", &use_token).unwrap(), "used");
    assert!(alive("lent"), "the closure's reference outlives the call");
    let lent = saved.lock().unwrap().take().unwrap();
    assert_eq!(m.token_name(Some(&lent)).unwrap(), "lent");
    drop(lent);
    assert!(!alive("lent"));

    // A closure's result is given: Swift adopts it, and checks its class.
    let given = m.make_token("given").unwrap();
    let give = given.clone();
    let from_rust = Closure::new(move || Some(give.clone()));
    assert_eq!(m.from_closure(&from_rust).unwrap(), "given");
    let nothing = Closure::new(|| -> Option<SharedRef> { None });
    assert_eq!(m.from_closure(&nothing).unwrap(), "null");
    drop((given, from_rust));
    assert!(!alive("given"), "Swift released the reference the closure gave it");
    let wrong = rust_object();
    let before = retains(&wrong);
    let give_wrong = wrong.clone();
    let wrong_class = Closure::new(move || Some(give_wrong.clone()));
    assert_eq!(m.from_closure(&wrong_class).unwrap_err().code, "ERR_ARGUMENT_CAST");
    drop(wrong_class);
    assert_eq!(retains(&wrong), before, "the refused result was released, not leaked");

    // An event's payload is lent: each listener's reference is its own.
    let heard: Arc<Mutex<Vec<SharedRef>>> = Arc::default();
    let (first, second) = (heard.clone(), heard.clone());
    let a = m.on_token(move |token| first.lock().unwrap().push(token.unwrap())).unwrap();
    let b = m.on_token(move |token| second.lock().unwrap().push(token.unwrap())).unwrap();
    m.announce_token("event").unwrap();
    drop((a, b));
    assert_eq!(heard.lock().unwrap().len(), 2);
    assert!(alive("event"), "the listeners' references keep the payload");
    heard.lock().unwrap().pop();
    assert!(alive("event"));
    heard.lock().unwrap().clear();
    assert!(!alive("event"));

    // The events trait takes a platform object too: one subscription for every event.
    struct Kept(Arc<Mutex<Option<SharedRef>>>);
    impl rexc_apple_fixture::HandlesEvents for Kept {
        fn token(&self, payload: SharedRef) {
            *self.0.lock().unwrap() = Some(payload);
        }
    }
    let kept = Arc::new(Mutex::new(None));
    let all = m.subscribe_all(Kept(kept.clone())).unwrap();
    m.announce_token("all").unwrap();
    drop(all);
    assert!(alive("all"), "the trait's reference keeps the payload");
    kept.lock().unwrap().take();
    assert!(!alive("all"));

    // An async member's argument: Swift takes its reference before the task starts, so Rust may drop its own.
    let later = m.make_token("later").unwrap();
    let call = m.name_later(&later);
    drop(later);
    assert_eq!(block_on(call).unwrap(), "later");
    assert!(released_soon("later"));

    // A sync @MainActor member's async form: the call keeps the object until the main queue runs it.
    let on_main = m.make_token("main").unwrap();
    let call = m.name_on_main(&on_main);
    assert_eq!(m.name_on_main_now(&on_main).unwrap_err().code, "ERR_REXC_NOT_MAIN_THREAD");
    drop(on_main);
    assert_eq!(block_on(call).unwrap(), "main");
    assert!(released_soon("main"), "the kept reference went with the call");

    // An async member's result: Rust adopts the retain Swift gave, and holds the only reference.
    let later = block_on(m.token_later("async")).unwrap();
    assert!(alive("async"), "Rust's reference keeps the result alive");
    assert_eq!(m.token_name(Some(&later)).unwrap(), "async");
    drop(later);
    assert!(released_soon("async"));
    assert!(block_on(m.maybe_token_later(None)).unwrap().is_none());
    let some = block_on(m.maybe_token_later(Some("async?"))).unwrap().expect("a token");
    assert_eq!(m.token_name(Some(&some)).unwrap(), "async?");
    drop(some);
    assert!(released_soon("async?"));
    // Completed and never awaited: dropping the call releases the result, which was adopted when Swift completed it.
    let unawaited = m.token_later("unawaited");
    while !unawaited.is_complete() {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(alive("unawaited"), "held by the completed call");
    drop(unawaited);
    assert!(released_soon("unawaited"), "an unawaited result leaks nothing");
    // A sync @MainActor member's result, in Rust's async form.
    let on_main = block_on(m.token_on_main("main result")).unwrap();
    assert_eq!(m.token_name(Some(&on_main)).unwrap(), "main result");
    assert_eq!(m.token_on_main_now("elsewhere").unwrap_err().code, "ERR_REXC_NOT_MAIN_THREAD");
    drop(on_main);
    assert!(released_soon("main result"));

    println!("shared_refs: platform objects both ways through members, a property, closures and an event; the wrong class refused; lifetimes held and released on any thread");
}

fn main() {
    std::thread::spawn(|| {
        let result = std::panic::catch_unwind(checks);
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    });
    unsafe { CFRunLoopRun() }
    unreachable!("the run loop has no sources to finish on");
}
