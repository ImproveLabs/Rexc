//! A mock that keeps the closures its callers install, as Kotlin keeps a lambda: it holds them past the
//! installing call (`Closure::hold`) and calls them later from another thread, with typed arguments and
//! results. The owner dropping its `Closure` revokes them for the mock as for Kotlin; a detached one lives
//! until the mock lets go.
use rexc_android_mocks::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// A fake of the module's key handling: `onKey` keeps the handler, `pressKey` and `pressKeyOnThread` call it.
#[derive(Default)]
struct FakeKeys {
    handler: Mutex<Option<rexc::HeldClosure<(KeyEvent,), bool>>>,
    async_handler: Mutex<Option<rexc::HeldAsyncClosure<(i32,), i32>>>,
    installed_create: Mutex<Option<rexc::HeldClosure<(KeyEvent,), bool>>>,
    installed_release: Mutex<Option<rexc::HeldClosure<(i64,), ()>>>,
}

impl FakeKeys {
    fn handler(&self) -> rexc::Result<rexc::HeldClosure<(KeyEvent,), bool>> {
        self.handler.lock().unwrap().clone().ok_or_else(|| rexc::Error::new("ERR_NO_HANDLER", "no key handler"))
    }
}

impl RexcTestMock for FakeKeys {
    fn visit_blob(
        &self,
        bytes: &[u8],
        name: &str,
        times: i32,
        visit: &rexc::Closure<(rexc::Borrowed<[u8]>, rexc::Borrowed<str>, i32), i32>,
    ) -> rexc::Result<i32> {
        // A mock lends its own bytes, as the platform does.
        let held = visit.hold();
        (0..times).map(|index| held.call((bytes, name, index))).sum()
    }

    fn on_key(&self, handler: &rexc::Closure<(KeyEvent,), bool>) -> rexc::Result<()> {
        *self.handler.lock().unwrap() = Some(handler.hold());
        Ok(())
    }

    fn press_key(&self, code: i32) -> rexc::Result<bool> {
        self.handler()?.call((KeyEvent { code, name: format!("key {code}") },))
    }

    fn press_key_on_thread(&self, code: i32) -> rexc::Result<String> {
        // As a platform thread would: the closure runs there, not on the caller's thread.
        let handler = self.handler()?;
        let handled =
            std::thread::spawn(move || handler.call((KeyEvent { code, name: "threaded".into() },))).join().unwrap()?;
        Ok(format!("{handled}"))
    }

    fn forget_key_handler(&self) -> rexc::Result<()> {
        self.handler.lock().unwrap().take();
        Ok(())
    }

    fn on_async(&self, handler: &rexc::AsyncClosure<(i32,), i32>) -> rexc::Result<()> {
        *self.async_handler.lock().unwrap() = Some(handler.hold());
        Ok(())
    }

    fn call_async_handler(&self, x: i32) -> rexc::AsyncCall<String> {
        let Some(handler) = self.async_handler.lock().unwrap().clone() else {
            return rexc::AsyncCall::ready(Err(rexc::Error::new("ERR_NO_HANDLER", "no async handler")));
        };
        rexc::AsyncCall::from_future(async move { Ok(handler.call((x,)).await?.to_string()) })
    }

    fn install_profiles(
        &self,
        create: &rexc::Closure<(KeyEvent,), bool>,
        release: &rexc::Closure<(i64,), ()>,
    ) -> rexc::Result<()> {
        *self.installed_create.lock().unwrap() = Some(create.hold());
        *self.installed_release.lock().unwrap() = Some(release.hold());
        Ok(())
    }

    fn create_profile(&self, code: i32, name: &str) -> rexc::Result<bool> {
        let Some(create) = self.installed_create.lock().unwrap().clone() else {
            return Err(rexc::Error::new("ERR_REXC_NOT_INSTALLED", "'RexcTest.profiles' is not installed"));
        };
        create.call((KeyEvent { code, name: name.into() },))
    }

    fn release_profile(&self, id: i64) -> rexc::Result<()> {
        let Some(release) = self.installed_release.lock().unwrap().clone() else {
            return Err(rexc::Error::new("ERR_REXC_NOT_INSTALLED", "'RexcTest.profiles' is not installed"));
        };
        release.call((id,))
    }
}

