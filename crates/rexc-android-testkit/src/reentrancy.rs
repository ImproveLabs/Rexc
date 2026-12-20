use crate::generated::{KeyEvent, Point, RexcTest, Tick};
use crate::jni::{host, new_string, JNIEnv, JString};
use rexc::android::{Call, Host};
use rexc::{Closure, Result};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

// --- Reentrancy (cf. upstream PR #78) -------------------------------------------------------------

/// A buffered call (`echoTick`) emits while it is running; the Rust handler makes nested buffered
/// calls (`centroid`, `greet`) on the same thread before the outer call returns its buffered result.
pub fn reentrant_report(host: &Host) -> String {
    let m = Arc::new(RexcTest::bind(host).expect("bind"));
    let nested = Arc::new(Mutex::new(Vec::new()));
    let (inner, into) = (m.clone(), nested.clone());
    let subscription = m
        .on_tick(move |tick: Result<Tick>| {
            let tick = tick.expect("payload");
            let p = [Point { x: tick.count as f64, y: 1.0 }, Point { x: tick.count as f64, y: 3.0 }];
            let centroid = inner.centroid(&p).map(|p| (p.x, p.y));
            let greet = inner.greet(&tick.label);
            into.lock().unwrap().push(format!("{}|{:?}|{:?}", tick.label, centroid, greet));
        })
        .expect("subscribe");
    let outer = m.echo_tick(&Tick { count: 9, label: "outer".into(), at: Some(Point { x: 5.0, y: 6.0 }) });
    drop(subscription);
    // A result held across another call on the same thread points into memory that call reused.
    let module = host.module("RexcTest").expect("module");
    let signatures = RexcTest::signatures();
    let signature = |name: &str| signatures.iter().find(|s| s.name == name).unwrap().android().unwrap();
    let centroid = module.function("centroid", &signature("centroid")).expect("centroid");
    let greet = module.function("greet", &signature("greet")).expect("greet");
    let held = Call::new(&centroid).arg(&[Point { x: 1.0, y: 2.0 }][..]).invoke().expect("call");
    let _ = Call::new(&greet).string("next").invoke().expect("call").string();
    let stale = held.decode::<Point>().map(|_| ()).map_err(|e| e.code.clone());
    format!("outer={:?} nested={:?} stale={:?}", outer, nested.lock().unwrap(), stale)
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_reentrant(
    env: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
) -> JString {
    new_string(env, &reentrant_report(&host(api, h)))
}

/// Handlers Kotlin calls, which re-enter themselves through a `@Rexc` member (`rexc.test.Reentrancy`): a plain closure
/// (`onKey`, `pressKey`) and a primitive `fun interface` (`onPrimitive`, `pressPrimitive`). Each logs its argument and
/// its thread, then, above 0, calls the member that makes Kotlin call the same handler again with one less.
pub struct Reentrant {
    module: Arc<RexcTest>,
    _key: Closure<(KeyEvent,), bool>,
    _primitive: Closure<(i32,), i32>,
    seen: Arc<Mutex<Vec<String>>>,
    threads: Arc<Mutex<Vec<std::thread::ThreadId>>>,
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_installReentrant(
    _: JNIEnv,
    _: *mut c_void,
    api: i64,
    h: i64,
) -> i64 {
    let host = host(api, h);
    let module = Arc::new(RexcTest::bind(&host).expect("bind"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let threads = Arc::new(Mutex::new(Vec::new()));
    let note = {
        let (seen, threads) = (seen.clone(), threads.clone());
        move |line: String| {
            // Each lock is taken and released here: nothing is held while the member re-enters.
            seen.lock().unwrap().push(line);
            let thread = std::thread::current().id();
            let mut threads = threads.lock().unwrap();
            if !threads.contains(&thread) {
                threads.push(thread);
            }
        }
    };
    let key = {
        let (module, note) = (module.clone(), note.clone());
        Closure::new_in(&host, move |key: KeyEvent| {
            note(format!("key {}", key.code));
            if key.code > 0 {
                module.press_key(key.code - 1).unwrap_or(false)
            } else {
                true
            }
        })
    };
    let primitive = {
        let module = module.clone();
        Closure::new_in(&host, move |code: i32| {
            note(format!("primitive {code}"));
            if code > 0 {
                module.press_primitive(code - 1).map(|depth| depth + 1).unwrap_or(-1000)
            } else {
                0
            }
        })
    };
    module.on_key(&key).expect("onKey");
    module.on_primitive(&primitive).expect("onPrimitive");
    Box::into_raw(Box::new(Reentrant { module, _key: key, _primitive: primitive, seen, threads })) as i64
}

/// "seen=..|threads=N": what the handlers logged, in order, and on how many threads they ran.
#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_reentrantLog(env: JNIEnv, _: *mut c_void, handle: i64) -> JString {
    let reentrant = &*(handle as *const Reentrant);
    let report = format!(
        "seen={}|threads={}",
        reentrant.seen.lock().unwrap().join(">"),
        reentrant.threads.lock().unwrap().len()
    );
    new_string(env, &report)
}

#[no_mangle]
pub unsafe extern "system" fn Java_rexc_test_RustKit_dropReentrant(_: JNIEnv, _: *mut c_void, handle: i64) {
    let reentrant = Box::from_raw(handle as *mut Reentrant);
    let _ = reentrant.module.forget_key_handler();
    drop(reentrant);
}
