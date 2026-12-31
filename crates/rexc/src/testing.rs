//! Serves what `#[rexc::test_export]` opens to the test in TypeScript that started this test program (REXC.md, "Tests in
//! TypeScript"). Requests and answers are lines of JSON, over the socket that `REXC_TEST_SOCKET` names.

use crate::commands::Value;
use std::future::Future;
use std::pin::Pin;

pub use inventory::submit;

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

/// Answers the calls of one test, in their order and on this thread, until it ends. A panic ends the program, as it ends a
/// test in Rust.
///
/// # Panics
/// When no test in TypeScript started this program: `cargo test -- --ignored` must not pass without one.
#[cfg(unix)]
pub fn serve(module: &str) {
    use std::io::{BufRead, BufReader, Write};

    let mut answers = connect();
    let requests = BufReader::new(answers.try_clone().expect("a second handle"));
    for request in requests.lines() {
        let Ok(request) = request else { return };
        let mut request: Value = serde_json::from_str(&request).expect("a request is JSON");
        let arguments = request["arguments"].take();
        let answer = match call(module, request["command"].as_str().expect("a command"), arguments) {
            Ok(answer) => serde_json::json!({ "answer": answer }),
            Err(error) => serde_json::json!({ "error": error }),
        };
        // The test may have ended without waiting for this.
        if writeln!(answers, "{answer}").is_err() {
            return;
        }
    }
}

/// Connects to the test. On Android it is at the other end of adb, whose sockets there are names (`@name`) and no files.
#[cfg(unix)]
fn connect() -> std::os::unix::net::UnixStream {
    use std::os::unix::net::UnixStream;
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
pub fn serve(_module: &str) {
    panic!("a test in TypeScript can call Rust only on macOS, Linux and Android");
}
