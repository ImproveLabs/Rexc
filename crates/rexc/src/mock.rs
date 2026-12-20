//! Mocks of modules, for `cargo test` with no Swift or Kotlin built.
//!
//! With the `mock` feature, the generated API of each module, Swift or Kotlin, calls a Rust implementation of
//! `<Module>Mock` instead of the module, and references no Swift symbol and no JVM, so a crate that calls modules
//! builds and tests on a machine where their platform half was never built. A Kotlin module is its mock also without
//! the feature wherever Kotlin can't run (the Apple backend, such as a development Mac), so code that calls Kotlin
//! modules compiles and tests there as it is.
//!
//! A test installs a mock with `let _mock = <Module>::mock(...)`; each member it doesn't implement fails with
//! `ERR_REXC_NOT_MOCKED`, as does every member of a module with no mock installed. A test sends a module's event with
//! `<Module>::get().emit_<event>(...)`, which runs the Rust listeners as the module would.
//!
//! A module and its mock are per process, but a mock is installed only while the [`Mocked`] guard `mock()` returns
//! lives. Dropping it puts back what was installed before and removes the listeners subscribed to the module's events
//! since. Every guard holds one process-wide lock, re-entrant on the thread that took it, so a test may mock several
//! modules and the tests that install mocks run one at a time: cargo's parallel test threads never see each other's
//! mocks, listeners or events. Keep the guard in a binding for the whole test, `let _mock = ...`; `let _ = ...` drops
//! it at once.
//!
//! Activities follow the same rule: under mocks, [`crate::on_activity`] hears the activities a test reports with
//! [`activity`], and a guard dropping removes the activities created and the listeners subscribed since.

use crate::{ActivityChange, ActivityId, Bound, Error, Result, Subscription};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::thread::ThreadId;

/// What a [`Mocked`] guard runs when it drops: puts one piece of a module's mocked state back.
type Undo = Box<dyn FnOnce() + Send>;

/// The lock every [`Mocked`] guard holds: one per process, re-entrant on the thread that holds it.
struct MockLock {
    state: Mutex<(Option<ThreadId>, usize)>,
    free: Condvar,
}

static MOCK_LOCK: MockLock = MockLock { state: Mutex::new((None, 0)), free: Condvar::new() };

/// A hold on [`MOCK_LOCK`]; released when the last hold of its thread drops, on whichever thread it drops.
struct MockLockHold;

impl MockLockHold {
    fn take() -> MockLockHold {
        let me = std::thread::current().id();
        let mut state = MOCK_LOCK.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        while state.0.is_some_and(|owner| owner != me) {
            state = MOCK_LOCK.free.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        *state = (Some(me), state.1 + 1);
        MockLockHold
    }
}

impl Drop for MockLockHold {
    fn drop(&mut self) {
        let mut state = MOCK_LOCK.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.1 -= 1;
        if state.1 == 0 {
            state.0 = None;
            MOCK_LOCK.free.notify_all();
        }
    }
}

/// What `<Module>::mock(...)` returns: the mock answers while this lives. Dropping it (at the end of the test, or
/// when it unwinds) puts back the mock installed before, none in a fresh test, and removes the listeners subscribed to
/// the module's events since it was installed, so nothing of one test reaches the next.
///
/// It also holds the process-wide mock lock: a test on another thread that installs a mock waits in `mock()` until
/// this test's guards are gone. The lock is re-entrant on the installing thread, so one test may mock several modules
/// (or one module twice). Install the mocks first, before the code under test calls or subscribes to their modules,
/// and from the test's own thread: a thread the code under test spawns may call and subscribe freely, but must not
/// call `mock()` while another thread holds a guard.
#[must_use = "the mock is uninstalled when this guard drops: keep it for the whole test with `let _mock = ...` \
              (`let _ = ...` drops it at once)"]
pub struct Mocked {
    undo: Vec<Undo>,
    _lock: MockLockHold,
}

impl Mocked {
    /// Installs `mock` in `slot` for the module whose events are `events`. Generated `mock()` functions call this.
    #[doc(hidden)]
    pub fn install<M: ?Sized + Send + Sync + 'static>(slot: &Slot<M>, mock: Arc<M>, events: &[&dyn Scoped]) -> Mocked {
        let lock = MockLockHold::take();
        let mut undo = Vec::with_capacity(events.len() + 2);
        undo.push(activities().scope());
        undo.push(slot.install(mock));
        undo.extend(events.iter().map(|events| events.scope()));
        Mocked { undo, _lock: lock }
    }
}

impl Mocked {
    /// Takes the mock lock, then runs `install`, whose undo the guard runs when it drops. Unused in a device build,
    /// which has no service fakes.
    #[allow(dead_code)]
    pub(crate) fn with(install: impl FnOnce() -> Undo) -> Mocked {
        let lock = MockLockHold::take();
        let undo = vec![activities().scope(), install()];
        Mocked { undo, _lock: lock }
    }
}

