//! RexcCoreC's buffer blocks (`rexc_buffers.c`) in Rust, for a mock build, which links no Swift and no JVM: the same
//! header, 64-aligned data, count, close flag and recorded layout, so a mock build allocates, shares and frees buffers
//! itself. The Apple backend calls these in place of RexcCoreC's; the Android backend reaches them through a buffer
//! table of librexc-core's shape (`android::buffer`).
#![allow(clippy::missing_safety_doc)]

use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{fence, AtomicBool, AtomicI64, AtomicPtr, AtomicU32, Ordering};

/// The first 64 bytes of a block; the data follows.
struct Header {
    count: AtomicU32,
    closed: AtomicBool,
    layout: AtomicPtr<c_char>,
    known_desc: AtomicPtr<c_void>,
    len: usize,
}

const HEADER: usize = 64;
const _: () = assert!(std::mem::size_of::<Header>() <= HEADER);

static LIVE_BLOCKS: AtomicI64 = AtomicI64::new(0);

fn memory_layout(len: usize) -> Option<Layout> {
    Layout::from_size_align(HEADER.checked_add(len)?, 64).ok()
}

unsafe fn header<'a>(block: *const c_void) -> &'a Header {
    &*(block as *const Header)
}

pub unsafe fn rexc_buffer_new(len: usize) -> *mut c_void {
    let Some(layout) = memory_layout(len) else { return std::ptr::null_mut() };
    let memory = alloc_zeroed(layout);
    if memory.is_null() {
        return std::ptr::null_mut();
    }
    let header = Header {
        count: AtomicU32::new(1),
        closed: AtomicBool::new(false),
        layout: AtomicPtr::new(std::ptr::null_mut()),
        known_desc: AtomicPtr::new(std::ptr::null_mut()),
        len,
    };
    (memory as *mut Header).write(header);
    LIVE_BLOCKS.fetch_add(1, Ordering::Relaxed);
    memory as *mut c_void
}

pub unsafe fn rexc_buffer_retain(block: *mut c_void) {
    header(block).count.fetch_add(1, Ordering::Relaxed);
}

pub unsafe fn rexc_buffer_release(block: *mut c_void) {
    let header = header(block);
    if header.count.fetch_sub(1, Ordering::Release) != 1 {
        return;
    }
    fence(Ordering::Acquire);
    let layout = header.layout.load(Ordering::Relaxed);
    if !layout.is_null() {
        drop(CString::from_raw(layout));
    }
    let memory = memory_layout(header.len).expect("the block was allocated with this layout");
    dealloc(block as *mut u8, memory);
    LIVE_BLOCKS.fetch_sub(1, Ordering::Relaxed);
}

pub unsafe fn rexc_buffer_data(block: *const c_void) -> *mut u8 {
    (block as *mut u8).add(HEADER)
}

/// The Android backend keeps the length in its buffer reference instead.
#[cfg_attr(not(all(target_vendor = "apple", not(feature = "jvm"))), allow(dead_code))]
pub unsafe fn rexc_buffer_len(block: *const c_void) -> usize {
    header(block).len
}

pub unsafe fn rexc_buffer_holders(block: *const c_void) -> u32 {
    header(block).count.load(Ordering::Relaxed)
}

pub unsafe fn rexc_buffer_close(block: *mut c_void) {
    header(block).closed.store(true, Ordering::Release);
}

pub unsafe fn rexc_buffer_is_closed(block: *const c_void) -> bool {
    header(block).closed.load(Ordering::Acquire)
}

/// 0 when the block holds `layout` now, 1 when it holds another (`*recorded`), 2 when it is closed.
pub unsafe fn rexc_buffer_record_layout(
    block: *mut c_void,
    layout: *const c_char,
    len: usize,
    recorded: *mut *const c_char,
) -> i32 {
    if rexc_buffer_is_closed(block) {
        return 2;
    }
    let header = header(block);
    let text = std::slice::from_raw_parts(layout as *const u8, len);
    let mut current = header.layout.load(Ordering::Acquire);
    if current.is_null() {
        let Ok(copy) = CString::new(text) else { return 2 };
        let copy = copy.into_raw();
        match header.layout.compare_exchange(std::ptr::null_mut(), copy, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return 0,
            // Another thread recorded first: compare with what it recorded.
            Err(theirs) => {
                drop(CString::from_raw(copy));
                current = theirs;
            }
        }
    }
    if CStr::from_ptr(current).to_bytes() == text {
        return 0;
    }
    *recorded = current;
    1
}

#[cfg_attr(not(all(target_vendor = "apple", not(feature = "jvm"))), allow(dead_code))]
pub unsafe fn rexc_buffer_layout_known(block: *const c_void, key: *const c_void) -> bool {
    if rexc_buffer_is_closed(block) {
        return false;
    }
    header(block).known_desc.load(Ordering::Acquire) == key as *mut c_void
}

#[cfg_attr(not(all(target_vendor = "apple", not(feature = "jvm"))), allow(dead_code))]
pub unsafe fn rexc_buffer_layout_remember(block: *mut c_void, key: *const c_void) {
    header(block).known_desc.store(key as *mut c_void, Ordering::Release);
}

pub unsafe fn rexc_buffer_live_blocks() -> i64 {
    LIVE_BLOCKS.load(Ordering::Relaxed)
}
