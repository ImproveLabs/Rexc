//! Rust scenarios the JVM tests in `packages/dev/improve/rexc/android/rexc-test` run. Each entry point takes the Rexc host as two
//! numbers and calls the Kotlin modules through the generated bindings, exactly as an app would.
//! JNI is spoken by hand (three functions of the JNIEnv table): no external crates.

mod activities;
mod android_extra;
mod async_calls;
mod async_closures;
mod bench;
pub mod changes;
mod clipboard;
mod closures;
mod counter;
mod drift;
mod events;
mod floor;
mod installed;
mod jni;
mod leaks;
mod loaded;
mod reentrancy;
mod sync_calls;
mod threads;
mod values;

// --- An Android library's module (android.* bodies), bound from its compile-time manifest ---------

#[path = "buffer_layouts.rs"]
pub mod buffer_layouts;
#[path = "buffers.rs"]
pub mod buffers;
#[path = "coexistence.rs"]
pub mod coexistence;
#[path = "shared_refs.rs"]
pub mod shared_refs;

pub use activities::ActivityWatch;
pub use async_calls::async_report;
pub use async_closures::async_closure_report;
pub use bench::{bench_report, run_loop};
pub use closures::closure_report;
pub use drift::drift_report;
pub use events::{subscribe, Sink};
pub use installed::installed_report;
pub use reentrancy::{reentrant_report, Reentrant};
/// The modules and types the scenarios call, declared in Rust (`rexc-android-mocks`, `#[rexc::module]`).
pub use rexc_android_mocks as generated;
pub use sync_calls::sync_report;
pub use threads::threads_report;
pub use values::values_report;

pub use activities::{
    Java_rexc_test_RustKit_activityReport, Java_rexc_test_RustKit_serviceProcess,
    Java_rexc_test_RustKit_unwatchActivities, Java_rexc_test_RustKit_watchActivities,
};
pub use android_extra::{Java_rexc_test_RustKit_reaches, Java_rexc_test_RustKit_uptime};
pub use async_calls::Java_rexc_test_RustKit_asyncCalls;
pub use async_closures::Java_rexc_test_RustKit_asyncClosures;
pub use bench::{Java_rexc_test_RustKit_bench, Java_rexc_test_RustKit_loop};
pub use clipboard::Java_rexc_test_RustKit_clipboard;
pub use closures::{
    Java_rexc_test_RustKit_closures, Java_rexc_test_RustKit_detachedDropped, Java_rexc_test_RustKit_installBenchClosures,
};
pub use counter::{
    Java_rexc_test_RustKit_adderAudience, Java_rexc_test_RustKit_counterSum, Java_rexc_test_RustKit_counterSumUnaided,
};
pub use drift::Java_rexc_test_RustKit_drift;
pub use events::{
    Java_rexc_test_RustKit_emit, Java_rexc_test_RustKit_received, Java_rexc_test_RustKit_subscribe,
    Java_rexc_test_RustKit_unsubscribe,
};
pub use floor::{Java_rexc_test_RustKit_rawBufferFloor, Java_rexc_test_RustKit_rawEcho, Java_rexc_test_RustKit_rawFloor};
pub use installed::{Java_rexc_test_RustKit_installed, Java_rexc_test_RustKit_installedReplacedDropped};
pub use jni::{Java_rexc_test_RustKit_changes, Java_rexc_test_RustKit_coexistence};
pub use leaks::{
    Java_rexc_test_RustKit_dropNeverHandler, Java_rexc_test_RustKit_installNeverHandler,
    Java_rexc_test_RustKit_leakScenario, Java_rexc_test_RustKit_liveAllocations, Java_rexc_test_RustKit_neverReport,
    Java_rexc_test_RustKit_wakeNever,
};
pub use loaded::Java_rexc_test_RustKit_loaded;
pub use reentrancy::{
    Java_rexc_test_RustKit_dropReentrant, Java_rexc_test_RustKit_installReentrant, Java_rexc_test_RustKit_reentrant,
    Java_rexc_test_RustKit_reentrantLog,
};
pub use sync_calls::Java_rexc_test_RustKit_sync;
pub use threads::Java_rexc_test_RustKit_threads;
pub use values::Java_rexc_test_RustKit_values;

use jni::{env_fn, get_string, host, new_string, JNIEnv, JString};
