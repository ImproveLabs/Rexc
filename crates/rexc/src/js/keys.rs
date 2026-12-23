//! Interned property names, for the hosts written in Rust. One table a process: a `Key` keeps its index for all of them.
use super::abi::Span;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::Mutex;

struct Keys {
    slots: HashMap<Vec<u8>, usize>,
    spellings: Vec<&'static CString>,
}

static KEYS: Mutex<Option<Keys>> = Mutex::new(None);

/// A process-wide nonzero index, or 0 for a name with a NUL byte.
pub(super) fn intern(name: Span) -> usize {
    let bytes = unsafe { span_bytes(name) };
    let mut guard = KEYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let keys = guard.get_or_insert_with(|| Keys { slots: HashMap::new(), spellings: Vec::new() });
    if let Some(&index) = keys.slots.get(bytes) {
        return index;
    }
    let Ok(spelling) = CString::new(bytes) else { return 0 };
    // Interned names live as long as the process, as in the C++ host.
    keys.spellings.push(Box::leak(Box::new(spelling)));
    let index = keys.spellings.len();
    keys.slots.insert(bytes.to_vec(), index);
    index
}

/// The NUL-terminated spelling of an interned index.
pub(super) fn name(index: usize) -> Option<&'static CStr> {
    let guard = KEYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let keys = guard.as_ref()?;
    keys.spellings.get(index.checked_sub(1)?).map(|spelling| spelling.as_c_str())
}

/// # Safety
/// The span must describe readable bytes for the duration of the borrow.
pub(super) unsafe fn span_bytes<'a>(span: Span) -> &'a [u8] {
    if span.len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(span.data, span.len)
    }
}
