//! Platform objects on Apple platforms: one retain of the object an Expo `SharedRef<RefType>` carries, its `ref`
//! (DESIGN.md, "Platform objects").
//!
//! ```ignore
//! let layer: rexc::SharedRef = module.output()?;             // `@Rexc func output() -> SharedRef<CAMetalLayer>`
//! let pointer = layer.as_ptr();                              // the `CAMetalLayer *`, valid while `layer` lives
//! module.attach(Some(&layer))?;                              // `@Rexc func attach(_ target: SharedRef<CAMetalLayer>?)`
//! ```
//!
//! The pointer crosses in the call's buffer as an `i64`. Arguments and payloads are lent, results are given: a
//! member's argument is lent by Rust for the call ([`lend`]), a member's result is given to Rust, which adopts it
//! ([`Module::call_shared_ref`](super::Module::call_shared_ref)); a closure's argument or an event's payload is lent by
//! Swift (decoding takes Rust's own retain), a closure's result is given by Rust (encoding gives a retain).

use std::ffi::c_void;

use crate::codec::{Decode, Encode, Reader, Writer};
use crate::{Error, Result};

#[link(name = "objc")]
extern "C" {
    fn objc_retain(object: *mut c_void) -> *mut c_void;
    fn objc_release(object: *mut c_void);
}

/// A reference to a platform object: an Objective-C object or a toll-free bridged Core Foundation one. It owns one
/// retain, so the object stays alive while it lives. `Clone` retains, `Drop` releases.
pub struct SharedRef {
    raw: *mut c_void,
}

// SAFETY: retain and release are thread-safe; what the object allows on which thread is the caller's to respect, as
// with the Android backend's global reference.
unsafe impl Send for SharedRef {}
unsafe impl Sync for SharedRef {}

impl SharedRef {
    /// Retains `object`. `ERR_REXC_NULL` for null.
    ///
    /// # Safety
    /// `object` is null or a live Objective-C (or toll-free bridged) object.
    pub unsafe fn from_raw(object: *mut c_void) -> Result<SharedRef> {
        if object.is_null() {
            return Err(null());
        }
        Ok(SharedRef { raw: objc_retain(object) })
    }

    /// Adopts a +1 reference (`Unmanaged.passRetained`, a `Create`/`Copy` function's result) without retaining.
    ///
    /// # Safety
    /// `object` is null or a live object whose one retain the caller gives up.
    pub unsafe fn from_retained(object: *mut c_void) -> Result<SharedRef> {
        if object.is_null() {
            return Err(null());
        }
        Ok(SharedRef { raw: object })
    }

    /// The object pointer (`id`), valid while `self` lives. Don't release it.
    pub fn as_ptr(&self) -> *mut c_void {
        self.raw
    }

    /// Gives up the retain without releasing it: the caller releases it.
    pub fn into_raw(self) -> *mut c_void {
        let raw = self.raw;
        std::mem::forget(self);
        raw
    }
}

fn null() -> Error {
    Error::new("ERR_REXC_NULL", "a SharedRef needs an object, not null")
}

impl Clone for SharedRef {
    #[inline]
    fn clone(&self) -> Self {
        SharedRef { raw: unsafe { objc_retain(self.raw) } }
    }
}

impl Drop for SharedRef {
    #[inline]
    fn drop(&mut self) {
        unsafe { objc_release(self.raw) }
    }
}

impl std::fmt::Debug for SharedRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SharedRef({:p})", self.raw)
    }
}

/// Given (a closure's result): a +1 pointer that the receiver adopts (`takeRetainedValue`).
impl Encode for SharedRef {
    fn encode(&self, out: &mut Writer) {
        let given = unsafe { objc_retain(self.raw) };
        out.put_i64(given as i64);
    }
}

/// Lent (a closure's argument, an event's payload): a +0 pointer valid for the call, of which this takes a retain.
impl Decode for SharedRef {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let pointer = input.i64()? as usize as *mut c_void;
        if pointer.is_null() {
            return Err(Error::decode("a SharedRef pointer was null"));
        }
        Ok(SharedRef { raw: unsafe { objc_retain(pointer) } })
    }
}

/// What a member's platform-object argument takes: a [`SharedRef`], or `None` for an optional parameter.
pub trait SharedRefArg: Copy {
    /// The object, or null.
    fn raw_object(self) -> *mut c_void;
    /// Whether the parameter is optional, so a presence byte goes first.
    fn optional(self) -> bool;
    /// A retain of the object, which keeps it alive past the call (`None` for `None`).
    fn kept(self) -> Option<SharedRef>;
}

impl SharedRefArg for &SharedRef {
    fn raw_object(self) -> *mut c_void {
        self.raw
    }
    fn optional(self) -> bool {
        false
    }
    fn kept(self) -> Option<SharedRef> {
        Some(self.clone())
    }
}

