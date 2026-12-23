use std::cell::Cell;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::mem::MaybeUninit;
use std::sync::{Arc, Mutex};

use super::async_call::{complete, release, AsyncCall, Pending, Shared, State};
use super::sys;
use super::sys::{rexc_api, rexc_bytes, rexc_jvalue, rexc_result};
use super::{ClosureArg, Function, RexcBuffer, SharedRef, SharedRefArg};
use crate::codec::{Decode, Encode, Reader, Writer};
use crate::{Error, Result};

thread_local! {
    /// Synchronous calls finished on this thread, for telling a stale [`Outcome`] apart.
    static CALLS: Cell<u64> = const { Cell::new(0) };
}

const MAX_SLOTS: usize = 11;

/// One call being assembled: JNI slots in declared order, buffered arguments on this thread's
/// buffer, then the payload length - the trampoline's calling convention.
pub struct Call<'f> {
    function: &'f Function,
    // Only the first `count` are written and read: left uninitialised, so a call does not zero them.
    slots: [MaybeUninit<rexc_jvalue>; MAX_SLOTS],
    count: usize,
    writer: Option<Writer>,
    /// Byte-array arguments by slot (`B`); a bit per slot that holds one.
    bytes: [MaybeUninit<rexc_bytes>; MAX_SLOTS],
    byte_slots: u32,
}

impl<'f> Call<'f> {
    #[inline]
    pub fn new(function: &'f Function) -> Self {
        Call {
            function,
            slots: [const { MaybeUninit::uninit() }; MAX_SLOTS],
            count: 0,
            writer: None,
            bytes: [const { MaybeUninit::uninit() }; MAX_SLOTS],
            byte_slots: 0,
        }
    }

    #[inline]
    fn slot(mut self, value: rexc_jvalue) -> Self {
        self.slots[self.count] = MaybeUninit::new(value);
        self.count += 1;
        self
    }

    #[inline]
    pub fn bool(self, value: bool) -> Self {
        self.slot(rexc_jvalue { z: value as u8 })
    }
    #[inline]
    pub fn int(self, value: i32) -> Self {
        self.slot(rexc_jvalue { i: value })
    }
    #[inline]
    pub fn long(self, value: i64) -> Self {
        self.slot(rexc_jvalue { j: value })
    }
    #[inline]
    pub fn float(self, value: f32) -> Self {
        self.slot(rexc_jvalue { f: value })
    }
    #[inline]
    pub fn double(self, value: f64) -> Self {
        self.slot(rexc_jvalue { d: value })
    }

    /// A function-typed argument (shape code `f`): Kotlin receives a lambda that calls `closure`.
    #[inline]
    pub fn closure<C: ClosureArg>(self, closure: &C) -> Self {
        self.slot(rexc_jvalue { l: closure.raw_closure() })
    }

    /// A `String` argument (shape code `S`): converted straight into a `jstring` slot in `librexc-core`
    /// without touching the binary buffer or allocating in Rust. `value` must outlive the call.
    #[inline]
    pub fn string(mut self, value: &str) -> Self {
        self.bytes[self.count] = MaybeUninit::new(rexc_bytes { data: value.as_ptr(), len: value.len() as i64 });
        self.byte_slots |= 1 << self.count;
        self.slot(rexc_jvalue { j: 0 })
    }

    /// A `String?` argument (shape code `S`): `Some(s)` passes a `jstring`, `None` passes null.
    #[inline]
    pub fn opt_string(mut self, value: Option<&str>) -> Self {
        match value {
            Some(s) => {
                self.bytes[self.count] = MaybeUninit::new(rexc_bytes { data: s.as_ptr(), len: s.len() as i64 });
                self.byte_slots |= 1 << self.count;
                self.slot(rexc_jvalue { j: 0 })
            }
            None => self.slot(rexc_jvalue { l: std::ptr::null_mut() }),
        }
    }

