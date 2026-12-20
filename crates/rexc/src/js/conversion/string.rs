use super::{FromJs, ToJs};
use crate::js::abi::Span;
use crate::js::{Call, Value};
use crate::Result;

impl FromJs for String {
    fn from_js(v: Value<'_>) -> Result<Self> {
        let mut span = Span::new("");
        unsafe {
            let mut wide = false;
            if !(v.call.api.string)(v.call.raw, v.handle, &mut span, &mut wide) {
                return Err(v.expected("string"));
            }
            if span.len == 0 {
                return Ok(String::new());
            }
            if wide {
                let units = std::slice::from_raw_parts(span.data.cast::<u16>(), span.len);
                let mut text = String::with_capacity(units.len() * 3);
                text.extend(
                    char::decode_utf16(units.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)),
                );
                return Ok(text);
            }
            let bytes = std::slice::from_raw_parts(span.data, span.len);
            // The host already produced valid UTF-8 (ASCII or transcoded UTF-16).
            Ok(std::str::from_utf8_unchecked(bytes).to_owned())
        }
    }
}
impl ToJs for String {
    fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
        self.as_str().to_js(c)
    }
}
impl ToJs for &str {
    fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
        c.value(unsafe { (c.api.make_string)(c.raw, Span::new(self), self.is_ascii()) })
    }
}
