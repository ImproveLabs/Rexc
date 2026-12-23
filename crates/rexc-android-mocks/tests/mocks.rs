//! The crate's code against mocks of its Kotlin modules: no JVM is loaded. Each module answers with the mock the test
//! installed, for sync, async, property, closure and event members alike; a member the mock leaves out, or a module
//! with no mock, fails with `ERR_REXC_NOT_MOCKED`.
//!
//! A mock is per process, as the module it stands for is, so the cases run in order in one test.
use rexc_android_mocks::*;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

/// A mock that answers a few members of `RexcTest` and records what it was asked.
#[derive(Default)]
struct FakeRexcTest {
    counter: AtomicI32,
    attachment: Mutex<Option<Vec<u8>>>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl RexcTestMock for FakeRexcTest {
    fn centroid(&self, points: &[Point]) -> rexc::Result<Point> {
        self.calls.lock().unwrap().push("centroid".into());
        if points.is_empty() {
            return Err(rexc::Error::new("ERR_NO_POINTS", "no points"));
        }
        let n = points.len() as f64;
        Ok(Point { x: points.iter().map(|p| p.x).sum::<f64>() / n, y: points.iter().map(|p| p.y).sum::<f64>() / n })
    }

    fn greet(&self, name: &str) -> rexc::Result<String> {
        Ok(format!("Hello, {name}"))
    }

    fn counter(&self) -> rexc::Result<i32> {
        Ok(self.counter.load(Ordering::SeqCst))
    }

    fn set_counter(&self, value: i32) -> rexc::Result<()> {
        self.counter.store(value, Ordering::SeqCst);
        Ok(())
    }

    fn maybe_reversed(&self, bytes: Option<&[u8]>) -> rexc::Result<Option<Vec<u8>>> {
        Ok(bytes.map(|bytes| bytes.iter().rev().copied().collect()))
    }

    fn attachment(&self) -> rexc::Result<Option<Vec<u8>>> {
        Ok(self.attachment.lock().unwrap().clone())
    }

    fn set_attachment(&self, value: Option<&[u8]>) -> rexc::Result<()> {
        *self.attachment.lock().unwrap() = value.map(<[u8]>::to_vec);
        Ok(())
    }

    fn twice(&self, f: &rexc::Closure<(i32,), i32>, x: i32) -> rexc::Result<i32> {
        // As Kotlin would: call the Rust closure the caller passed, twice.
        f.call((f.call((x,))?,))
    }

    fn double_later(&self, x: i32, _delay_ms: i64) -> rexc::AsyncCall<i32> {
        rexc::AsyncCall::from_future(async move { Ok(x * 2) })
    }

    fn send_tick(&self, count: i32) -> rexc::Result<()> {
        // The member `emitTick` beside the event `tick`: the mock's sender is `emit_tick`.
        RexcTest::get().emit_tick(Tick { count, label: "mocked".into(), at: None });
        Ok(())
    }
}

struct Ticks(Arc<Mutex<Vec<i32>>>);

impl RexcTestEvents for Ticks {
    fn tick(&self, tick: Tick) {
        self.0.lock().unwrap().push(tick.count);
    }
}

struct FakeServices;

impl ActivityServicesMock for FakeServices {
    fn activities(&self) -> rexc::Result<Vec<rexc::ActivityId>> {
        Ok(vec![rexc::ActivityId(3), rexc::ActivityId(7)])
    }