    /// A `ByteArray` argument (shape code `B`): copied once, into a Kotlin byte[], when the call is made.
    /// It does not use the binary buffer, so it has no 256 KiB limit. `value` must outlive the call.
    #[inline]
    pub fn bytes(mut self, value: &[u8]) -> Self {
        self.bytes[self.count] = MaybeUninit::new(rexc_bytes { data: value.as_ptr(), len: value.len() as i64 });
        self.byte_slots |= 1 << self.count;
        self.slot(rexc_jvalue { j: 0 })
    }

    /// A `ByteArray?` argument (shape code `B`): `Some(bytes)` passes a byte[], `None` passes null.
    #[inline]
    pub fn opt_bytes(self, value: Option<&[u8]>) -> Self {
        match value {
            Some(bytes) => self.bytes(bytes),
            None => self.slot(rexc_jvalue { l: std::ptr::null_mut() }),
        }
    }

    /// A primitive-array argument other than bytes (shape codes `N G R U O`: `IntArray`, `LongArray`,
    /// `FloatArray`, `DoubleArray`, `BooleanArray`): copied once, into the JVM
    /// array, when the call is made; no 256 KiB limit. `value` must outlive the call.
    #[inline]
    pub fn array<T: ArrayElement>(mut self, value: &[T]) -> Self {
        self.bytes[self.count] =
            MaybeUninit::new(rexc_bytes { data: value.as_ptr() as *const u8, len: value.len() as i64 });
        self.byte_slots |= 1 << self.count;
        self.slot(rexc_jvalue { j: 0 })
    }

    /// A Rexc buffer argument (shape code `X`): Kotlin receives the same `RexcBuffer` object, so the same
    /// memory; nothing is copied. `buffer` must outlive the call. A closed buffer fails the call with
    /// `ERR_REXC_BUFFER_CLOSED`.
    #[inline]
    pub fn buffer(self, buffer: &RexcBuffer) -> Self {
        self.slot(rexc_jvalue { l: buffer.as_raw() })
    }

    /// A platform-object argument (shape code `P`): a [`SharedRef`], or an `Option<&SharedRef>` for a nullable
    /// parameter. Kotlin receives a `RexcSharedRef` carrying the same object. `value` must outlive the call.
    #[inline]
    pub fn shared_ref(self, value: impl SharedRefArg) -> Self {
        self.slot(rexc_jvalue { l: value.raw_object() })
    }

    /// A buffered argument, encoded now on this thread's buffer.
    #[inline]
    pub fn arg<T: Encode + ?Sized>(mut self, value: &T) -> Self {
        let api = self.function.api;
        let writer = self.writer.get_or_insert_with(|| {
            let mut capacity = 0usize;
            let ptr = unsafe { (api.buffer)(&mut capacity) };
            unsafe { Writer::spilling(ptr, capacity) }
        });
        value.encode(writer);
        self
    }

    fn finish(&mut self) -> Result<()> {
        let mut bits = self.byte_slots;
        while bits != 0 {
            let index = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            // Points into this Call, which stays put until the call returns.
            self.slots[index] = MaybeUninit::new(rexc_jvalue { l: self.bytes[index].as_ptr() as *mut c_void });
        }
        if let Some(writer) = &self.writer {
            let length = match writer.spilled() {
                // Over the buffer: Expo's overflow route. The core decodes the arguments into the
                // trampoline's overflow slots now, and -1 tells the trampoline to read them there.
                Some(spill) => {
                    let api = self.function.api;
                    let mut error = std::ptr::null_mut();
                    let status = unsafe {
                        (api.overflow_arguments)(self.function.raw, spill.as_ptr(), spill.len() as i64, &mut error)
                    };
                    if status != 0 {
                        return Err(self.function.failure(error));
                    }
                    -1
                }
                None => writer.position() as i32,
            };
            self.slots[self.count] = MaybeUninit::new(rexc_jvalue { i: length });
            self.count += 1;
        }
        Ok(())
    }

