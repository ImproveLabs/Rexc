use super::fakes::Fakes;
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;

/// A service: `dyn Trait` for a trait with `#[rexc::service]`, which implements this. Rust calls it with
/// [`rexc::service`](crate::service) or [`rexc::try_service`](crate::try_service).
pub trait Service: Send + Sync + 'static {
    /// The trait's path, `crate::module::Trait`, as errors name it.
    const NAME: &'static str;

    /// Whether it must have a provider: every service but those declared `#[rexc::service(optional)]`.
    #[doc(hidden)]
    const REQUIRED: bool;

    /// Where the process's provider is kept.
    #[doc(hidden)]
    fn slot() -> &'static Slot<Self>;
}

/// A service that must have a provider, which [`rexc::service`](crate::service) may call: every service but those
/// declared `#[rexc::service(optional)]`, which only [`rexc::try_service`](crate::try_service) reaches.
pub trait Required: Service {}

/// The provider of one service: set once by the link crate, for the rest of the process.
#[doc(hidden)]
pub struct Slot<T: ?Sized + 'static> {
    pub(super) provider: OnceLock<&'static T>,
    /// What a test installed with `rexc::mock::service`, which wins over the provider.
    pub(super) fakes: Fakes<T>,
    /// Whether a lookup that found no provider has been reported.
    pub(super) reported: AtomicBool,
}

impl<T: ?Sized + 'static> Slot<T> {
    pub const fn new() -> Self {
        Slot { provider: OnceLock::new(), fakes: Fakes::new(), reported: AtomicBool::new(false) }
    }
}

impl<T: ?Sized + 'static> Default for Slot<T> {
    fn default() -> Self {
        Self::new()
    }
}
