use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

use crate::error::{Error, ERR_CLOSED, ERR_LAYOUT_DRIFT, ERR_MISALIGNED, ERR_RANGE, ERR_TOO_SMALL};
use crate::layout::{describe_drift, Layout, LayoutDesc};

/// The largest buffer: a JVM `ByteBuffer`'s capacity is an `Int`, so both platforms stop there.
pub const MAX_SIZE: usize = i32::MAX as usize;

/// What recording a layout in a buffer found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    /// The buffer had no layout and now has this one, or already had exactly this one.
    Same,
    /// The buffer was closed: no new view may be made.
    Closed,
    /// The buffer holds another layout (its canonical text).
    Other(String),
}

/// Memory shared with another language, which keeps it alive while this value lives.
///
/// # Safety
/// `as_ptr()..as_ptr() + len()` must stay valid, at the same address, for as long as `self` lives,
/// and be aligned to at least 8.
pub unsafe trait Region {
    fn as_ptr(&self) -> *mut u8;
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Records `canonical` as the buffer's layout if it has none; otherwise reports what it holds.
    /// The record lives with the memory, so every side's views share it.
    fn record_layout(&self, canonical: &str) -> Recorded;
    /// Records `desc`'s layout: [`record_layout`](Region::record_layout) of its canonical text. A region whose other
    /// side can remember a layout it already checked overrides this to skip building and sending the text, which
    /// costs more than the rest of a view (Android keeps the descriptor's address in the buffer).
    fn record_layout_of(&self, desc: &'static LayoutDesc) -> Recorded {
        self.record_layout(&desc.canonical())
    }
    /// Who records layouts besides Rust, for messages: "the Kotlin side", "the Swift side".
    fn other_side(&self) -> &'static str {
        "the other side"
    }
}

/// What every [`Region`] offers.
pub trait RegionExt: Region {
    /// A typed view: checks once that the buffer is open, large enough and aligned, and that its
    /// recorded layout is `L`'s (recording it when none is). A drift names the field.
    fn view<L: Layout>(&self) -> Result<L::Ref<'_>, Error> {
        // SAFETY: Region's contract; the view borrows self.
        unsafe { bind::<L>(self.as_ptr(), self.len(), || self.record_layout_of(L::DESC), self.other_side()) }
    }

    /// Raw byte access (bulk copies).
    fn bytes(&self) -> Bytes<'_> {
        Bytes { ptr: self.as_ptr(), len: self.len(), _region: PhantomData }
    }
}

impl<R: Region + ?Sized> RegionExt for R {}

/// Binds layout `L` at `ptr`: the checks behind [`RegionExt::view`], for platform crates whose
/// buffers record layouts their own way.
///
/// # Safety
/// `ptr..ptr + len` stays valid for `'a` under the region contract.
pub unsafe fn bind<'a, L: Layout>(
    ptr: *mut u8,
    len: usize,
    record: impl FnOnce() -> Recorded,
    side: &str,
) -> Result<L::Ref<'a>, Error> {
    let desc = L::DESC;
    if len < desc.size {
        return Err(Error::new(
            ERR_TOO_SMALL,
            format!("layout {} needs {} bytes, the buffer has {len}", desc.name, desc.size),
        ));
    }
    if (ptr as usize) % desc.align != 0 {
        return Err(Error::new(
            ERR_MISALIGNED,
            format!("layout {} needs {}-byte alignment, the buffer is at {ptr:p}", desc.name, desc.align),
        ));
    }
    match record() {
        Recorded::Same => {}
        Recorded::Closed => {
            return Err(Error::new(ERR_CLOSED, format!("the buffer is closed; no new {} view", desc.name)))
        }
        Recorded::Other(theirs) => {
            let ours = desc.canonical();
            return Err(Error::new(
                ERR_LAYOUT_DRIFT,
                format!("{}; regenerate the views", describe_drift(&ours, &theirs, side)),
            ));
        }
    }
    Ok(L::make(ptr))
}

/// Raw bytes of a region. [`read`](Bytes::read) and [`write`](Bytes::write) copy through relaxed
/// atomic words, so they are sound when the other side follows the region contract; their result is
/// meaningful only in a phase where the other side does not write those bytes.
#[derive(Clone, Copy)]
pub struct Bytes<'a> {
    ptr: *mut u8,
    len: usize,
    _region: PhantomData<&'a ()>,
}

impl Bytes<'_> {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn as_ptr(&self) -> *mut u8 {
        self.ptr
    }

    fn range(&self, offset: usize, count: usize) -> Result<(), Error> {
        match offset.checked_add(count) {
            Some(end) if end <= self.len => Ok(()),
            _ => Err(Error::new(ERR_RANGE, format!("{count} bytes at {offset} pass the buffer's end ({})", self.len))),
        }
    }

    /// Copies `out.len()` bytes from `offset` into `out`.
    pub fn read(&self, offset: usize, out: &mut [u8]) -> Result<(), Error> {
        self.range(offset, out.len())?;
        // SAFETY: in range; every access to the region is atomic.
        unsafe { copy_atomic(self.ptr.add(offset), out.as_mut_ptr(), out.len(), true) };
        Ok(())
    }

    /// Copies `data` to `offset`.
    pub fn write(&self, offset: usize, data: &[u8]) -> Result<(), Error> {
        self.range(offset, data.len())?;
        // SAFETY: in range; every access to the region is atomic; `data` is only read.
        unsafe { copy_atomic(self.ptr.add(offset), data.as_ptr() as *mut u8, data.len(), false) };
        Ok(())
    }

    /// The bytes as a slice, at full speed.
    ///
    /// # Safety
    /// No other side writes the region while the slice lives (an exclusive phase), and Rust does
    /// not write it through a view or [`Bytes::write`] meanwhile.
    pub unsafe fn as_slice(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        std::slice::from_raw_parts(self.ptr, self.len)
    }

    /// The bytes as a mutable slice, at full speed.
    ///
    /// # Safety
    /// No other side reads or writes the region while the slice lives, and nothing in Rust does
    /// either except through this slice.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn as_mut_slice(&self) -> &mut [u8] {
        if self.len == 0 {
            return &mut [];
        }
        std::slice::from_raw_parts_mut(self.ptr, self.len)
    }
}

/// Copies between the region (`region`) and Rust memory (`local`), touching the region only through
/// relaxed atomics: bytes up to 8-byte alignment, then words, then bytes.
#[inline]
unsafe fn copy_atomic(region: *mut u8, local: *mut u8, count: usize, from_region: bool) {
    let mut i = 0;
    while i < count && (region as usize + i) % 8 != 0 {
        byte(region.add(i), local.add(i), from_region);
        i += 1;
    }
    while i + 8 <= count {
        let word = AtomicU64::from_ptr(region.add(i).cast());
        if from_region {
            local.add(i).cast::<[u8; 8]>().write_unaligned(word.load(Ordering::Relaxed).to_le_bytes());
        } else {
            word.store(u64::from_le_bytes(local.add(i).cast::<[u8; 8]>().read_unaligned()), Ordering::Relaxed);
        }
        i += 8;
    }
    while i < count {
        byte(region.add(i), local.add(i), from_region);
        i += 1;
    }
}

#[inline(always)]
unsafe fn byte(region: *mut u8, local: *mut u8, from_region: bool) {
    let atomic = AtomicU8::from_ptr(region);
    if from_region {
        local.write(atomic.load(Ordering::Relaxed));
    } else {
        atomic.store(local.read(), Ordering::Relaxed);
    }
}
