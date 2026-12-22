//! Rexc buffers on Android: memory Kotlin and Rust share without copying (DESIGN.md, "Buffers").
//!
//! A [`RexcBuffer`] is Rust's owning handle on a Kotlin `dev.improve.rexc.RexcBuffer`: a JNI global
//! reference, and the address and length of its memory, read once when Rust took hold of it. ART
//! frees the memory only when no Kotlin reference and no global reference is left, so while a
//! `RexcBuffer` (or a clone) lives the memory stays valid at the same address, whatever Kotlin does.
//!
//! Views come from [`rexc_buffer`]: `buffer.view::<Wrist>()` checks once that the buffer is open, large
//! enough, aligned and holds that layout (recorded in the Kotlin object, so a Kotlin view generated
//! from another layout fails there, or here, naming the field), then every field access is one atomic
//! load or store, with no call.

use std::ffi::{c_char, c_void, CStr, CString};

use rexc_buffer::{Recorded, Region};

use super::sys::{rexc_api, rexc_buffer_api, rexc_buffer_ref, REXC_BUFFER_API_VERSION};
use super::Host;
use crate::{Error, Result};

/// Rust's handle on a Kotlin `RexcBuffer`. `Clone` takes another global reference; `Drop` lets go of
/// one. Sendable and shareable: a global reference is valid on every thread.
pub struct RexcBuffer {
    /// Frees a layout text the table hands back (librexc-core's `string_free`).
    free_string: unsafe extern "C" fn(*mut c_char),
    buffers: &'static rexc_buffer_api,
    raw: rexc_buffer_ref,
}

// SAFETY: a JNI global reference may be used from any thread; the memory is only accessed atomically
// (rexc_buffer's region contract) or through its unsafe slice functions.
unsafe impl Send for RexcBuffer {}
unsafe impl Sync for RexcBuffer {}

