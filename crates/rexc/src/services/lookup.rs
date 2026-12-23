use super::{Required, Service};
use crate::{Error, Result};
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the process has installed any service: the link crate's `install_services()` or `start()` has run.
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// The process's provider of the service `T` (`dyn Trait`). Panics with `ERR_REXC_NO_SERVICE`, naming the trait, when
/// none is installed: in a checked app only before `rexc_autolink::start()` (or `install_services()`), or in a test that
/// installed no fake (`rexc::mock::service`). [`try_service`] returns the error instead.
///
/// ```ignore
/// let room_ready = rexc::service::<dyn OpeningScene>().ready();
/// ```
#[cold]
#[inline(never)]
fn no_service(name: &'static str) -> Error {
    Error::new(
        "ERR_REXC_NO_SERVICE",
        format!(
            "Rexc service `{name}` has no provider: no linked crate provides it (`#[rexc::provide]`), \
             rexc_autolink::start() or install_services() has not run yet, or a test installed no fake (rexc::mock::service)",
        ),
    )
}

#[track_caller]
#[inline]
pub fn service<T: ?Sized + Required>() -> &'static T {
    match find::<T>() {
        Some(provider) => provider,
        None => panic!("{}", no_service(T::NAME)),
    }
}

/// The process's provider of the service `T`, or `ERR_REXC_NO_SERVICE` naming the trait when none is installed. The only
/// way to reach a service declared `#[rexc::service(optional)]`.
///
/// The first failure is also reported, once for each service, on stderr or the web's console, since a caller may drop
/// the error: when the service must have a provider, or when the process has installed no service at all. Never with
/// `rexc`'s `mock` feature, where services are fakes.
#[inline]
pub fn try_service<T: ?Sized + Service>() -> Result<&'static T> {
    find::<T>().ok_or_else(|| missing(T::NAME, T::REQUIRED, &T::slot().reported))
}

#[inline]
fn find<T: ?Sized + Service>() -> Option<&'static T> {
    let slot = T::slot();
    slot.fakes.get().or_else(|| slot.provider.get().copied())
}

#[cold]
#[inline(never)]
fn missing(name: &'static str, required: bool, reported: &AtomicBool) -> Error {
    let error = no_service(name);
    let unexpected = required || !INSTALLED.load(Ordering::Acquire);
    if !cfg!(feature = "mock") && unexpected && !reported.swap(true, Ordering::Relaxed) {
        crate::report::report(&error.message);
    }
    error
}

/// Installs `provider` as the process's provider of `T`; the generated link crate's `install_services()` calls it once
/// per provider, before anything else in `start()`. A second provider is refused, reported and `false`: `rexc` reports two providers when it
/// generates the link crate, so this only happens to a hand-written one.
#[doc(hidden)]
pub fn install<T: ?Sized + Service>(provider: &'static T) -> bool {
    INSTALLED.store(true, Ordering::Release);
    if T::slot().provider.set(provider).is_err() {
        crate::report::report(&format!("service `{}` has a provider already; the second one is ignored", T::NAME));
        return false;
    }
    true
}
