//! A service call that finds no provider is reported once, by name, when the caller may be dropping an error it did not
//! expect: the service must have a provider, or nothing at all is installed. Each case runs in a process of its own,
//! because what is installed and what was reported last for the process.

use std::process::Command;

#[rexc::service]
pub trait Clock: Send + Sync {
    fn now(&self) -> u64;
}

#[rexc::service(optional)]
pub trait Telemetry: Send + Sync {
    fn count(&self) -> usize;
}

#[rexc::service]
pub trait Scene: Send + Sync {
    fn ready(&self) -> bool;
}

#[derive(Default)]
pub struct Room;

#[rexc::provide]
impl Scene for Room {
    fn ready(&self) -> bool {
        true
    }
}

/// Runs the ignored test `name` in its own process: the services it was told have no provider, in order.
fn reported(name: &str) -> Vec<String> {
    let run = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", name, "--nocapture", "--test-threads=1"])
        .output()
        .unwrap();
    let stderr = String::from_utf8(run.stderr).unwrap();
    assert!(run.status.success(), "{stderr}");
    assert!(String::from_utf8(run.stdout).unwrap().contains("1 passed"), "{name} did not run");
    stderr
        .lines()
        .filter_map(|line| line.strip_prefix("rexc: Rexc service `missing_service::"))
        .map(|rest| rest.split('`').next().unwrap().to_string())
        .collect()
}

/// With `mock`, services are fakes and nothing is reported.
fn unless_mocked(names: &[&str]) -> Vec<String> {
    names.iter().filter(|_| !cfg!(feature = "mock")).map(|name| name.to_string()).collect()
}

#[test]
fn with_nothing_installed_every_service_is_reported_once() {
    assert_eq!(reported("nothing_installed"), unless_mocked(&["Clock", "Telemetry"]));
}

#[test]
#[ignore = "run by with_nothing_installed_every_service_is_reported_once"]
fn nothing_installed() {
    for _ in 0..3 {
        assert!(rexc::try_service::<dyn Clock>().is_err());
        assert!(rexc::try_service::<dyn Telemetry>().is_err());
    }
}

#[test]
fn once_something_is_installed_only_a_required_service_is_reported() {
    assert_eq!(reported("something_installed"), unless_mocked(&["Clock"]));
}

#[test]
#[ignore = "run by once_something_is_installed_only_a_required_service_is_reported"]
fn something_installed() {
    assert!(rexc::services::install::<dyn Scene>(Box::leak(Box::<Room>::default())));
    assert!(rexc::try_service::<dyn Scene>().is_ok_and(|scene| scene.ready()));
    assert!(rexc::try_service::<dyn Telemetry>().is_err());
    assert!(rexc::try_service::<dyn Clock>().is_err());
    assert!(rexc::try_service::<dyn Clock>().is_err());
}

#[test]
fn service_panics_with_the_name_and_reports_nothing_besides() {
    assert_eq!(reported("panicking"), Vec::<String>::new());
}

#[test]
#[ignore = "run by service_panics_with_the_name_and_reports_nothing_besides"]
fn panicking() {
    let panic = std::panic::catch_unwind(|| rexc::service::<dyn Clock>().now()).expect_err("no provider panics");
    assert!(panic.downcast_ref::<String>().is_some_and(|message| message.contains("missing_service::Clock")));
}