/// Installs `fake` as the provider of the service `T` (`dyn Trait`) while the returned guard lives, in place of any
/// provider the link crate installed: what a unit test of a crate that calls `rexc::service::<dyn Trait>()` uses, since
/// no link crate is there. It takes the same process-wide lock as a module's `mock()`, so a test may mix both, and
/// dropping the guard puts back the fake installed before, none in a fresh test. The fake is leaked, so a reference
/// `rexc::service` returned stays valid after the guard drops.
///
/// ```ignore
/// let _scene = rexc::mock::service::<dyn OpeningScene>(FakeScene { ready: true });
/// ```
///
/// It exists in a build for macOS, Linux or Windows and wherever `rexc`'s `mock` feature is on: an Android, iOS or web
/// build without `mock` keeps a service call to the provider's plain load.
#[cfg(any(
    feature = "mock",
    not(any(
        target_os = "android",
        target_os = "ios",
        target_os = "tvos",
        target_os = "visionos",
        target_os = "watchos",
        target_arch = "wasm32"
    ))
))]
pub fn service<T: ?Sized + crate::Service>(fake: impl crate::services::Fake<T>) -> Mocked {
    crate::services::mock_service(fake)
}

/// The mock lock alone, with nothing installed: for a test that checks how a module behaves with no mock (every
/// member `ERR_REXC_NOT_MOCKED`) while other tests install theirs. Keep it as `let _exclusive = rexc::mock::exclusive();`
/// before the check; installing mocks on the same thread afterwards is allowed.
pub fn exclusive() -> Mocked {
    let lock = MockLockHold::take();
    Mocked { undo: vec![activities().scope()], _lock: lock }
}

impl Drop for Mocked {
    fn drop(&mut self) {
        // In reverse: the listeners go before the mock they could still call, and the lock (a field) after both.
        while let Some(undo) = self.undo.pop() {
            undo();
        }
    }
}

/// A mocked module's event: [`Mocked`] remembers what it has now and removes what is added after.
#[doc(hidden)]
pub trait Scoped {
    fn scope(&self) -> Box<dyn FnOnce() + Send>;
}

/// The one instance of a mocked module, as `<Module>::try_get()` returns it on this backend ([`Bound`]).
pub struct Instance<T> {
    #[cfg(not(target_arch = "wasm32"))]
    cell: OnceLock<T>,
    #[cfg(target_arch = "wasm32")]
    cell: OnceLock<Arc<T>>,
}

impl<T> Instance<T> {
    pub const fn new() -> Self {
        Instance { cell: OnceLock::new() }
    }

    /// The instance, made by `make` on first use.
    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    pub fn get(&'static self, make: impl FnOnce() -> T) -> Bound<T> {
        Bound::from(self.cell.get_or_init(make))
    }

    /// The instance, made by `make` on first use.
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn get(&'static self, make: impl FnOnce() -> T) -> Bound<T> {
        Bound::from(self.cell.get_or_init(|| Arc::new(make())).clone())
    }
}

impl<T> Default for Instance<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// `ERR_REXC_NOT_MOCKED`: a test called a member that its mock doesn't implement, or a module with no mock.
pub fn not_mocked(module: &str, member: &str) -> Error {
    Error::new("ERR_REXC_NOT_MOCKED", format!("Rexc module '{module}': '{member}' is not mocked"))
}

/// The mock a module answers with: none until a test installs one.
pub struct Slot<M: ?Sized> {
    mock: Arc<RwLock<Option<Arc<M>>>>,
}

impl<M: ?Sized + Send + Sync + 'static> Slot<M> {
    pub fn new() -> Self {
        Slot { mock: Arc::new(RwLock::new(None)) }
    }

    /// Installs `mock` and returns what puts the one before back ([`Mocked`]).
    fn install(&self, mock: Arc<M>) -> Undo {
        let slot = self.mock.clone();
        let previous =
            std::mem::replace(&mut *slot.write().unwrap_or_else(|poisoned| poisoned.into_inner()), Some(mock));
        Box::new(move || *slot.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = previous)
    }

    /// The installed mock, or `ERR_REXC_NOT_MOCKED` naming the module and member.
    pub fn get(&self, module: &str, member: &str) -> Result<Arc<M>> {
        self.mock
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
            .ok_or_else(|| not_mocked(module, member))
    }
}

impl<M: ?Sized + Send + Sync + 'static> Default for Slot<M> {
    fn default() -> Self {
        Self::new()
    }
}

type Listener<P> = Arc<dyn Fn(Result<P>) + Send + Sync>;

/// The Rust listeners of one event of a mocked module.
pub struct Listeners<P> {
    shared: Arc<Mutex<(u64, Vec<(u64, Listener<P>)>)>>,
}