    /// Calls the member synchronously, on this thread.
    #[inline]
    pub fn invoke(mut self) -> Result<Outcome> {
        self.finish()?;
        let api = self.function.api;
        let mut result = rexc_result { value: rexc_jvalue { j: 0 }, data: std::ptr::null(), len: 0, is_null: 0 };
        let mut error = std::ptr::null_mut();
        let status = unsafe {
            (api.call)(self.function.raw, self.slots.as_ptr() as *const rexc_jvalue, &mut result, &mut error)
        };
        if status != 0 {
            return Err(self.function.failure(error));
        }
        let generation = if self.function.borrows_scratch {
            CALLS.with(|calls| {
                let next = calls.get().wrapping_add(1);
                calls.set(next);
                next
            })
        } else {
            0
        };
        let owns_buffer = self.function.buffer_result && result.is_null == 0;
        let owns_ref = self.function.ref_result && result.is_null == 0;
        let large = self.function.borrows_scratch && result.len > sys::REXC_RESULT_KEPT;
        Ok(Outcome { result, generation, api, owns_buffer, owns_ref, large })
    }

    /// Starts an async (`suspend`) member now. Dropping the returned future cancels the Kotlin coroutine; a call that
    /// failed to start fails when awaited.
    pub fn start<T: Decode + Send + 'static>(self) -> AsyncCall<T> {
        AsyncCall { state: Some(self.start_pending()), local: None, ready: None }
    }

    fn start_pending<T: Decode + Send + 'static>(mut self) -> Result<Pending<T>> {
        self.finish()?;
        let api = self.function.api;
        let shared = Arc::new(Shared::<T> { state: Mutex::new(State { outcome: None, waker: None }) });
        let ctx = Arc::into_raw(shared.clone()) as *mut c_void;
        let mut error = std::ptr::null_mut();
        let id = unsafe {
            (api.call_async)(
                self.function.raw,
                self.slots.as_ptr() as *const rexc_jvalue,
                complete::<T>,
                release::<T>,
                ctx,
                &mut error,
            )
        };
        if id == 0 {
            unsafe { release::<T>(ctx) };
            return Err(self.function.failure(error));
        }
        Ok(Pending { api, id, shared, done: false, _result: PhantomData })
    }
}

/// An element type whose slices cross as a JVM primitive array, in the JVM's own layout.
pub trait ArrayElement: Copy + private::Sealed {}
impl ArrayElement for i32 {}
impl ArrayElement for i64 {}
impl ArrayElement for f32 {}
impl ArrayElement for f64 {}
/// A `jboolean`: Rust's `bool` is one byte holding 0 or 1.
impl ArrayElement for bool {}

mod private {
    pub trait Sealed {}
    impl Sealed for i32 {}
    impl Sealed for i64 {}
    impl Sealed for f32 {}
    impl Sealed for f64 {}
    impl Sealed for bool {}
}

/// What a synchronous call returned; read it as the member's result type.
pub struct Outcome {
    result: rexc_result,
    /// The thread's call count when this result arrived: buffered and String results point into
    /// per-thread memory the next call on the thread reuses.
    generation: u64,
    api: &'static rexc_api,
    /// Whether the result is a RexcBuffer reference not yet adopted by `buffer()`: dropping the Outcome
    /// then releases it, so an unread buffer result never leaks.
    owns_buffer: bool,
    /// Whether the result is a platform object's global reference not yet adopted by `shared_ref()`: dropping the
    /// Outcome then deletes it.
    owns_ref: bool,
    /// Whether the result points into per-thread memory too large for the thread to keep: dropping the Outcome, read
    /// or not, releases it.
    large: bool,
}

