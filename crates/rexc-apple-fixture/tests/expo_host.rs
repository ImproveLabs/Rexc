//! JavaScript (Expo's module lifecycle, played against the stand-in core) and Rust on one shared
//! instance in one process. Runs only against the Expo build of the fixture: `node
//! rexc-apple/scripts/check-expo.mjs` builds it and runs this test with `--cfg rexc_expo`.
#![cfg(rexc_expo)]
use rexc_apple_fixture::Clipboard;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::{Arc, Mutex};

extern "C" {
    fn rexc_check_expo_start() -> *mut c_void;
    fn rexc_check_expo_stop(host: *mut c_void);
    fn rexc_check_expo_call(host: *mut c_void, function: *const c_char, argument: *const c_char) -> *mut c_char;
    fn rexc_check_expo_listen(host: *mut c_void, event: *const c_char, listening: bool);
    fn rexc_check_expo_events(host: *mut c_void) -> *mut c_char;
    fn rexc_check_expo_creations() -> isize;
    fn rexc_check_expo_same_buffer_twice(host: *mut c_void) -> *mut c_char;
    fn rexc_check_free(pointer: *mut c_char);
}

struct Host(*mut c_void);

impl Host {
    fn start() -> Host {
        Host(unsafe { rexc_check_expo_start() })
    }
    fn take(pointer: *mut c_char) -> String {
        let text = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned();
        unsafe { rexc_check_free(pointer) };
        text
    }
    fn call(&self, function: &str, argument: Option<&str>) -> String {
        let function = CString::new(function).unwrap();
        let argument = argument.map(|a| CString::new(a).unwrap());
        let pointer = argument.as_ref().map_or(std::ptr::null(), |a| a.as_ptr());
        Host::take(unsafe { rexc_check_expo_call(self.0, function.as_ptr(), pointer) })
    }
    fn listen(&self, event: &str, listening: bool) {
        let event = CString::new(event).unwrap();
        unsafe { rexc_check_expo_listen(self.0, event.as_ptr(), listening) }
    }
    fn events(&self) -> Vec<String> {
        Host::take(unsafe { rexc_check_expo_events(self.0) }).lines().map(str::to_string).collect()
    }
    fn stop(self) {
        unsafe { rexc_check_expo_stop(self.0) }
    }
}

#[test]
fn javascript_and_rust_share_one_instance_across_reloads() {
    // Rust creates the instance before any JavaScript runtime exists, and subscribes.
    let clipboard = Clipboard::get();
    clipboard.write("from Rust").unwrap();
    assert_eq!(unsafe { rexc_check_expo_creations() }, 1);
    let received = Arc::new(Mutex::new(Vec::new()));
    let sink = received.clone();
    let subscription = clipboard.on_changed(move |change| sink.lock().unwrap().push(change.unwrap().text)).unwrap();
    assert_eq!(clipboard.hooks().unwrap(), ["start:changed"]);

    // The first runtime: Expo's registry gets the existing instance, which JavaScript calls.
    let first = Host::start();
    assert_eq!(unsafe { rexc_check_expo_creations() }, 1);
    assert_eq!(first.call("read", None), "'from Rust'");
    assert!(first.call("add", None).starts_with("threw "), "JavaScript checks the argument count");
    first.listen("changed", true);
    assert_eq!(first.call("write", Some("from JavaScript")), "undefined");
    assert_eq!(clipboard.read().unwrap().as_deref(), Some("from JavaScript"));
    assert_eq!(*received.lock().unwrap(), ["from JavaScript"]);
    assert!(first.events().iter().any(|e| e.starts_with("dispatch:changed:")), "{:?}", first.events());
    // A JavaScript-only (@JS) member runs on the same instance.
    assert_eq!(first.call("describe", Some("x")), "'a JavaScript value'");

    // Reload: the runtime goes away while JavaScript still listens. Its listener leaves with it, and
    // Rust's subscription keeps the event started.
    first.stop();
    assert_eq!(clipboard.hooks().unwrap(), ["start:changed"]);
    clipboard.write("between runtimes").unwrap();
    assert_eq!(*received.lock().unwrap(), ["from JavaScript", "between runtimes"]);

    // The second runtime binds the same instance, with its state.
    let second = Host::start();
    assert_eq!(unsafe { rexc_check_expo_creations() }, 1);
    assert_eq!(second.call("read", None), "'between runtimes'");
    second.listen("changed", true);
    drop(subscription);
    assert_eq!(clipboard.hooks().unwrap(), ["start:changed"]);
    second.call("write", Some("only JavaScript hears this"));
    assert_eq!(received.lock().unwrap().len(), 2);
    assert!(second.events().iter().any(|e| e.contains("only JavaScript hears this")), "{:?}", second.events());
    second.listen("changed", false);
    assert_eq!(clipboard.hooks().unwrap(), ["start:changed", "stop:changed"]);
    second.stop();

    // Rust goes on without JavaScript.
    clipboard.write("after JavaScript").unwrap();
    assert_eq!(clipboard.change_count().unwrap(), 5);

    // One module instance a process, so in turn with the above.
    a_buffer_given_to_javascript_twice_stays_known_until_both_are_collected();
}

/// Before the fix, the first ArrayBuffer to be collected took the block's entry with it, and the second was refused.
fn a_buffer_given_to_javascript_twice_stays_known_until_both_are_collected() {
    let host = Host::start();
    let outcome = Host::take(unsafe { rexc_check_expo_same_buffer_twice(host.0) });
    assert_eq!(outcome, "taken, 0 left");
    host.stop();
}
