use super::{FromJs, ToJs};
use crate::js::abi::{OwnedBytes, Span};
use crate::js::{Call, Value};
use crate::{Error, Result};

impl FromJs for () {
    fn from_js(v: Value<'_>) -> Result<Self> {
        if v.kind() == 0 {
            Ok(())
        } else {
            Err(v.expected("undefined"))
        }
    }
}

impl ToJs for () {
    fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
        c.value(unsafe { (c.api.undefined)(c.raw) })
    }
}

macro_rules! scalar {
    ($ty:ty,$read:ident,$write:ident,$expected:literal) => {
        impl FromJs for $ty {
            #[inline]
            fn from_js(v: Value<'_>) -> Result<Self> {
                let mut out = Self::default();
                if unsafe { (v.call.api.$read)(v.call.raw, v.handle, &mut out) } {
                    Ok(out)
                } else {
                    Err(v.expected($expected))
                }
            }
        }
        impl ToJs for $ty {
            #[inline]
            fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
                c.value(unsafe { (c.api.$write)(c.raw, self) })
            }
        }
    };
}
scalar!(bool, boolean, make_boolean, "boolean");
scalar!(u64, bigint, make_bigint, "u64 bigint");

impl FromJs for f64 {
    #[inline]
    fn from_js(v: Value<'_>) -> Result<Self> {
        let mut out = 0.;
        if unsafe { (v.call.api.number)(v.call.raw, v.handle, &mut out) } {
            Ok(out)
        } else {
            Err(v.expected("number"))
        }
    }
    fn from_list(v: Value<'_>) -> Result<Vec<Self>> {
        let len = v.length()?;
        let mut values = Vec::new();
        values.try_reserve_exact(len).map_err(|_| v.expected("number array"))?;
        unsafe {
            let mut invalid = std::ptr::null();
            if !(v.call.api.numbers)(v.call.raw, v.handle, values.as_mut_ptr(), len, &mut invalid) {
                return Err(v.call.value(invalid)?.expected("number in array"));
            }
            // The host initialized every element before reporting success.
            values.set_len(len);
        }
        Ok(values)
    }
}

impl ToJs for f64 {
    #[inline]
    fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
        c.value(unsafe { (c.api.make_number)(c.raw, self) })
    }
    fn list_to_js(values: Vec<Self>, c: Call<'_>) -> Result<Value<'_>> {
        if (c.api.size as usize) >= std::mem::size_of::<crate::js::abi::Api>() {
            return c.value(unsafe { (c.api.make_numbers)(c.raw, values.as_ptr(), values.len()) });
        }
        let list = c.value(unsafe { (c.api.make_list)(c.raw, values.len()) })?;
        for (index, value) in values.into_iter().enumerate() {
            let item = value.to_js(c)?;
            if !unsafe { (c.api.set_item)(c.raw, list.handle, index, item.handle) } {
                return Err(crate::js::call::host_error());
            }
        }
        Ok(list)
    }
}

impl FromJs for f32 {
    fn from_js(v: Value<'_>) -> Result<Self> {
        Ok(f64::from_js(v)? as Self)
    }
    fn from_list(v: Value<'_>) -> Result<Vec<Self>> {
        let nums = f64::from_list(v)?;
        Ok(nums.into_iter().map(|n| n as f32).collect())
    }
}
impl ToJs for f32 {
    fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
        (self as f64).to_js(c)
    }
    fn list_to_js(values: Vec<Self>, c: Call<'_>) -> Result<Value<'_>> {
        let nums: Vec<f64> = values.into_iter().map(|n| n as f64).collect();
        f64::list_to_js(nums, c)
    }
}

macro_rules! integer_read {
    ($ty:ty) => {
        #[inline]
        fn from_js(v: Value<'_>) -> Result<Self> {
            let mut n = 0.;
            if !unsafe { (v.call.api.number)(v.call.raw, v.handle, &mut n) } {
                return Err(v.expected(stringify!($ty)));
            }
            // Exclusive upper bound: i64::MAX rounds up to 2^63 as an f64.
            if n >= Self::MIN as f64 && n < (Self::MAX as f64 + 1.) && n.trunc() == n {
                Ok(n as Self)
            } else {
                Err(Error::new("ERR_REXC_ARGUMENT", format!("expected {}, got {n}", stringify!($ty))))
            }
        }
    };
}
macro_rules! integers {
    ($($ty:ty),*)=>{$(
        impl FromJs for $ty {
            integer_read!($ty);
            fn from_list(v: Value<'_>) -> Result<Vec<Self>> {
                let nums = f64::from_list(v)?;
                let mut out = Vec::with_capacity(nums.len());
                for (i, n) in nums.into_iter().enumerate() {
                    if n >= Self::MIN as f64 && n < (Self::MAX as f64 + 1.) && n.trunc() == n {
                        out.push(n as Self);
                    } else {
                        return Err(Error::new(
                            "ERR_REXC_ARGUMENT",
                            format!("item {i}: expected {}, got {n}", stringify!($ty)),
                        ));
                    }
                }
                Ok(out)
            }
        }
        impl ToJs for $ty {
            fn to_js(self,c:Call<'_>)->Result<Value<'_>>{(self as f64).to_js(c)}
            fn list_to_js(values: Vec<Self>, c: Call<'_>) -> Result<Value<'_>> {
                let nums: Vec<f64> = values.into_iter().map(|n| n as f64).collect();
                f64::list_to_js(nums, c)
            }
        }
    )*}
}
integers!(i8, i16, i32, i64, u16, u32);

impl FromJs for u8 {
    integer_read!(u8);
    fn from_list(v: Value<'_>) -> Result<Vec<Self>> {
        let mut span = Span::new("");
        unsafe {
            if !(v.call.api.bytes)(v.call.raw, v.handle, &mut span) {
                return Err(v.expected("Uint8Array"));
            }
            // A later argument's JS getter can detach or mutate the buffer. Snapshot before re-entry.
            if span.len == 0 {
                return Ok(Vec::new());
            }
            Ok(std::slice::from_raw_parts(span.data, span.len).to_vec())
        }
    }
}
impl ToJs for u8 {
    fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
        (self as f64).to_js(c)
    }
    fn list_to_js(values: Vec<Self>, c: Call<'_>) -> Result<Value<'_>> {
        unsafe extern "C" fn release(data: *mut u8, len: usize, capacity: usize) {
            drop(Vec::from_raw_parts(data, len, capacity))
        }
        let mut values = std::mem::ManuallyDrop::new(values);
        let bytes = OwnedBytes { data: values.as_mut_ptr(), len: values.len(), capacity: values.capacity(), release };
        c.value(unsafe { (c.api.make_bytes)(c.raw, bytes) })
    }
}

impl FromJs for crate::Date {
    fn from_js(v: Value<'_>) -> Result<Self> {
        let mut ms = 0.;
        if unsafe { (v.call.api.date)(v.call.raw, v.handle, &mut ms) } {
            Ok(Self(ms / 1000.))
        } else {
            Err(v.expected("Date"))
        }
    }
}
impl ToJs for crate::Date {
    fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
        c.value(unsafe { (c.api.make_date)(c.raw, self.0 * 1000.) })
    }
}
macro_rules! wrapper {
    ($ty:ty,$inner:ty) => {
        impl FromJs for $ty {
            fn from_js(v: Value<'_>) -> Result<Self> {
                <$inner>::from_js(v).map(Self)
            }
        }
        impl ToJs for $ty {
            fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
                self.0.to_js(c)
            }
        }
    };
}
wrapper!(crate::Url, String);
wrapper!(crate::ActivityId, i32);