impl<P: Clone + Send + 'static> Listeners<P> {
    pub fn new() -> Self {
        Listeners { shared: Arc::new(Mutex::new((0, Vec::new()))) }
    }

    /// Adds a listener; dropping the subscription removes it.
    pub fn subscribe<F: Fn(Result<P>) + Send + Sync + 'static>(&self, listener: F) -> Subscription {
        let token = {
            let mut shared = self.shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            shared.0 += 1;
            let token = shared.0;
            shared.1.push((token, Arc::new(listener)));
            token
        };
        let weak = Arc::downgrade(&self.shared);
        Subscription::from_fn(move || {
            if let Some(shared) = weak.upgrade() {
                shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).1.retain(|(t, _)| *t != token);
            }
        })
    }

    /// Runs every listener with `payload`, on this thread, as Swift's send does on its thread.
    pub fn emit(&self, payload: P) {
        let listeners: Vec<Listener<P>> = {
            let guard = self.shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if guard.1.is_empty() {
                return;
            }
            guard.1.iter().map(|(_, l)| l.clone()).collect()
        };
        let len = listeners.len();
        for (index, listener) in listeners.into_iter().enumerate() {
            if index + 1 == len {
                listener(Ok(payload));
                break;
            }
            listener(Ok(payload.clone()));
        }
    }

    /// How many listeners there are.
    pub fn count(&self) -> usize {
        self.shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).1.len()
    }
}

impl<P: Clone + Send + 'static> Default for Listeners<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: Clone + Send + 'static> Scoped for Listeners<P> {
    /// Remembers the last subscription now; the returned undo removes every one subscribed after it.
    fn scope(&self) -> Box<dyn FnOnce() + Send> {
        let shared = self.shared.clone();
        let mark = shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        Box::new(move || {
            shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).1.retain(|(token, _)| *token <= mark);
        })
    }
}

/// The activities a test reports ([`activity`]), which [`crate::on_activity`] follows under mocks.
struct Activities {
    listeners: Listeners<ActivityChange>,
    alive: Mutex<Vec<ActivityId>>,
}

fn activities() -> &'static Activities {
    static ACTIVITIES: OnceLock<Activities> = OnceLock::new();
    ACTIVITIES.get_or_init(|| Activities { listeners: Listeners::new(), alive: Mutex::new(Vec::new()) })
}

impl Activities {
    /// Remembers the activities alive and the listeners now; the returned undo puts them back ([`Mocked`]).
    fn scope(&'static self) -> Undo {
        let listeners = self.listeners.scope();
        let alive = self.alive.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        Box::new(move || {
            listeners();
            *self.alive.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = alive;
        })
    }
}

/// Reports a lifecycle change of an activity to the listeners of [`crate::on_activity`], as Android does, on this
/// thread. `Created` adds the activity to those alive, which a listener that subscribes later hears first;
/// `Destroyed` removes it.
///
/// Report from the thread that holds a [`Mocked`] guard (a module's `mock()`, or [`exclusive`]): when the guard drops,
/// the activities created and the listeners subscribed since are gone, so nothing of one test reaches the next.
/// Fails with `ERR_REXC_MOCK_ACTIVITY`, reporting nothing, on another thread, for a `Created` of an activity alive and
/// for a `Destroyed` of one that isn't: Android sends neither.
pub fn activity(change: ActivityChange) -> Result<()> {
    let refused = |message: String| Err(Error::new("ERR_REXC_MOCK_ACTIVITY", message));
    let me = std::thread::current().id();
    if MOCK_LOCK.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).0 != Some(me) {
        return refused(format!(
            "report {change:?} from the thread that holds a mock guard (a module's mock(), or rexc::mock::exclusive())"
        ));
    }
    let state = activities();
    {
        let mut alive = state.alive.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match change {
            ActivityChange::Created(id) if alive.contains(&id) => {
                return refused(format!("activity {} is already alive", id.0));
            }
            ActivityChange::Created(id) => alive.push(id),
            ActivityChange::Destroyed(id) => match alive.iter().position(|a| *a == id) {
                Some(at) => {
                    alive.remove(at);
                }
                None => return refused(format!("activity {} is not alive", id.0)),
            },
        }
    }
    state.listeners.emit(change);
    Ok(())
}

/// [`crate::on_activity`] under mocks: the activities alive now first, then each one [`activity`] reports.
#[cfg_attr(not(any(feature = "mock", all(target_vendor = "apple", not(feature = "jvm")))), allow(dead_code))]
pub(crate) fn on_activity(listener: impl Fn(ActivityChange) + Send + Sync + 'static) -> Result<Subscription> {
    let state = activities();
    let listener = Arc::new(listener);
    let heard = listener.clone();
    let (alive, subscription) = {
        let alive = state.alive.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let subscription = state.listeners.subscribe(move |change| {
            if let Ok(change) = change {
                heard(change)
            }
        });
        (alive.clone(), subscription)
    };
    for id in alive {
        listener(ActivityChange::Created(id));
    }
    Ok(subscription)
}
