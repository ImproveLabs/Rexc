use crate::generated::{KeyEvent, Point, RexcTest};
use crate::jni::{host, new_string, show, JNIEnv, JString};
use rexc::android::Host;
use rexc::Closure;
use std::ffi::c_void;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

// --- Rust closures for function-typed parameters ---------------------------------------------------

/// Dropped when a detached closure's box is finally dropped (Kotlin let go of the last lambda).
static DETACHED_DROPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct DropFlag;

impl Drop for DropFlag {
    fn drop(&mut self) {
        DETACHED_DROPPED.store(true, Ordering::SeqCst);
    }
}

pub fn closure_report(host: &Host) -> String {
    let mut out = String::new();
    let rexc = Arc::new(RexcTest::bind(host).expect("bind"));
    let caller = std::thread::current().id();

    // 1. Stored, then invoked by Kotlin inline on the calling thread; a record in, a Boolean out.
    let ran_on = Arc::new(Mutex::new(Vec::new()));
    let seen = ran_on.clone();
    let even = Closure::new_in(host, move |event: KeyEvent| {
        seen.lock().unwrap().push((std::thread::current().id(), event.name.clone()));
        event.code % 2 == 0
    });
    let _ = writeln!(out, "onKey: {}", show(rexc.on_key(&even)));
    let _ = writeln!(out, "pressKey(4): {}", show(rexc.press_key(4)));
    let _ = writeln!(out, "pressKey(3): {}", show(rexc.press_key(3)));
    let inline = ran_on.lock().unwrap().iter().all(|(thread, _)| *thread == caller);
    let _ = writeln!(out, "inline on the caller's thread: {inline}");

    // 2. Called later from another Kotlin thread.
    let _ = writeln!(out, "pressKeyOnThread(6): {}", show(rexc.press_key_on_thread(6)));
    let other = ran_on.lock().unwrap().last().map(|(thread, _)| *thread != caller).unwrap_or(false);
    let _ = writeln!(out, "ran on Kotlin's thread: {other}");

    // 3. Rust dropped the closure: Kotlin's lambda now throws, never crashes or blocks.
    drop(even);
    let _ = writeln!(out, "after drop pressKey(2): {}", show(rexc.press_key(2)));
    let _ = writeln!(out, "after drop pressKeyOnThread(2): {}", show(rexc.press_key_on_thread(2)));

    // 4. A panic in the closure becomes a Kotlin exception with a code.
    let panicky = Closure::new_in(host, |event: KeyEvent| -> bool { panic!("boom {}", event.code) });
    let _ = rexc.on_key(&panicky);
    let _ = writeln!(out, "panic pressKey(1): {:?}", rexc.press_key(1).map_err(|e| e.to_string()));
    let _ = writeln!(out, "panic pressKeyOnThread(1): {}", show(rexc.press_key_on_thread(1)));
    drop(panicky);

    // 4b. JNI calls (FindClass, which walks the ART stack) inside sync & primitive closures,
    // plus 4-byte UTF-8 emoji error messages across throwCallException / takeException.
    let jni_check = || -> bool {
        let Ok(raw_env) = rexc::android::env() else { return false };
        let env = raw_env as JNIEnv;
        unsafe {
            let find_class: unsafe extern "system" fn(JNIEnv, *const std::ffi::c_char) -> *mut c_void =
                std::mem::transmute(crate::jni::env_fn(env, 6));
            let delete_local_ref: unsafe extern "system" fn(JNIEnv, *mut c_void) =
                std::mem::transmute(crate::jni::env_fn(env, 23));
            let cls = find_class(env, c"java/lang/String".as_ptr());
            if cls.is_null() {
                return false;
            }
            delete_local_ref(env, cls);
            true
        }
    };
    let jni_closure = Closure::new_in(host, move |_event: KeyEvent| jni_check());
    let _ = rexc.on_key(&jni_closure);
    let _ = writeln!(out, "jni in buffered closure: {}", show(rexc.press_key(1)));
    drop(jni_closure);

    let jni_slot_closure = Closure::new_in(host, move |x: i32| if jni_check() { x + 10 } else { -1 });
    rexc.on_primitive(&jni_slot_closure).expect("onPrimitive jni");
    let slot_jni_ok = rexc.twice(&jni_slot_closure, 5).map(|v| v == 25).unwrap_or(false);
    let _ = writeln!(out, "jni in slot closure: {slot_jni_ok}");
    drop(jni_slot_closure);

    let emoji_err = Closure::try_new_in(host, |_: KeyEvent| -> rexc::Result<bool> {
        Err(rexc::Error::new("ERR_EMOJI_\u{1F980}", "crab \u{1F980} rocket \u{1F680}"))
    });
    let _ = rexc.on_key(&emoji_err);
    let emoji_matched = match rexc.press_key(1) {
        Err(err) => err.code == "ERR_EMOJI_\u{1F980}" && err.message.contains("crab \u{1F980} rocket \u{1F680}"),
        Ok(_) => false,
    };
    let _ = writeln!(out, "emoji error roundtrip: {emoji_matched}");
    drop(emoji_err);

    // 5. Reentrancy: the closure calls back into the module while Kotlin is inside twice().
    let inner = rexc.clone();
    let add_ten = Closure::new_in(host, move |x: i32| inner.add(x, 10).unwrap_or(-1));
    let _ = writeln!(out, "twice(add 10, 5): {}", show(rexc.twice(&add_ten, 5)));

    // 6. Nested buffers: a buffered call (centroid) inside a closure invoked inside a buffered call.
    let inner = rexc.clone();
    let shift = Closure::new_in(host, move |p: Point| {
        let c = inner.centroid(&[p.clone(), Point { x: p.x + 2.0, y: p.y + 2.0 }]).expect("centroid");
        Point { x: c.x * 10.0, y: c.y * 10.0 }
    });
    let points = [Point { x: 0.0, y: 0.0 }, Point { x: 1.0, y: 2.0 }];
    let _ = writeln!(out, "mapPoints: {}", show(rexc.map_points(&points, &shift)));

    // 7. Two arguments, Unit result.
    let visited = Arc::new(Mutex::new(Vec::new()));
    let log = visited.clone();
    let visit =
        Closure::new_in(host, move |index: i32, label: String| log.lock().unwrap().push(format!("{index}:{label}")));
    let labels = vec!["a".to_string(), "b".to_string()];
    let _ = writeln!(out, "each: {} {:?}", show(rexc.each(&labels, &visit)), visited.lock().unwrap());

    // 7b. Eight arguments, the most a closure takes.
    let join = Closure::new_in(host, |a: i32, b: i64, c: f64, d: bool, e: String, f: f32, g: Vec<i32>, h: Point| {
        format!("{a} {b} {c} {d} {e} {f} {g:?} ({}, {})", h.x, h.y)
    });
    let _ = writeln!(out, "spread: {}", show(rexc.spread(&join)));

    // 7b. Borrowed arguments: in the thread's buffer, which the call back into Kotlin reuses, and in one of their own when
    // they are larger; a name that crosses as ASCII and one that crosses as UTF-16.
    for (size, name) in [(0, ""), (1_000, "small"), (200_000, "\u{1F980} crab"), (300_000, "large")] {
        let bytes: Vec<u8> = (0..size).map(|index| index as u8).collect();
        let (inner, expected) = (rexc.clone(), bytes.clone());
        let visit = Closure::try_borrowing_in(host, move |bytes: &[u8], label: &str, index: i32| {
            let greeting = inner.greet(&"x".repeat(size))?;
            Ok(i32::from(greeting.len() > size && bytes == expected && label == name) * (index + 1))
        });
        let _ = writeln!(out, "visitBlob {size}: {}", show(rexc.visit_blob(&bytes, name, 3, &visit)));
    }

    // 7c. Primitive `fun interface`s: the same closures, called by Kotlin with nothing boxed (the slot path).
    let actions = Arc::new(AtomicUsize::new(0));
    let counted = actions.clone();
    let f = Closure::new_in(host, |x: i32| x * 2);
    let mix = Closure::new_in(host, |a: i32, b: i64, c: f32, d: f64, e: bool| {
        a as f64 + b.wrapping_sub(i64::MIN) as f64 + c as f64 + d + if e { 100.0 } else { 0.0 }
    });
    let action = Closure::new_in(host, move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    let float_of = Closure::new_in(host, |v: i64| (v >> 38) as f32 / 8.0);
    let test = Closure::new_in(host, |d: f64| d.is_sign_negative());
    let _ = writeln!(
        out,
        "primitives: {} actions={}",
        show(rexc.primitives(&f, &mix, &action, &float_of, &test)),
        actions.load(Ordering::SeqCst)
    );
    // A dropped one fails as a generic closure does.
    let gone = Closure::new_in(host, |x: i32| x);
    rexc.on_primitive(&gone).expect("onPrimitive");
    drop(gone);

    // 8. Detached: Kotlin owns it; it is dropped once Kotlin lets go (checked from Kotlin after GC).
    DETACHED_DROPPED.store(false, Ordering::SeqCst);
    let flag = DropFlag;
    let detached = Closure::new_in(host, move |event: KeyEvent| {
        let _ = &flag;
        event.code > 0
    });
    let _ = rexc.on_key(&detached);
    detached.detach();
    let _ = writeln!(out, "detached pressKey(9): {}", show(rexc.press_key(9)));
    out
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_closures(env: JNIEnv, _: *mut c_void, api: i64, h: i64) -> JString {
    new_string(env, &closure_report(&host(api, h)))
}

#[no_mangle]
pub extern "system" fn Java_rexc_test_RustKit_detachedDropped(_: JNIEnv, _: *mut c_void) -> u8 {
    DETACHED_DROPPED.load(Ordering::SeqCst) as u8
}

/// Installs detached closures for Kotlin to time: (KeyEvent) -> Boolean, (KeyEvent) -> KeyEvent and (Int) -> Int.
#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_installBenchClosures(_: JNIEnv, _: *mut c_void, api: i64, h: i64) {
    let host = host(api, h);
    let rexc = RexcTest::bind(&host).expect("bind");
    let key = Closure::new_in(&host, |event: KeyEvent| event.code >= 0);
    rexc.on_key(&key).expect("onKey");
    key.detach();
    let rekey = Closure::new_in(&host, |event: KeyEvent| KeyEvent { code: event.code + 1, ..event });
    rexc.on_rekey(&rekey).expect("onRekey");
    rekey.detach();
    let int = Closure::new_in(&host, |x: i32| x + 1);
    rexc.on_int(&int).expect("onInt");
    int.detach();
    let primitive = Closure::new_in(&host, |x: i32| x + 1);
    rexc.on_primitive(&primitive).expect("onPrimitive");
    primitive.detach();
    // `Action` (nothing in or out) and `Ready` (a Boolean out): they count, so the calls are not optimized away.
    let action = Closure::new_in(&host, || {
        BENCH_ACTIONS.fetch_add(1, Ordering::Relaxed);
    });
    rexc.on_action(&action).expect("onAction");
    action.detach();
    let ready = Closure::new_in(&host, || BENCH_ACTIONS.fetch_add(1, Ordering::Relaxed) % 2 == 0);
    rexc.on_ready(&ready).expect("onReady");
    ready.detach();
    rexc.install_installed_int(Closure::new_in(&host, |x: i32| x + 1)).expect("installInstalledInt");
}

/// What the benchmark's `Action` and `Ready` closures count.
static BENCH_ACTIONS: AtomicU64 = AtomicU64::new(0);
