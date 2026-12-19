use std::ffi::c_void;

// MARK: - C ABI

extern "C" {
    fn free(ptr: *mut c_void);
}

/// `rexc_buf` of `rexc_apple.h`: bytes allocated with malloc (by Swift, or by Rust for a closure's result), which
/// dropping frees with libc `free`, as `rexc_apple_buf_free` does: no Swift runtime, so a mock build frees them too.
#[repr(C)]
pub struct RexcBuf {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

impl RexcBuf {
    #[inline]
    pub const fn empty() -> Self {
        RexcBuf { ptr: std::ptr::null_mut(), len: 0, cap: 0 }
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        if self.ptr.is_null() || self.len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
        }
    }
}

/// Calls `f` with a `RexcBuf` backed by a 4 KiB stack buffer, freeing `out.ptr` only if Swift spilled to the heap.
#[inline]
pub(crate) fn with_stack_buf<R>(f: impl FnOnce(&mut RexcBuf) -> R) -> R {
    struct Guard {
        buf: std::mem::ManuallyDrop<RexcBuf>,
        stack_ptr: *mut u8,
    }
    impl Drop for Guard {
        #[inline]
        fn drop(&mut self) {
            let ptr = self.buf.ptr;
            if !ptr.is_null() && ptr != self.stack_ptr {
                unsafe { free(ptr as *mut c_void) };
            }
        }
    }
    let mut stack = std::mem::MaybeUninit::<[u8; 4096]>::uninit();
    let stack_ptr = stack.as_mut_ptr() as *mut u8;
    let mut guard = Guard {
        buf: std::mem::ManuallyDrop::new(RexcBuf { ptr: stack_ptr, len: 0, cap: 4096 }),
        stack_ptr,
    };
    f(&mut guard.buf)
}

impl Drop for RexcBuf {
    #[inline]
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { free(self.ptr as *mut c_void) };
        }
    }
}