/// Sets its flag when dropped: shows when the Rust function itself is freed.
struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn a_mock_keeps_a_closure_and_calls_it_later_from_another_thread() {
    let _mock = RexcTest::mock(FakeKeys::default());
    let module = RexcTest::get();

    // Installed and returned; the mock calls it later, here and from a thread of its own, and the code under test
    // sees its arguments and the mock its result.
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let handler = rexc::Closure::new(move |event: KeyEvent| {
        log.lock().unwrap().push((event.code, event.name, std::thread::current().id()));
        event.code % 2 == 0
    });
    module.on_key(&handler).unwrap();
    assert!(module.press_key(4).unwrap());
    assert_eq!(module.press_key_on_thread(7).unwrap(), "false");
    {
        let seen = seen.lock().unwrap();
        assert_eq!((seen[0].0, seen[1].0, seen[1].1.as_str()), (4, 7, "threaded"));
        assert_eq!(seen[0].2, std::thread::current().id());
        assert_ne!(seen[1].2, std::thread::current().id());
    }

    // The owner drops it: the mock's later calls fail as Kotlin's would, from any thread.
    drop(handler);
    assert_eq!(module.press_key(1).unwrap_err().kind(), rexc::ErrorKind::ClosureDropped);
    assert_eq!(module.press_key_on_thread(1).unwrap_err().code, "ERR_REXC_CLOSURE_DROPPED");

    // Detached instead: the mock keeps it alive, and the Rust function is freed when the mock lets go.
    let freed = Arc::new(AtomicBool::new(false));
    let flag = DropFlag(freed.clone());
    let detached = rexc::Closure::new(move |event: KeyEvent| {
        let _ = &flag;
        event.code > 0
    });
    module.on_key(&detached).unwrap();
    detached.detach();
    assert!(module.press_key_on_thread(3).is_ok_and(|handled| handled == "true"));
    assert!(!freed.load(Ordering::SeqCst));
    module.forget_key_handler().unwrap();
    assert!(freed.load(Ordering::SeqCst));

    // One that borrows its arguments reads the mock's own bytes.
    let visit =
        rexc::Closure::borrowing(|bytes: &[u8], name: &str, index: i32| (bytes.len() + name.len()) as i32 * index);
    assert_eq!(module.visit_blob(&[1, 2, 3], "ab", 3, &visit).unwrap(), 15);

    // An async closure, kept the same way and awaited from another thread.
    let doubled = rexc::AsyncClosure::new(|x: i32| async move { Ok(x * 2) });
    module.on_async(&doubled).unwrap();
    let answer = std::thread::spawn(|| rexc::block_on(RexcTest::get().call_async_handler(21))).join().unwrap();
    assert_eq!(answer.unwrap(), "42");
    drop(doubled);
    assert_eq!(rexc::block_on(module.call_async_handler(1)).unwrap_err().code, "ERR_REXC_CLOSURE_DROPPED");

    // Installed closures: `install_profiles` takes closures by value and detaches them on Ok(()).
    assert_eq!(module.create_profile(1, "x").unwrap_err().code, "ERR_REXC_NOT_INSTALLED");
    let first_freed = Arc::new(AtomicBool::new(false));
    {
        let flag = DropFlag(first_freed.clone());
        module
            .install_profiles(
                rexc::Closure::new(move |event: KeyEvent| {
                    let _ = &flag;
                    event.code > 0
                }),
                rexc::Closure::new(|_: i64| {}),
            )
            .unwrap();
    }
    assert!(!first_freed.load(Ordering::SeqCst));
    assert!(module.create_profile(5, "ok").unwrap());
    module.release_profile(5).unwrap();
    module
        .install_profiles(rexc::Closure::new(|event: KeyEvent| event.code < 0), rexc::Closure::new(|_: i64| {}))
        .unwrap();
    assert!(first_freed.load(Ordering::SeqCst));
    assert!(!module.create_profile(5, "ok").unwrap());
}
