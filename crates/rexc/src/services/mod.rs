//! Services: a Rust trait one crate declares (`#[rexc::service]`) and another implements (`#[rexc::provide]`), which
//! the generated link crate installs before it registers a module or runs a start hook (SERVICES.md 3). A crate calls
//! one with [`service`] when Cargo will not let it depend on the crate that implements it.

mod coerce;
mod fakes;
mod lookup;
mod slot;

pub use coerce::{Coerce, Fake, Provider};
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
pub(crate) use fakes::mock_service;
pub use lookup::{install, service, try_service};
pub use slot::{Required, Service, Slot};
