use super::abi::{Invoke, Span, VERSION};

#[repr(C)]
pub struct Member {
    pub(super) name: Span,
    pub(super) arity: u32,
    pub(super) flags: u32,
    pub(super) invoke: Invoke,
}

// All strings and slices come from static storage and are read-only.
unsafe impl Sync for Member {}
impl Member {
    /// # Safety
    /// `invoke` must obey rexc_js.h and return only a handle from the supplied call, or null.
    pub const unsafe fn new(name: &'static str, arity: u32, invoke: Invoke) -> Self {
        Self { name: Span::new(name), arity, flags: 0, invoke }
    }

    pub const fn asynchronous(mut self) -> Self {
        self.flags |= 1;
        self
    }

    pub const fn getter(mut self) -> Self {
        self.flags |= 2;
        self
    }

    #[cfg(feature = "values")]
    pub(super) fn is_async(&self) -> bool {
        self.flags & 1 != 0
    }

    #[cfg(feature = "values")]
    pub(super) fn is_getter(&self) -> bool {
        self.flags & 2 != 0
    }

    #[cfg(any(feature = "node", feature = "values"))]
    pub(super) fn name(&self) -> &'static str {
        // SAFETY: new only accepts a static str.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.name.data, self.name.len)) }
    }
}

#[repr(C)]
pub struct Module {
    pub(super) size: u32,
    pub(super) version: u32,
    pub(super) name: Span,
    pub(super) fingerprint: extern "C" fn() -> u64,
    pub(super) members: *const Member,
    pub(super) count: usize,
}

unsafe impl Sync for Module {}
impl Module {
    pub const fn new(name: &'static str, fingerprint: extern "C" fn() -> u64, members: &'static [Member]) -> Self {
        Self {
            size: std::mem::size_of::<Self>() as u32,
            version: VERSION,
            name: Span::new(name),
            fingerprint,
            members: members.as_ptr(),
            count: members.len(),
        }
    }

    pub fn name(&self) -> &'static str {
        // SAFETY: new only accepts a static str.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.name.data, self.name.len)) }
    }

    #[cfg(any(feature = "node", feature = "values"))]
    pub(super) fn members(&self) -> &'static [Member] {
        // SAFETY: new only accepts a static slice.
        unsafe { std::slice::from_raw_parts(self.members, self.count) }
    }
}
