//! A JavaScript record can contain an object handle several records deep.
//! Derive the binary traits only when all fields have a binary representation.
//! An associated type keeps this bound generic until the caller asks for a
//! codec, so a JS-only record does not need to implement any binary traits.
use crate::{codec::underflow, wire::Text, Decode, Encode, Error, Reader, Result, Wire, Writer};

pub trait Fields {
    type Codec;
}
impl<T> Fields for T {
    type Codec = ();
}

pub trait Field<T> {
    const LAYOUT: Layout;
    fn encode(value: &T, out: &mut Writer);
    fn decode(input: &mut Reader<'_>) -> Result<T>;
    fn write(text: &mut Text);
}
impl<T: Encode + Decode + Wire> Field<T> for () {
    const LAYOUT: Layout = Layout {
        size: <T as Encode>::WIRE_SIZE,
        whole: <T as Encode>::IS_CONTIGUOUS_LE_POD && <T as Decode>::IS_CONTIGUOUS_LE_POD,
    };
    fn encode(value: &T, out: &mut Writer) {
        value.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<T> {
        T::decode(input)
    }
    fn write(text: &mut Text) {
        T::write(text)
    }
}

/// How a type is written: its size, if every value has the same one, and whether its memory is its encoding.
#[derive(Clone, Copy)]
pub struct Layout {
    pub(crate) size: Option<usize>,
    pub(crate) whole: bool,
}

impl Layout {
    pub(crate) const UNKNOWN: Layout = Layout { size: None, whole: false };

    /// A record's, from its size in memory and each field's offset there and layout. Its memory is its encoding, so a
    /// list of them is copied whole, if every field's is and each starts where the one before it ends on the wire, with
    /// no padding between or after them.
    pub const fn of_record(memory: usize, fields: &[(usize, Layout)]) -> Layout {
        let mut size = Some(0);
        let mut whole = cfg!(target_endian = "little") && !fields.is_empty();
        let mut i = 0;
        while i < fields.len() {
            let (offset, field) = fields[i];
            (size, whole) = match (size, field.size) {
                (Some(end), Some(bytes)) => (Some(end + bytes), whole && field.whole && offset == end),
                _ => (None, false),
            };
            i += 1;
        }
        Layout { size, whole: whole && matches!(size, Some(end) if end == memory) }
    }
}

/// [`Encode::encode_slice`], unless a type writes its own.
#[inline]
pub fn encode_slice<T: Encode>(items: &[T], out: &mut Writer) {
    if T::IS_CONTIGUOUS_LE_POD {
        out.put_count(items.len());
        // SAFETY: the bytes are the items' own, and one that is contiguous has no padding ([`Layout::of_record`]).
        let bytes = unsafe { std::slice::from_raw_parts(items.as_ptr().cast::<u8>(), std::mem::size_of_val(items)) };
        out.put_bytes(bytes);
        return;
    }
    if let Some(size) = T::WIRE_SIZE {
        out.reserve(4 + items.len().saturating_mul(size));
    }
    out.put_count(items.len());
    for item in items {
        item.encode(out);
    }
}

/// [`Decode::decode_vec`], unless a type reads its own.
#[inline]
pub fn decode_vec<T: Decode>(input: &mut Reader<'_>) -> Result<Vec<T>> {
    let count = input.count()?;
    if T::IS_CONTIGUOUS_LE_POD {
        let bytes = input.bytes(length(count, std::mem::size_of::<T>())?)?;
        let mut out = Vec::<T>::with_capacity(count);
        // SAFETY: `bytes` is `count` items long, `out` has room for them, and any bytes make a contiguous item.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), out.as_mut_ptr().cast::<u8>(), bytes.len());
            out.set_len(count);
        }
        return Ok(out);
    }
    let room = match T::WIRE_SIZE {
        Some(size) if length(count, size)? > input.remaining() => return Err(underflow()),
        Some(_) => count,
        None => count.min(input.remaining() / T::MIN_WIRE_SIZE.max(1)),
    };
    let mut out = Vec::with_capacity(room);
    for _ in 0..count {
        out.push(T::decode(input)?);
    }
    Ok(out)
}

#[inline]
fn length(count: usize, size: usize) -> Result<usize> {
    count.checked_mul(size).ok_or_else(overflow)
}

#[cold]
#[inline(never)]
fn overflow() -> Error {
    Error::decode("list length overflow")
}