impl SharedRefArg for Option<&SharedRef> {
    fn raw_object(self) -> *mut c_void {
        self.map_or(std::ptr::null_mut(), |r| r.raw)
    }
    fn optional(self) -> bool {
        true
    }
    fn kept(self) -> Option<SharedRef> {
        self.cloned()
    }
}

/// Writes a member's argument, lent: the bare pointer (+0), after a presence byte when the parameter is optional. The
/// caller keeps `value` alive until the member has decoded it, which a call does by borrowing it for the call; Swift
/// takes its own retain.
pub fn lend(value: impl SharedRefArg, out: &mut Writer) {
    let raw = value.raw_object();
    if value.optional() {
        out.put_u8(!raw.is_null() as u8);
        if raw.is_null() {
            return;
        }
    }
    out.put_i64(raw as i64);
}

/// A member's result, given: a +1 pointer that Rust adopts.
pub(crate) struct Given(pub SharedRef);

impl Decode for Given {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let pointer = input.i64()? as usize as *mut c_void;
        if pointer.is_null() {
            return Err(Error::decode("a SharedRef pointer was null"));
        }
        Ok(Given(SharedRef { raw: pointer }))
    }
}

/// An optional member's result, given: a presence byte, then a +1 pointer that Rust adopts.
pub(crate) struct GivenOptional(pub Option<SharedRef>);

impl Decode for GivenOptional {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        if !input.bool()? {
            return Ok(GivenOptional(None));
        }
        Ok(GivenOptional(Some(Given::decode(input)?.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(allocator: *const c_void, text: *const i8, encoding: u32) -> *mut c_void;
        fn CFGetRetainCount(object: *const c_void) -> isize;
        fn CFRelease(object: *const c_void);
    }

    const UTF8: u32 = 0x0800_0100;

    #[test]
    fn a_shared_ref_owns_one_retain_and_round_trips_through_the_buffer() {
        // A heap CFString (not a constant one, whose retain count is pinned).
        let object = unsafe { CFStringCreateWithCString(std::ptr::null(), c"a platform object 123".as_ptr(), UTF8) };
        let count = || unsafe { CFGetRetainCount(object) };
        assert_eq!(count(), 1);

        let first = unsafe { SharedRef::from_raw(object) }.unwrap();
        assert_eq!(count(), 2);
        let second = first.clone();
        assert_eq!(count(), 3);
        drop(second);
        assert_eq!(count(), 2);

        // Encoded: one more retain, given to the reader; decoded from a lent pointer: one of its own.
        let mut writer = Writer::new();
        first.encode(&mut writer);
        assert_eq!(count(), 3);
        let bytes = writer.into_bytes();
        let decoded = SharedRef::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(decoded.as_ptr(), object);
        assert_eq!(count(), 4);
        drop(decoded);
        unsafe { objc_release(object) }; // the given retain, as the reader would
        drop(first);
        assert_eq!(count(), 1);

        assert!(unsafe { SharedRef::from_raw(std::ptr::null_mut()) }.is_err());
        unsafe { CFRelease(object) };
    }

    #[test]
    fn a_member_argument_is_lent_and_a_member_result_is_adopted() {
        let object = unsafe { CFStringCreateWithCString(std::ptr::null(), c"another platform object".as_ptr(), UTF8) };
        let count = || unsafe { CFGetRetainCount(object) };
        let held = unsafe { SharedRef::from_retained(object) }.unwrap();
        assert_eq!(count(), 1);

        // Lent: the bare pointer, no retain; an optional one after a presence byte.
        let mut writer = Writer::new();
        lend(&held, &mut writer);
        lend(Some(&held), &mut writer);
        lend(None::<&SharedRef>, &mut writer);
        assert_eq!(count(), 1);
        let bytes = writer.into_bytes();
        let mut reader = Reader::new(&bytes);
        assert_eq!(reader.i64().unwrap() as usize as *mut c_void, object);
        assert!(reader.bool().unwrap());
        assert_eq!(reader.i64().unwrap() as usize as *mut c_void, object);
        assert!(!reader.bool().unwrap());
        assert_eq!(reader.remaining(), 0);

        // Given: the result's +1 is adopted, not retained again.
        let given = unsafe { objc_retain(object) };
        assert_eq!(count(), 2);
        let mut writer = Writer::new();
        writer.put_u8(1);
        writer.put_i64(given as i64);
        let bytes = writer.into_bytes();
        let adopted = crate::codec::decode_all::<GivenOptional>(&bytes).unwrap().0.unwrap();
        assert_eq!((adopted.as_ptr(), count()), (object, 2));
        drop(adopted);
        assert_eq!(count(), 1);
        assert!(crate::codec::decode_all::<GivenOptional>(&[0]).unwrap().0.is_none());
        drop(held);
    }
}
