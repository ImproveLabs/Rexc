//! The rexc-js-tests fixture, compiled unchanged and answered through Rexc's values host.
#[path = "../../rexc-js-tests/src/bench.rs"]
mod bench;
#[path = "../../rexc-codegen/tests/fixtures/crates/rexc-lifetimes-fixture/src/rexc.rs"]
mod downloads;
#[path = "../../rexc-js-tests/src/lifetimes.rs"]
mod lifetimes;
#[path = "../../rexc-js-tests/src/rexc.rs"]
mod rexc;
#[path = "../../rexc-js-tests/src/round_trips.rs"]
mod round_trips;
#[path = "../../rexc-js-tests/src/throughput.rs"]
mod throughput;

mod exports;