impl Drop for Outcome {
    fn drop(&mut self) {
        if self.owns_ref {
            unsafe { (self.api.ref_delete)(self.result.value.l) }
        }
        // Unless a later call on this thread took the memory over.
        if self.large && CALLS.with(|calls| calls.get()) == self.generation {
            unsafe { (self.api.result_release)() }
        }
        if self.owns_buffer {
            let raw = sys::rexc_buffer_ref {
                r#ref: unsafe { self.result.value.l },
                data: self.result.data as *mut u8,
                len: self.result.len,
            };
            drop(RexcBuffer::from_result(self.api, raw));
        }
    }
}

impl Outcome {
    #[inline]
    pub fn unit(self) {}
    #[inline]
    pub fn bool(self) -> bool {
        unsafe { self.result.value.z != 0 }
    }
    #[inline]
    pub fn int(self) -> i32 {
        unsafe { self.result.value.i }
    }
    #[inline]
    pub fn long(self) -> i64 {
        unsafe { self.result.value.j }
    }
    #[inline]
    pub fn float(self) -> f32 {
        unsafe { self.result.value.f }
    }
    #[inline]
    pub fn double(self) -> f64 {
        unsafe { self.result.value.d }
    }

    fn bytes(&self) -> Result<&[u8]> {
        if CALLS.with(|calls| calls.get()) != self.generation {
            return Err(Error::new(
                "ERR_REXC_STALE_RESULT",
                "another call on this thread reused the memory this result pointed into; read a result before making the next call",
            ));
        }
        Ok(if self.result.len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.result.data, self.result.len as usize) }
        })
    }

    /// A `String?` returned in a JNI slot.
    pub fn opt_string(self) -> Result<Option<String>> {
        if self.result.is_null != 0 {
            Ok(None)
        } else {
            Ok(Some(String::from_utf8_lossy(self.bytes()?).into_owned()))
        }
    }

    /// A `String` returned in a JNI slot.
    pub fn string(self) -> Result<String> {
        self.opt_string()?.ok_or_else(|| Error::new("ERR_REXC_NULL", "a non-null String result was null"))
    }

    /// A `ByteArray?` returned in its JNI slot.
    pub fn opt_byte_array(self) -> Result<Option<Vec<u8>>> {
        if self.result.is_null != 0 {
            Ok(None)
        } else {
            Ok(Some(self.bytes()?.to_vec()))
        }
    }

    /// A `ByteArray` returned in its JNI slot.
    pub fn byte_array(self) -> Result<Vec<u8>> {
        self.opt_byte_array()?.ok_or_else(|| Error::new("ERR_REXC_NULL", "a non-null ByteArray result was null"))
    }

    /// A `SharedRef<T>?` returned in its JNI slot (shape code `P`): the object it carries.
    pub fn opt_shared_ref(mut self) -> Option<SharedRef> {
        let owned = std::mem::replace(&mut self.owns_ref, false);
        (owned && self.result.is_null == 0).then(|| SharedRef::adopt(self.api, unsafe { self.result.value.l }))
    }

    /// A `SharedRef<T>` returned in its JNI slot (shape code `P`): the object it carries.
    pub fn shared_ref(self) -> Result<SharedRef> {
        self.opt_shared_ref().ok_or_else(|| Error::new("ERR_REXC_NULL", "a non-null SharedRef result was null"))
    }

    /// A `RexcBuffer` returned in its JNI slot (shape code `X`): an owning handle on the same memory.
    pub fn buffer(mut self) -> Result<RexcBuffer> {
        self.owns_buffer = false;
        if self.result.is_null != 0 {
            return Err(Error::new("ERR_REXC_NULL", "a non-null RexcBuffer result was null"));
        }
        let raw = sys::rexc_buffer_ref {
            r#ref: unsafe { self.result.value.l },
            data: self.result.data as *mut u8,
            len: self.result.len,
        };
        RexcBuffer::from_result(self.api, raw)
    }

    /// A buffered result.
    #[inline]
    pub fn decode<T: Decode>(self) -> Result<T> {
        T::decode(&mut Reader::new(self.bytes()?))
    }
}
