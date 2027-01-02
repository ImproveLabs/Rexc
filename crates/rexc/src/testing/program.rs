//! The program that serves one test: under Rust's harness, or with a `main` of its own (`harness = false`).

use std::io::Write;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a test can start: a `#[test]` of a program with Rust's harness, and the same by its path in one without.
pub struct Entry {
    /// With the crate.
    pub path: &'static str,
    pub run: fn(),
}

inventory::collect!(Entry);

/// A thread beside the main one has panicked.
static FAILED_BESIDE: AtomicBool = AtomicBool::new(false);
/// The test wants such panics.
static EXPECTED: AtomicBool = AtomicBool::new(false);

/// A path without the crate, as Rust's harness has it.
fn own(path: &str) -> &str {
    path.split_once("::").map_or(path, |(_, own)| own)
}

/// Says that threads of this test panic on purpose, which [`main()`] otherwise fails the test for.
pub fn expect_panics() {
    EXPECTED.store(true, Ordering::Relaxed);
}

/// Runs the entry `path`, which has the crate. The `#[test]` that a mark writes does this.
///
/// # Panics
/// When there is none.
pub fn run(path: &str) {
    let entry = inventory::iter::<Entry>.into_iter().find(|it| it.path == path);
    (entry.unwrap_or_else(|| panic!("nothing serves {path}")).run)();
}

/// The `main` of a crate's tests with `harness = false`: `#[cfg(test)] fn main() -> std::process::ExitCode { rexc::testing::main() }`.
/// The entry that the test names then runs on the main thread, and nothing else prints. It takes the options that Rust's harness
/// takes, `--list` too, so that whoever starts it needn't know which of the two it is.
///
/// A panic of another thread fails the test once it ends, unless it called [`expect_panics()`].
pub fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let mut paths: Vec<_> = inventory::iter::<Entry>.into_iter().map(|it| it.path).collect();
    paths.sort_unstable();
    if arguments.iter().any(|it| it == "--list") {
        let mut out = std::io::stdout().lock();
        for path in paths {
            // Whoever reads this may have enough of it.
            let _ = writeln!(out, "{}: test", own(path));
        }
        return ExitCode::SUCCESS;
    }
    let wanted: Vec<_> = arguments.iter().filter(|it| !it.starts_with("--")).collect();
    let found = match wanted[..] {
        [wanted] => paths.into_iter().find(|path| own(path) == wanted),
        _ => None,
    };
    let Some(path) = found else {
        eprintln!("this program serves no {wanted:?}. `--list` names what it does, and a test in TypeScript starts it");
        return ExitCode::from(101);
    };
    let main = std::thread::current().id();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        if std::thread::current().id() != main {
            FAILED_BESIDE.store(true, Ordering::Relaxed);
        }
        before(panic);
    }));
    run(path);
    if FAILED_BESIDE.load(Ordering::Relaxed) && !EXPECTED.load(Ordering::Relaxed) {
        eprintln!("a thread of this test panicked. If it is meant to, call `rexc::testing::expect_panics()`");
        return ExitCode::from(101);
    }
    ExitCode::SUCCESS
}