pub(crate) fn buffers(api: &'static rexc_api) -> Result<&'static rexc_buffer_api> {
    let table = unsafe { &*(api.buffers)() };
    if table.version != REXC_BUFFER_API_VERSION || (table.size as usize) < std::mem::size_of::<rexc_buffer_api>() {
        return Err(Error::new(
            "ERR_REXC_ABI",
            format!(
                "librexc-core's buffer table is version {} ({} bytes), this crate's {REXC_BUFFER_API_VERSION}",
                table.version, table.size
            ),
        ));
    }
    Ok(table)
}

impl RexcBuffer {
    /// A new zeroed buffer of `len` bytes, allocated by Kotlin (`ByteBuffer.allocateDirect`), on the process's host
    /// (`rexc::android::init`). Under mocks, a block of Rust's own (64-aligned), with no host: a mock hands it out and
    /// takes it as the module would.
    pub fn allocate(len: usize) -> Result<RexcBuffer> {
        #[cfg(feature = "mock")]
        return Self::allocate_mock(len);
        #[cfg(not(feature = "mock"))]
        return Self::allocate_in(&super::host()?, len);
    }

    /// Under mocks, [`RexcBuffer::allocate`]: the host is not used.
    #[cfg(feature = "mock")]
    pub fn allocate_in(_host: &Host, len: usize) -> Result<RexcBuffer> {
        Self::allocate_mock(len)
    }

    #[cfg(feature = "mock")]
    fn allocate_mock(len: usize) -> Result<RexcBuffer> {
        let mut raw = rexc_buffer_ref { r#ref: std::ptr::null_mut(), data: std::ptr::null_mut(), len: 0 };
        if unsafe { (mock_table::TABLE.allocate)(len as i64, &mut raw, std::ptr::null_mut()) } != 0 {
            return Err(Error::new("ERR_REXC_OUT_OF_MEMORY", format!("no memory for a RexcBuffer of {len} bytes")));
        }
        Ok(RexcBuffer { free_string: mock_table::free_string, buffers: &mock_table::TABLE, raw })
    }

    /// How many references hold the block, this one included: under mocks, where Rust owns every reference.
    #[cfg(feature = "mock")]
    pub fn holders(&self) -> u32 {
        unsafe { crate::mock_blocks::rexc_buffer_holders(self.raw.r#ref) }
    }

    /// How many blocks are alive in the process: under mocks, to check that a test freed what it allocated.
    #[cfg(feature = "mock")]
    pub fn live_blocks() -> i64 {
        unsafe { crate::mock_blocks::rexc_buffer_live_blocks() }
    }

    #[cfg(not(feature = "mock"))]
    pub fn allocate_in(host: &Host, len: usize) -> Result<RexcBuffer> {
        let buffers = buffers(host.api)?;
        let mut raw = rexc_buffer_ref { r#ref: std::ptr::null_mut(), data: std::ptr::null_mut(), len: 0 };
        let mut error = std::ptr::null_mut();
        if unsafe { (buffers.allocate)(len as i64, &mut raw, &mut error) } != 0 {
            return Err(unsafe { Error::take(host.api, error) });
        }
        Ok(RexcBuffer { free_string: host.api.string_free, buffers, raw })
    }

    /// Takes hold of a `RexcBuffer` object Kotlin handed to a JNI function (a local or global
    /// reference): fails when it is closed.
    ///
    /// # Safety
    /// `object` is a live JNI reference to a `dev.improve.rexc.RexcBuffer`, valid on this thread.
    pub unsafe fn adopt(host: &Host, object: *mut c_void) -> Result<RexcBuffer> {
        let buffers = buffers(host.api)?;
        let mut raw = rexc_buffer_ref { r#ref: std::ptr::null_mut(), data: std::ptr::null_mut(), len: 0 };
        let mut error = std::ptr::null_mut();
        if (buffers.adopt)(object, &mut raw, &mut error) != 0 {
            return Err(Error::take(host.api, error));
        }
        Ok(RexcBuffer { free_string: host.api.string_free, buffers, raw })
    }

    /// Wraps the owning reference a call result carried (shape code `X`).
    pub(crate) fn from_result(api: &'static rexc_api, raw: rexc_buffer_ref) -> Result<RexcBuffer> {
        let buffers = buffers(api);
        match buffers {
            Ok(buffers) => Ok(RexcBuffer { free_string: api.string_free, buffers, raw }),
            Err(error) => {
                unsafe { (api.ref_delete)(raw.r#ref) }; // The reference is the result's, and nobody takes it over.
                Err(error)
            }
        }
    }

    /// The JNI global reference, for a call slot (`X`): valid while `self` lives.
    #[inline]
    pub fn as_raw(&self) -> *mut c_void {
        self.raw.r#ref
    }

    /// Retires the buffer for every side: no new view, no hand-over. Views already made keep working;
    /// the memory stays until the last holder lets go.
    pub fn close(&self) {
        unsafe { (self.buffers.close)(self.raw.r#ref) }
    }

    pub fn is_closed(&self) -> bool {
        unsafe { (self.buffers.is_closed)(self.raw.r#ref) != 0 }
    }
}

/// In the binary buffer (inside a list or a record argument, a closure's result): this handle's own reference, lent.
/// Kotlin reads a `RexcBuffer` only from a JNI slot (shape code `X`) and refuses one here ("No typed decoding"), so it
/// would never adopt a reference made for it.
impl crate::Encode for RexcBuffer {
    fn encode(&self, out: &mut crate::Writer) {
        out.put_i64(self.raw.r#ref as i64);
    }
}

/// From the binary buffer (an async member's result): a handle Kotlin lent until the call completes, of which this
/// takes a reference of its own. Fails for a closed buffer, as a hand-over does.
impl crate::Decode for RexcBuffer {
    fn decode(input: &mut crate::Reader<'_>) -> Result<Self> {
        let handle = input.i64()? as usize as *mut c_void;
        if handle.is_null() {
            return Err(Error::decode("a RexcBuffer handle was null"));
        }
        let api = super::api()?;
        let buffers = buffers(api)?;
        let mut raw = rexc_buffer_ref { r#ref: std::ptr::null_mut(), data: std::ptr::null_mut(), len: 0 };
        let mut error = std::ptr::null_mut();
        if unsafe { (buffers.adopt)(handle, &mut raw, &mut error) } != 0 {
            return Err(unsafe { Error::take(api, error) });
        }
        Ok(RexcBuffer { free_string: api.string_free, buffers, raw })
    }
}

impl Clone for RexcBuffer {
    fn clone(&self) -> Self {
        let r#ref = unsafe { (self.buffers.retain)(self.raw.r#ref) };
        RexcBuffer { free_string: self.free_string, buffers: self.buffers, raw: rexc_buffer_ref { r#ref, ..self.raw } }
    }
}

impl Drop for RexcBuffer {
    fn drop(&mut self) {
        unsafe { (self.buffers.release)(self.raw.r#ref) }
    }
}

impl std::fmt::Debug for RexcBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RexcBuffer({} bytes at {:p})", self.raw.len, self.raw.data)
    }
}

// SAFETY: the memory is a direct ByteBuffer's: it never moves, and the global reference keeps it alive
// while `self` lives; RexcBuffers.cpp refuses memory that is not 8-aligned.
unsafe impl Region for RexcBuffer {
    #[inline]
    fn as_ptr(&self) -> *mut u8 {
        self.raw.data
    }

    #[inline]
    fn len(&self) -> usize {
        self.raw.len as usize
    }

    fn record_layout(&self, canonical: &str) -> Recorded {
        let text = CString::new(canonical).expect("layout text has no NUL");
        let mut recorded: *mut c_char = std::ptr::null_mut();
        match unsafe { (self.buffers.record_layout)(self.raw.r#ref, text.as_ptr(), &mut recorded) } {
            0 => Recorded::Same,
            1 => Recorded::Closed,
            _ => {
                let other = if recorded.is_null() {
                    String::new()
                } else {
                    let other = unsafe { CStr::from_ptr(recorded) }.to_string_lossy().into_owned();
                    unsafe { (self.free_string)(recorded) };
                    other
                };
                Recorded::Other(other)
            }
        }
    }

    /// The descriptor's address is the key: one layout's in this library, never reused while it is loaded. The
    /// buffer remembers the last key checked, so a view made every frame costs two field reads, not a string.
    fn record_layout_of(&self, desc: &'static rexc_buffer::LayoutDesc) -> Recorded {
        let key = desc as *const rexc_buffer::LayoutDesc as i64;
        match unsafe { (self.buffers.layout_known)(self.raw.r#ref, key) } {
            0 => Recorded::Same,
            1 => Recorded::Closed,
            _ => {
                let recorded = self.record_layout(&desc.canonical());
                if recorded == Recorded::Same {
                    unsafe { (self.buffers.layout_remember)(self.raw.r#ref, key) };
                }
                recorded
            }
        }
    }

    fn other_side(&self) -> &'static str {
        "the Kotlin side"
    }
}

/// Under mocks no JVM runs, so no Kotlin `RexcBuffer` exists: a buffer is a block of Rust's own
/// (`crate::mock_blocks`, the blocks of the Apple mock build), reached through a buffer table of the same shape as
/// librexc-core's, so every other method works as it does against Kotlin.
#[cfg(feature = "mock")]
mod mock_table {
    use super::*;
    use crate::android::sys::rexc_error;
    use crate::mock_blocks as blocks;

    unsafe extern "C" fn allocate(len: i64, out: *mut rexc_buffer_ref, _: *mut *mut rexc_error) -> i32 {
        let block = blocks::rexc_buffer_new(len as usize);
        if block.is_null() {
            return 1;
        }
        *out = rexc_buffer_ref { r#ref: block, data: blocks::rexc_buffer_data(block), len };
        0
    }

    /// There is no Kotlin object to adopt under mocks.
    unsafe extern "C" fn adopt(_: *mut c_void, _: *mut rexc_buffer_ref, _: *mut *mut rexc_error) -> i32 {
        1
    }

    unsafe extern "C" fn retain(block: *mut c_void) -> *mut c_void {
        blocks::rexc_buffer_retain(block);
        block
    }

    unsafe extern "C" fn release(block: *mut c_void) {
        blocks::rexc_buffer_release(block)
    }

    unsafe extern "C" fn close(block: *mut c_void) {
        blocks::rexc_buffer_close(block)
    }

    unsafe extern "C" fn is_closed(block: *mut c_void) -> i32 {
        blocks::rexc_buffer_is_closed(block) as i32
    }

    /// librexc-core's answers: 0 the same layout, 1 closed, 2 another, which `*recorded` holds for [`free_string`].
    unsafe extern "C" fn record_layout(block: *mut c_void, text: *const c_char, recorded: *mut *mut c_char) -> i32 {
        let text = CStr::from_ptr(text).to_bytes();
        let mut theirs: *const c_char = std::ptr::null();
        match blocks::rexc_buffer_record_layout(block, text.as_ptr() as *const c_char, text.len(), &mut theirs) {
            0 => 0,
            1 => {
                *recorded = CString::from(CStr::from_ptr(theirs)).into_raw();
                2
            }
            _ => 1,
        }
    }

    /// No remembered key: every view compares the layout text, which a test can afford.
    unsafe extern "C" fn layout_known(_: *mut c_void, _: i64) -> i32 {
        2
    }

    unsafe extern "C" fn layout_remember(_: *mut c_void, _: i64) {}

    pub(super) unsafe extern "C" fn free_string(text: *mut c_char) {
        drop(CString::from_raw(text))
    }

    pub(super) static TABLE: rexc_buffer_api = rexc_buffer_api {
        version: REXC_BUFFER_API_VERSION,
        size: std::mem::size_of::<rexc_buffer_api>() as u32,
        allocate,
        adopt,
        retain,
        release,
        close,
        is_closed,
        record_layout,
        layout_known,
        layout_remember,
    };
}
