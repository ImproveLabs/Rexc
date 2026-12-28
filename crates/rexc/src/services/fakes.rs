//! The fakes a test installs for services (`rexc::mock::service`). They exist in a build for macOS, Linux or Windows,
//! where tests run, and wherever `rexc`'s `mock` feature is on. An Android, iOS or web build without `mock` has none,
//! and a service call there is the provider's plain load.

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
mod installed {
    use super::super::{Fake, Service};
    use crate::mock::Mocked;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::RwLock;

    /// How many fakes are installed in the process: [`Fakes::get`] takes no lock while there are none.
    static INSTALLED: AtomicUsize = AtomicUsize::new(0);

    /// The fake installed for one service, if any.
    pub struct Fakes<T: ?Sized + 'static> {
        fake: RwLock<Option<&'static T>>,
    }

    impl<T: ?Sized + 'static> Fakes<T> {
        pub const fn new() -> Self {
            Fakes { fake: RwLock::new(None) }
        }

        #[inline]
        pub fn get(&self) -> Option<&'static T> {
            if INSTALLED.load(Ordering::Relaxed) == 0 {
                return None;
            }
            *self.fake.read().unwrap_or_else(|poisoned| poisoned.into_inner())
        }

        /// Installs `fake` and returns the one it replaces.
        fn replace(&self, fake: Option<&'static T>) -> Option<&'static T> {
            std::mem::replace(&mut *self.fake.write().unwrap_or_else(|poisoned| poisoned.into_inner()), fake)
        }
    }

    /// `rexc::mock::service`.
    pub fn mock_service<T: ?Sized + Service>(fake: impl Fake<T>) -> Mocked {
        let fakes = &T::slot().fakes;
        let fake = fake.leak();
        Mocked::with(move || {
            let previous = fakes.replace(Some(fake));
            INSTALLED.fetch_add(1, Ordering::AcqRel);
            Box::new(move || {
                fakes.replace(previous);
                INSTALLED.fetch_sub(1, Ordering::AcqRel);
            })
        })
    }
}

#[cfg(not(any(
    feature = "mock",
    not(any(
        target_os = "android",
        target_os = "ios",
        target_os = "tvos",
        target_os = "visionos",
        target_os = "watchos",
        target_arch = "wasm32"
    ))
)))]
mod installed {
    /// No fakes in a device build.
    pub struct Fakes<T: ?Sized + 'static>(std::marker::PhantomData<fn() -> &'static T>);

    impl<T: ?Sized + 'static> Fakes<T> {
        pub const fn new() -> Self {
            Fakes(std::marker::PhantomData)
        }

        #[inline(always)]
        pub fn get(&self) -> Option<&'static T> {
            None
        }
    }
}

pub(crate) use installed::Fakes;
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
pub(crate) use installed::mock_service;
