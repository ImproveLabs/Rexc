//! What the hosts written in Rust share, whatever engine runs the page's script.
use super::abi::{Job, Owned};
use std::ffi::c_void;

/// Releases a Rust value exactly once, on drop.
pub(super) struct Guard(Owned);

impl Guard {
    /// The Rust value it releases: for an object, the Arc's pointer.
    pub fn data(&self) -> *mut c_void {
        self.0.data
    }
}

impl From<Owned> for Guard {
    fn from(owned: Owned) -> Self {
        Self(owned)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { (self.0.release)(self.0.data) }
    }
}

/// A completion or a listener's call on its way to the JavaScript thread.
pub(super) struct Event {
    pub id: u64,
    pub listener: bool,
    pub method: u32,
    /// None for a released listener.
    pub job: Option<Job>,
}

// The job's payload is Send by construction (Target::send requires it), and run is a plain function.
unsafe impl Send for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            unsafe { (job.payload.release)(job.payload.data) }
        }
    }
}
