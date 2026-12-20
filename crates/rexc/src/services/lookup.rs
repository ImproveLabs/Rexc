use super::{Required, Service};
use crate::{Error, Result};

/// The process's provider of the service `T` (`dyn Trait`). Panics with `ERR_REXC_NO_SERVICE`, naming the trait, when
/// none is installed: in a checked app only before `rexc_autolink::start()`, or in a test that installed no fake
/// (`rexc::mock::service`). [`try_service`] returns the error instead.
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
             rexc_autolink::start() has not run yet, or a test installed no fake (rexc::mock::service)",
        ),
    )
}

#[track_caller]
#[inline]
pub fn service<T: ?Sized + Required>() -> &'static T {
    match try_service::<T>() {
        Ok(provider) => provider,
        Err(error) => panic!("{error}"),
    }
}

/// The process's provider of the service `T`, or `ERR_REXC_NO_SERVICE` naming the trait when none is installed. The only
/// way to reach a service declared `#[rexc::service(optional)]`.
#[inline]
pub fn try_service<T: ?Sized + Service>() -> Result<&'static T> {
    let slot = T::slot();
    if let Some(fake) = slot.fakes.get() {
        return Ok(fake);
    }
    slot.provider.get().copied().ok_or_else(|| no_service(T::NAME))
}

/// Installs `provider` as the process's provider of `T`; the generated link crate calls it once per provider, before
/// anything else in `start()`. A second provider is refused, reported and `false`: `rexc` reports two providers when it
/// generates the link crate, so this only happens to a hand-written one.
#[doc(hidden)]
pub fn install<T: ?Sized + Service>(provider: &'static T) -> bool {
    if T::slot().provider.set(provider).is_err() {
        eprintln!("rexc: service `{}` has a provider already; the second one is ignored", T::NAME);
        return false;
    }
    true
}
