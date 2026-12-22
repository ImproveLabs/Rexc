//! Expo registers every `@RexcModule` of the package, from the provider its autolinking scanner generates. Runs only against the Expo build (`--cfg rexc_expo`).
#![cfg(rexc_expo)]
use std::ffi::{c_char, c_void, CStr};

extern "C" {
    fn rexc_check_expo_start() -> *mut c_void;
    fn rexc_check_expo_stop(host: *mut c_void);
    fn rexc_check_expo_modules(host: *mut c_void) -> *mut c_char;
    fn rexc_check_free(pointer: *mut c_char);
}

#[test]
fn expo_registers_every_rexc_module_of_the_package() {
    let host = unsafe { rexc_check_expo_start() };
    let pointer = unsafe { rexc_check_expo_modules(host) };
    let names = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned();
    unsafe { rexc_check_free(pointer) };
    // The modules declared in `rexc-apple-fixture`, `rexc-counter` and `rexc-apple-fixture-expo`, by name.
    let expected = "Adder,BuildInfo,Callbacks,Clipboard,Counter,Handles,Inventory,Leaks,MainThread,RexcBuffers,Shapes";
    assert_eq!(names, expected);
    // Expo's registry asked Rexc for the instances; Rust gets the same ones.
    rexc_apple_fixture::Clipboard::try_get().unwrap();
    rexc_apple_fixture_expo::Counter::try_get().unwrap();
    unsafe { rexc_check_expo_stop(host) };
}