    fn describe(&self, activity: rexc::ActivityId) -> rexc::Result<String> {
        match activity.0 {
            7 => Err(rexc::Error::new("ERR_ACTIVITY_GONE", "activity 7 is gone")),
            id => Ok(format!("activity {id}")),
        }
    }
}

#[test]
fn the_crate_runs_against_mocks_of_its_kotlin_modules() {
    // The lock other tests' mocks hold, so none is installed while this one checks the module with no mock.
    let _exclusive = rexc::mock::exclusive();
    // No mock yet: the call fails, naming the module and member, instead of reaching for a JVM.
    let error = greet_centre(&[]).unwrap_err();
    assert_eq!(
        (error.code.as_str(), error.message.as_str()),
        ("ERR_REXC_NOT_MOCKED", "Rexc module 'RexcTest': 'centroid' is not mocked")
    );

    let calls = Arc::new(Mutex::new(Vec::new()));
    let _mock = RexcTest::mock(FakeRexcTest { calls: calls.clone(), ..Default::default() });

    // Sync members, an error the mock returns, and a member it leaves out.
    assert_eq!(greet_centre(&[Point { x: 0.0, y: 0.0 }, Point { x: 2.0, y: 4.0 }]).unwrap(), "Hello, (1, 2)");
    assert_eq!(greet_centre(&[]).unwrap_err().code, "ERR_NO_POINTS");
    assert_eq!(calls.lock().unwrap().len(), 2);
    let error = RexcTest::get().add(1, 2).unwrap_err();
    assert_eq!(
        (error.code.as_str(), error.message.as_str()),
        ("ERR_REXC_NOT_MOCKED", "Rexc module 'RexcTest': 'add' is not mocked")
    );

    // A property with its setter.
    assert_eq!(bump().unwrap(), 1);
    assert_eq!(bump().unwrap(), 2);
    assert_eq!(RexcTest::get().title().unwrap_err().code, "ERR_REXC_NOT_MOCKED");

    // Optional bytes: an argument, a result and a property, with and without a value.
    assert_eq!(RexcTest::get().maybe_reversed(Some(&[1, 2])).unwrap(), Some(vec![2, 1]));
    assert_eq!(RexcTest::get().maybe_reversed(None).unwrap(), None);
    RexcTest::get().set_attachment(Some(&[3])).unwrap();
    assert_eq!(RexcTest::get().attachment().unwrap(), Some(vec![3]));
    RexcTest::get().set_attachment(None).unwrap();
    assert_eq!(RexcTest::get().attachment().unwrap(), None);

    // A closure the mock calls back, and one revoked by its owner.
    assert_eq!(twice_doubled(3).unwrap(), 12);
    let revoked = rexc::Closure::new(|value: i32| value);
    revoked.revoke();
    assert_eq!(RexcTest::get().twice(&revoked, 1).unwrap_err().code, "ERR_REXC_CLOSURE_DROPPED");

    // An async member, and one the mock leaves out.
    assert_eq!(rexc::block_on(later_plus_one(20)).unwrap(), 41);
    assert_eq!(rexc::block_on(RexcTest::get().hang()).unwrap_err().code, "ERR_REXC_NOT_MOCKED");

    // Events: the mock sends one when asked; a test sends one directly; dropping the subscription stops delivery.
    let (subscription, count) = count_ticks().unwrap();
    RexcTest::get().send_tick(1).unwrap();
    RexcTest::get().emit_tick(Tick { count: 2, label: "direct".into(), at: Some(Point { x: 1.0, y: 1.0 }) });
    assert_eq!(count.load(Ordering::SeqCst), 2);
    drop(subscription);
    RexcTest::get().send_tick(3).unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 2);

    // Every event at once: one implementation of the events trait, one subscription. It implements only `tick`.
    let heard = Arc::new(Mutex::new(Vec::new()));
    let all = RexcTest::get().subscribe_all(Ticks(heard.clone())).unwrap();
    RexcTest::get().send_tick(4).unwrap();
    RexcTest::get().emit_tick(Tick { count: 5, label: "direct".into(), at: None });
    assert_eq!(*heard.lock().unwrap(), vec![4, 5]);
    drop(all);
    RexcTest::get().send_tick(6).unwrap();
    assert_eq!(*heard.lock().unwrap(), vec![4, 5]);

    // Activity ids, which exist on every backend, and the error a gone activity gives.
    assert_eq!(describe_activities().unwrap_err().code, "ERR_REXC_NOT_MOCKED");
    let _mock = ActivityServices::mock(FakeServices);
    let error = describe_activities().unwrap_err();
    assert_eq!(error.kind(), rexc::ErrorKind::ActivityGone);
    assert_eq!(ActivityServices::get().describe(rexc::ActivityId(3)).unwrap(), "activity 3");

    // A second mock replaces the first.
    struct Quiet;
    impl RexcTestMock for Quiet {}
    let _mock = RexcTest::mock(Quiet);
    assert_eq!(RexcTest::get().greet("x").unwrap_err().code, "ERR_REXC_NOT_MOCKED");
}
