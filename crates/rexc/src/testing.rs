//! Serves what `#[rexc::test_export]` and `#[rexc::commands(test)]` open to the test in TypeScript that started this test
//! program (REXC.md, "Tests in TypeScript"). Requests and answers are lines of JSON, over the descriptor that `REXC_TEST_FD` has the
//! number of, or from a device over the socket that `REXC_TEST_SOCKET` names. In WebAssembly, which has no sockets, the page's JavaScript passes the same lines to an exported function.

use crate::commands::Value;
use std::future::Future;
use std::pin::Pin;

pub use inventory::submit;

#[cfg(target_arch = "wasm32")]
mod page;
#[cfg(target_arch = "wasm32")]
pub use page::{expect_panics, main, Served};
#[cfg(not(target_arch = "wasm32"))]
mod program;
#[cfg(not(target_arch = "wasm32"))]
pub use program::{expect_panics, main, run, Entry};

pub type Answer = Pin<Box<dyn Future<Output = Result<Value, Value>>>>;

/// An exported function.
pub struct Export {
    pub module: &'static str,
    pub name: &'static str,
    pub call: fn(Value) -> Answer,
}

inventory::collect!(Export);

/// Runs the function that `module` exports as `name`.
pub fn call(module: &str, name: &str, arguments: Value) -> Result<Value, Value> {
    let mut exports = inventory::iter::<Export>.into_iter();
    match exports.find(|export| export.module == module && export.name == name) {
        Some(export) => crate::block_on((export.call)(arguments)),
        None => Err(crate::commands::unknown(module, name)),
    }
}

/// The command that a line of the test asks for, and its arguments.
#[cfg(any(unix, target_arch = "wasm32"))]
fn read(request: &str) -> (String, Value) {
    let mut request: Value = serde_json::from_str(request).expect("a request is JSON");
    let command = request["command"].as_str().expect("a command").to_owned();
    (command, request["arguments"].take())
}

/// The line that the test gets for a command that ended with `result`.
#[cfg(any(unix, target_arch = "wasm32"))]
fn line(result: Result<Value, Value>) -> String {
    match result {
        Ok(answer) => serde_json::json!({ "answer": answer }),
        Err(error) => serde_json::json!({ "error": error }),
    }
    .to_string()
}

/// Answers the calls of one test with the functions that `module` exports: [`serve_with()`].
pub fn serve(module: &str) {
    serve_with(|command, arguments| call(module, command, arguments));
}

/// Answers the calls of one test with `call`, in their order and on this thread, until the test ends. Then it returns, and the test
/// waits for the program to end well: a panic while something is dropped fails it too. A panic ends the program, as it ends a test in Rust. `#[rexc::commands(test = ...)]` writes a `#[test]` that does this. Call it where more has to
/// happen around it: what has to live as long as the test, a loop that runs work of its own between the calls, or a test
/// with `harness = false`, whose `main` is on the main thread.
///
/// ```no_run
/// # struct Probe;
/// #[rexc::commands]
/// impl Probe {
///     fn count(&self) -> u32 { 1 }
/// }
///
/// fn main() {
///     let probe = Probe;
///     rexc::testing::serve_with(|command, arguments| rexc::block_on(probe.call(command, arguments)));
/// }
/// ```
///
/// # Panics
/// When no test in TypeScript started this program: `cargo test -- --ignored` must not pass without one.
#[cfg(unix)]
pub fn serve_with(mut call: impl FnMut(&str, Value) -> Result<Value, Value>) {
    use std::io::{BufRead, BufReader, Write};

    let mut answers = connect();
    // The test waits for this, so that what fails before it isn't taken for an answer.
    if writeln!(answers, "{{\"ready\":true}}").is_err() {
        return;
    }
    let requests = BufReader::new(answers.try_clone().expect("a second handle"));
    for request in requests.lines() {
        let Ok(request) = request else { return };
        let (command, arguments) = read(&request);
        let answer = line(call(&command, arguments));
        // The test may have ended without waiting for this.
        if writeln!(answers, "{answer}").is_err() {
            return;
        }
    }
}

/// Connects to the test, which has left a descriptor open for this, or listens at a socket. On Android it is at the other end of adb, whose sockets there are names (`@name`) and no files.
#[cfg(unix)]
fn connect() -> std::os::unix::net::UnixStream {
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    if let Some(number) = std::env::var_os("REXC_TEST_FD") {
        let number = number.to_str().and_then(|it| it.parse().ok()).expect("the number of a descriptor");
        // SAFETY: the test opened it for this alone, and a program serves one test.
        let inherited = UnixStream::from(unsafe { OwnedFd::from_raw_fd(number) });
        // Unlike the one that was inherited, a copy isn't passed on to the programs that this one starts.
        return inherited.try_clone().expect("a test in TypeScript starts this");
    }
    let socket = std::env::var_os("REXC_TEST_SOCKET").expect("only a test in TypeScript starts this");
    #[cfg(target_os = "android")]
    if let Some(name) = socket.to_str().and_then(|it| it.strip_prefix('@')) {
        use std::os::{android::net::SocketAddrExt, unix::net::SocketAddr};
        let address = SocketAddr::from_abstract_name(name).expect("a short name");
        return UnixStream::connect_addr(&address).expect("adb listens");
    }
    UnixStream::connect(socket).expect("the test listens")
}

#[cfg(not(unix))]
pub fn serve_with(_call: impl FnMut(&str, Value) -> Result<Value, Value>) {
    panic!("a test in TypeScript can call Rust only on macOS, Linux, Android and, with `page`, in WebAssembly");
}
