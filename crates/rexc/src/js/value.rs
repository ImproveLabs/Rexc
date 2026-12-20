use super::abi::{Handle, Span};
use super::call::host_error;
use super::{Call, FromJs, ToJs};
use crate::{Error, Result};
use std::sync::atomic::{AtomicUsize, Ordering};

/// One per field access site. The index is engine-independent. Only the host holds runtime keys.
pub struct Key {
    name: &'static str,
    index: AtomicUsize,
}

impl Key {
    pub const fn new(name: &'static str) -> Self {
        Self { name, index: AtomicUsize::new(0) }
    }

    #[inline]
    fn index(&self, call: Call<'_>) -> Result<usize> {
        let mut index = self.index.load(Ordering::Relaxed);
        if index == 0 {
            index = unsafe { (call.api.intern)(call.raw, Span::new(self.name)) };
            if index == 0 {
                return Err(host_error());
            }
            self.index.store(index, Ordering::Relaxed);
        }
        Ok(index)
    }
}

#[derive(Clone, Copy)]
pub struct Value<'a> {
    pub(super) call: Call<'a>,
    pub(super) handle: Handle,
}

impl<'a> Value<'a> {
    pub(super) fn kind(self) -> u8 {
        unsafe { (self.call.api.kind)(self.call.raw, self.handle) }
    }

    #[cold]
    pub fn expected(self, expected: &str) -> Error {
        let actual = ["undefined", "null", "boolean", "number", "string", "bigint", "object", "symbol"]
            .get(self.kind() as usize)
            .copied()
            .unwrap_or("unknown");
        Error::new("ERR_REXC_ARGUMENT", format!("expected {expected}, got {actual}"))
    }

    #[inline]
    pub fn record(self, name: &str) -> Result<Self> {
        if unsafe { (self.call.api.object)(self.call.raw, self.handle) } {
            Ok(self)
        } else {
            Err(self.expected(name))
        }
    }

    #[inline]
    pub fn field<T: FromJs>(self, key: &'static Key) -> Result<T> {
        let c = self.call;
        let value = c.value(unsafe { (c.api.get)(c.raw, self.handle, key.index(c)?) })?;
        T::from_js(value).map_err(|mut error| {
            error.message = format!("field '{}': {}", key.name, error.message);
            error
        })
    }

    #[doc(hidden)]
    pub fn insert<T: ToJs>(self, key: &str, value: T) -> Result<()> {
        let c = self.call;
        let value = value.to_js(c)?;
        if unsafe { (c.api.insert)(c.raw, self.handle, Span::new(key), value.handle) } {
            Ok(())
        } else {
            Err(host_error())
        }
    }

    #[inline]
    pub fn set<T: ToJs>(self, key: &'static Key, value: T) -> Result<()> {
        let c = self.call;
        let value = value.to_js(c)?;
        if unsafe { (c.api.set)(c.raw, self.handle, key.index(c)?, value.handle) } {
            Ok(())
        } else {
            Err(host_error())
        }
    }

    #[doc(hidden)]
    #[inline]
    pub fn make_record(
        call: Call<'a>,
        slot: &AtomicUsize,
        keys: &[&'static str],
        values: &[Handle],
    ) -> Result<Value<'a>> {
        let spans_storage;
        let mut inline_spans = [Span { data: std::ptr::null(), len: 0 }; 16];
        let spans: &[Span] = if keys.len() <= 16 {
            for (i, k) in keys.iter().enumerate() {
                inline_spans[i] = Span::new(k);
            }
            &inline_spans[..keys.len()]
        } else {
            spans_storage = keys.iter().map(|k| Span::new(k)).collect::<Vec<_>>();
            &spans_storage
        };
        let handle = unsafe {
            (call.api.make_record)(
                call.raw,
                slot as *const AtomicUsize as *mut usize,
                spans.as_ptr(),
                spans.len(),
                values.as_ptr(),
                values.len(),
            )
        };
        call.value(handle)
    }

    #[doc(hidden)]
    #[inline]
    pub fn _raw_handle(self) -> Handle {
        self.handle
    }

    #[doc(hidden)]
    pub fn _register_direct(
        module: &'static str,
        name: &'static str,
        ptr: *const (),
        args: &'static [&'static str],
        ret: &'static str,
    ) {
        #[cfg(all(feature = "node", not(target_arch = "wasm32")))]
        super::node::register_direct(module, name, ptr, args, ret);
        #[cfg(not(all(feature = "node", not(target_arch = "wasm32"))))]
        let _ = (module, name, ptr, args, ret);
    }
}
