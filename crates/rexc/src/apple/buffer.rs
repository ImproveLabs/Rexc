//! Rexc buffers on Apple platforms: `RexcBuffer` holds one reference to a block of RexcCoreC
//! (`rexc_buffers.h`), the memory Swift's `RexcBuffer` holds too. It crosses a `@Rexc` call by address,
//! carrying one reference (DESIGN.md, "Buffers"). A mock build (the `mock` feature), which links no Swift and so no
//! RexcCoreC, has the same blocks in Rust (`crate::mock_blocks`).
use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;

use rexc_buffer::{Recorded, Region};

use crate::{Decode, Encode, Error, Reader, Result, Writer};

#[cfg(not(feature = "mock"))]
extern "C" {
    fn rexc_buffer_new(len: usize) -> *mut c_void;
    fn rexc_buffer_retain(buffer: *mut c_void);
    fn rexc_buffer_release(buffer: *mut c_void);
    fn rexc_buffer_data(buffer: *const c_void) -> *mut u8;
    fn rexc_buffer_len(buffer: *const c_void) -> usize;
    fn rexc_buffer_holders(buffer: *const c_void) -> u32;
    fn rexc_buffer_close(buffer: *mut c_void);
    fn rexc_buffer_is_closed(buffer: *const c_void) -> bool;
    fn rexc_buffer_record_layout(
        buffer: *mut c_void,
        layout: *const c_char,
        len: usize,
        recorded: *mut *const c_char,
    ) -> i32;
    fn rexc_buffer_layout_known(buffer: *const c_void, key: *const c_void) -> bool;
    fn rexc_buffer_layout_remember(buffer: *mut c_void, key: *const c_void);
    fn rexc_buffer_live_blocks() -> i64;
}

/// With `mock`, no Swift package is linked, so neither is RexcCoreC: its blocks in Rust (`crate::mock_blocks`).
#[cfg(feature = "mock")]
use crate::mock_blocks::*;

/// Memory shared with Swift: one reference to a RexcCoreC block. `Clone` adds a reference, `Drop` releases one;
/// the block is freed when the last reference on either side goes.
pub struct RexcBuffer {
    block: NonNull<c_void>,
    data: *mut u8,
    len: usize,
}

// The block's count is atomic and its memory is shared under the region contract (rexc_buffer).
unsafe impl Send for RexcBuffer {}
unsafe impl Sync for RexcBuffer {}

impl RexcBuffer {
    /// A new zeroed buffer of `len` bytes (64-aligned), in memory of RexcCoreC's.
    pub fn allocate(len: usize) -> Result<RexcBuffer> {
        let block = NonNull::new(unsafe { rexc_buffer_new(len) })
            .ok_or_else(|| Error::new("ERR_REXC_OUT_OF_MEMORY", format!("no memory for a RexcBuffer of {len} bytes")))?;
        Ok(unsafe { RexcBuffer::adopt(block) })
    }

    /// Takes over one reference to `block`.
    ///
    /// # Safety
    /// `block` is a live RexcCoreC block, and the caller gives up one reference to it.
    pub unsafe fn adopt(block: NonNull<c_void>) -> RexcBuffer {
        RexcBuffer { block, data: rexc_buffer_data(block.as_ptr()), len: rexc_buffer_len(block.as_ptr()) }
    }

    pub fn block(&self) -> NonNull<c_void> {
        self.block
    }

    /// Retires the buffer on every side: no new view, no hand-over. Views made before keep working.
    pub fn close(&self) {
        unsafe { rexc_buffer_close(self.block.as_ptr()) }
    }

    pub fn is_closed(&self) -> bool {
        unsafe { rexc_buffer_is_closed(self.block.as_ptr()) }
    }

    /// The references held now, on both sides.
    pub fn holders(&self) -> u32 {
        unsafe { rexc_buffer_holders(self.block.as_ptr()) }
    }

    /// The number of blocks alive in the process (tests).
    pub fn live_blocks() -> i64 {
        unsafe { rexc_buffer_live_blocks() }
    }

    /// The block's address, lent: an argument of a `REXC_ABI_DIRECT` call.
    #[doc(hidden)]
    #[inline]
    pub fn lend_raw(&self) -> u64 {
        self.block.as_ptr() as usize as u64
    }

    /// Adopts a retained block address returned by `REXC_ABI_DIRECT`.
    #[doc(hidden)]
    #[inline]
    pub fn adopt_raw(raw: u64) -> Result<RexcBuffer> {
        let block = NonNull::new(raw as usize as *mut c_void).ok_or_else(|| Error::decode("a null RexcBuffer"))?;
        Ok(unsafe { RexcBuffer::adopt(block) })
    }
}

impl Clone for RexcBuffer {
    fn clone(&self) -> Self {
        unsafe { rexc_buffer_retain(self.block.as_ptr()) };
        RexcBuffer { block: self.block, data: self.data, len: self.len }
    }
}

impl Drop for RexcBuffer {
    fn drop(&mut self) {
        unsafe { rexc_buffer_release(self.block.as_ptr()) }
    }
}

impl std::fmt::Debug for RexcBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RexcBuffer({} bytes at {:p}{})", self.len, self.data, if self.is_closed() { ", closed" } else { "" })
    }
}

/// A buffer crosses as its block address: lent in a call's arguments and an event's payload, given with a reference in a
/// result (DESIGN.md, "Buffers").
impl Encode for RexcBuffer {
    fn encode(&self, writer: &mut Writer) {
        writer.handle(|| unsafe { rexc_buffer_retain(self.block.as_ptr()) }, || self.clone());
        (self.block.as_ptr() as usize as u64).encode(writer);
    }
}

impl Decode for RexcBuffer {
    fn decode(reader: &mut Reader<'_>) -> Result<Self> {
        let raw = u64::decode(reader)? as usize;
        let block = NonNull::new(raw as *mut c_void).ok_or_else(|| Error::decode("a null RexcBuffer"))?;
        if reader.is_lent() {
            unsafe { rexc_buffer_retain(block.as_ptr()) };
        }
        Ok(unsafe { RexcBuffer::adopt(block) })
    }
}

unsafe impl Region for RexcBuffer {
    #[inline]
    fn as_ptr(&self) -> *mut u8 {
        self.data
    }

    #[inline]
    fn len(&self) -> usize {
        self.len
    }

    fn record_layout(&self, canonical: &str) -> Recorded {
        let mut recorded: *const c_char = std::ptr::null();
        match unsafe {
            rexc_buffer_record_layout(
                self.block.as_ptr(),
                canonical.as_ptr() as *const c_char,
                canonical.len(),
                &mut recorded,
            )
        } {
            0 => Recorded::Same,
            1 => Recorded::Other(unsafe { CStr::from_ptr(recorded) }.to_string_lossy().into_owned()),
            _ => Recorded::Closed,
        }
    }

    #[inline]
    fn record_layout_of(&self, desc: &'static rexc_buffer::LayoutDesc) -> Recorded {
        let key = desc as *const rexc_buffer::LayoutDesc as *const c_void;
        if unsafe { rexc_buffer_layout_known(self.block.as_ptr(), key) } {
            return Recorded::Same;
        }
        let recorded = self.record_layout(&desc.canonical());
        if recorded == Recorded::Same {
            unsafe { rexc_buffer_layout_remember(self.block.as_ptr(), key) };
        }
        recorded
    }

    fn other_side(&self) -> &'static str {
        "the Swift side"
    }
}
