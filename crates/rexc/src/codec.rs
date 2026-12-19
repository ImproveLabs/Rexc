//! Expo Modules 2.0's binary format, the one its Kotlin `Trampoline` reads and writes, and Rexc's Swift codec
//! (`RexcCore/RexcCodec.swift`) too: little-endian scalars, `bool` as one byte, strings with an `i32` prefix (>= 0:
//! that many ASCII bytes; < 0: that many UTF-16LE units), a presence byte before a nullable value (any nonzero byte
//! is present), an `i32` count before a list, a map or a byte string, record fields in declaration order, an `i32`
//! variant index before a union payload.

use crate::{Error, Result};

/// Encodes values: into a growable vector ([`Writer::new`]), or into a fixed buffer such as the one a Kotlin
/// trampoline reads ([`Writer::fixed`], [`Writer::spilling`]).
pub struct Writer {
    ptr: *mut u8,
    capacity: usize,
    position: usize,
    overflow: bool,
    /// Set by [Writer::spilling] writers once they outgrow the buffer: everything written so far, then the rest.
    spill: Option<Vec<u8>>,
    can_spill: bool,
}

impl Default for Writer {
    fn default() -> Self {
        Writer::new()
    }
}

impl Writer {
    /// A writer into a vector of its own, which grows as needed.
    pub fn new() -> Self {
        Writer::with_capacity(0)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Writer {
            ptr: std::ptr::null_mut(),
            capacity: 0,
            position: 0,
            overflow: false,
            spill: Some(Vec::with_capacity(capacity)),
            can_spill: true,
        }
    }

    /// A writer into `capacity` bytes at `ptr`; past them, [`Writer::overflowed`] turns true and the rest is lost.
    ///
    /// # Safety
    /// `ptr` must be valid for `capacity` bytes for the writer's lifetime, on this thread.
    pub unsafe fn fixed(ptr: *mut u8, capacity: usize) -> Self {
        Writer { ptr, capacity, position: 0, overflow: false, spill: None, can_spill: false }
    }

    /// Like [Writer::new], but past `capacity` it moves to a heap vector instead of failing: the
    /// arguments of a call then take Expo's overflow route.
    ///
    /// # Safety
    /// As for [Writer::new].
    pub unsafe fn spilling(ptr: *mut u8, capacity: usize) -> Self {
        Writer { can_spill: true, ..Writer::fixed(ptr, capacity) }
    }

    /// The bytes written, when they outgrew the buffer.
    pub fn spilled(&self) -> Option<&[u8]> {
        self.spill.as_deref()
    }

    /// A writer over the length of a byte vector (which must outlive it), for tests of the format itself.
    pub fn into_vec(buffer: &mut Vec<u8>) -> Self {
        unsafe { Writer::fixed(buffer.as_mut_ptr(), buffer.len()) }
    }

    /// How many bytes were written.
    pub fn position(&self) -> usize {
        match &self.spill {
            Some(spill) => spill.len(),
            None => self.position,
        }
    }

    /// The bytes written so far.
    pub fn bytes(&self) -> &[u8] {
        match &self.spill {
            Some(spill) => spill,
            None if self.position == 0 => &[],
            None => unsafe { std::slice::from_raw_parts(self.ptr, self.position) },
        }
    }

    /// The bytes written, as a vector.
    pub fn into_bytes(self) -> Vec<u8> {
        match self.spill {
            Some(spill) => spill,
            None => self.bytes().to_vec(),
        }
    }

    pub fn overflowed(&self) -> bool {
        self.overflow
    }

    #[inline]
    pub fn put_bytes(&mut self, bytes: &[u8]) {
        if let Some(spill) = &mut self.spill {
            spill.extend_from_slice(bytes);
            return;
        }
        if self.position + bytes.len() > self.capacity {
            if self.can_spill {
                let mut spill = Vec::with_capacity((self.position + bytes.len()) * 2);
                spill.extend_from_slice(unsafe { std::slice::from_raw_parts(self.ptr, self.position) });
                spill.extend_from_slice(bytes);
                self.spill = Some(spill);
            } else {
                self.overflow = true;
            }
            return;
        }
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.ptr.add(self.position), bytes.len()) };
        self.position += bytes.len();
    }

    #[inline]
    pub fn put_bool(&mut self, value: bool) {
        self.put_bytes(&[value as u8]);
    }
    #[inline]
    pub fn put_u8(&mut self, value: u8) {
        self.put_bytes(&[value]);
    }
    #[inline]
    pub fn put_i32(&mut self, value: i32) {
        self.put_bytes(&value.to_le_bytes());
    }
    #[inline]
    pub fn put_i64(&mut self, value: i64) {
        self.put_bytes(&value.to_le_bytes());
    }
    #[inline]
    pub fn put_f32(&mut self, value: f32) {
        self.put_bytes(&value.to_le_bytes());
    }
    #[inline]
    pub fn put_f64(&mut self, value: f64) {
        self.put_bytes(&value.to_le_bytes());
    }

    /// A length or count prefix: an `i32`, as Expo writes it.
    #[inline]
    pub fn put_count(&mut self, count: usize) {
        assert!(count <= i32::MAX as usize, "Rexc: a length of {count} doesn't fit Expo's i32 prefix");
        self.put_i32(count as i32);
    }

    #[inline]
    pub fn put_str(&mut self, value: &str) {
        #[cfg(all(target_vendor = "apple", not(feature = "jvm")))]
        {
            self.put_count(value.len());
            self.put_bytes(value.as_bytes());
        }
        #[cfg(not(all(target_vendor = "apple", not(feature = "jvm"))))]
        {
            if value.is_ascii() {
                self.put_count(value.len());
                self.put_bytes(value.as_bytes());
            } else {
                let units = value.encode_utf16().count();
                assert!(
                    units <= i32::MAX as usize,
                    "Rexc: a string of {units} UTF-16 units doesn't fit Expo's i32 prefix",
                );
                self.put_i32(-(units as i32));
                if let Some(spill) = &mut self.spill {
                    spill.reserve(units * 2);
                }
                for unit in value.encode_utf16() {
                    self.put_bytes(&unit.to_le_bytes());
                }
            }
        }
    }
}

/// Decodes a buffered result or event payload.
pub struct Reader<'a> {
    data: &'a [u8],
    position: usize,
}

fn underflow() -> Error {
    Error::decode("the value ended early: the Rust bindings and the module disagree on its layout")
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data, position: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.data.len() - self.position
    }

    /// A length or count prefix, checked against the bytes left, so a corrupt count can't reserve memory.
    #[inline]
    pub fn count(&mut self) -> Result<usize> {
        let count = self.i32()?;
        if count < 0 || count as usize > self.remaining() {
            return Err(underflow());
        }
        Ok(count as usize)
    }

    #[inline]
    pub fn bytes(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self.position.checked_add(count).filter(|end| *end <= self.data.len()).ok_or_else(underflow)?;
        let bytes = &self.data[self.position..end];
        self.position = end;
        Ok(bytes)
    }

    #[inline]
    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.bytes(N)?.try_into().unwrap())
    }

    #[inline]
    pub fn bool(&mut self) -> Result<bool> {
        Ok(self.array::<1>()?[0] != 0)
    }
    #[inline]
    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.array()?))
    }
    #[inline]
    pub fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.array()?))
    }
    #[inline]
    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.array()?))
    }
    #[inline]
    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_le_bytes(self.array()?))
    }

    #[inline]
    pub fn string(&mut self) -> Result<String> {
        let prefix = self.i32()?;
        if prefix >= 0 {
            let bytes = self.bytes(prefix as usize)?;
            #[cfg(all(target_vendor = "apple", not(feature = "jvm")))]
            {
                return std::str::from_utf8(bytes)
                    .map(|s| s.to_owned())
                    .map_err(|_| Error::decode("a string was not valid UTF-8"));
            }
            #[cfg(not(all(target_vendor = "apple", not(feature = "jvm"))))]
            {
                if bytes.is_ascii() {
                    // SAFETY: ASCII bytes are always valid UTF-8.
                    return Ok(unsafe { String::from_utf8_unchecked(bytes.to_vec()) });
                }
                return Ok(bytes.iter().map(|b| *b as char).collect());
            }
        }
        let units = (-(prefix as i64)) as usize;
        let bytes = self.bytes(units.checked_mul(2).ok_or_else(underflow)?)?;
        let mut out = String::with_capacity(units);
        for res in char::decode_utf16(bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]))) {
            out.push(res.map_err(|_| Error::decode("a string was not valid UTF-16"))?);
        }
        Ok(out)
    }
}

pub trait Encode {
    fn encode(&self, out: &mut Writer);

    /// This value as a 64-bit slot, for a closure whose types are all primitives (the primitive closure path: a Kotlin
    /// `fun interface` of primitives, or a Swift closure of them): an integer or `bool` as its value, a float as its IEEE
    /// bits zero-extended, `()` as 0. `None` for every other type.
    #[inline]
    fn to_slot(&self) -> Option<i64> {
        None
    }

    /// A list of these: an `i32` count, then each. `u8` writes its bytes at once (Kotlin `ByteArray`).
    fn encode_slice(items: &[Self], out: &mut Writer)
    where
        Self: Sized,
    {
        out.put_count(items.len());
        for item in items {
            item.encode(out)
        }
    }
}

pub trait Decode: Sized {
    fn decode(input: &mut Reader<'_>) -> Result<Self>;

    /// A value from its 64-bit slot ([`Encode::to_slot`]'s encoding); `None` for a type that has no slot.
    #[inline]
    fn from_slot(_slot: i64) -> Option<Self> {
        None
    }

    /// A list of these, after its `i32` count. `u8` reads its bytes at once.
    #[inline]
    fn decode_vec(input: &mut Reader<'_>) -> Result<Vec<Self>> {
        let count = input.count()?;
        let mut out = Vec::with_capacity(count.min(1 << 16));
        for _ in 0..count {
            out.push(Self::decode(input)?);
        }
        Ok(out)
    }
}

impl<T: Encode + ?Sized> Encode for &T {
    fn encode(&self, out: &mut Writer) {
        (**self).encode(out)
    }
}

macro_rules! scalar {
    ($t:ty, $put:ident, $get:ident, |$v:ident| $to:expr, |$s:ident| $from:expr) => {
        impl Encode for $t {
            #[inline]
            fn encode(&self, out: &mut Writer) {
                out.$put(*self)
            }
            #[inline]
            fn to_slot(&self) -> Option<i64> {
                let $v = *self;
                Some($to)
            }
        }
        impl Decode for $t {
            #[inline]
            fn decode(input: &mut Reader<'_>) -> Result<Self> {
                input.$get()
            }
            #[inline]
            fn from_slot($s: i64) -> Option<Self> {
                Some($from)
            }
        }
    };
}

scalar!(bool, put_bool, bool, |v| v as i64, |s| s != 0);
scalar!(i32, put_i32, i32, |v| v as i64, |s| s as i32);
scalar!(i64, put_i64, i64, |v| v, |s| s);
scalar!(f32, put_f32, f32, |v| v.to_bits() as i64, |s| f32::from_bits(s as u32));
scalar!(f64, put_f64, f64, |v| v.to_bits() as i64, |s| f64::from_bits(s as u64));

/// The widths that only Swift modules use (Kotlin's are `Int` and `Long`).
macro_rules! fixed {
    ($($t:ty),*) => {$(
        impl Encode for $t {
            #[inline]
            fn encode(&self, out: &mut Writer) {
                out.put_bytes(&self.to_le_bytes())
            }
        }
        impl Decode for $t {
            #[inline]
            fn decode(input: &mut Reader<'_>) -> Result<Self> {
                Ok(<$t>::from_le_bytes(input.bytes(std::mem::size_of::<$t>())?.try_into().unwrap()))
            }
        }
    )*};
}

fixed!(i8, i16, u64);
#[cfg(all(target_vendor = "apple", not(feature = "jvm")))]
fixed!(u16, u32);

/// Unsigned integers on Android, where Kotlin has none that cross: a `u16` crosses as Kotlin's `Int` and a `u32` as
/// its `Long` (as do `u8`, below), each holding every value of the type; rexc-codegen gives a Rust-declared type's
/// Kotlin those. A value outside the range, from Kotlin or JavaScript, fails to decode with `ERR_REXC_DECODE`.
#[cfg(not(all(target_vendor = "apple", not(feature = "jvm"))))]
macro_rules! widened {
    ($($t:ty => $wide:ty),*) => {$(
        impl Encode for $t {
            #[inline]
            fn encode(&self, out: &mut Writer) {
                <$wide>::from(*self).encode(out)
            }
        }
        impl Decode for $t {
            #[inline]
            fn decode(input: &mut Reader<'_>) -> Result<Self> {
                unsigned(<$wide>::decode(input)?)
            }
        }
    )*};
}

#[cfg(not(all(target_vendor = "apple", not(feature = "jvm"))))]
widened!(u16 => i32, u32 => i64);

/// `wide` as the unsigned `T`, or `ERR_REXC_DECODE` naming the value and the type.
#[cfg(not(all(target_vendor = "apple", not(feature = "jvm"))))]
fn unsigned<T: TryFrom<W>, W: std::fmt::Display + Copy>(wide: W) -> Result<T> {
    T::try_from(wide)
        .map_err(|_| crate::Error::decode(format!("{wide} is out of range for a Rust {}", std::any::type_name::<T>())))
}

impl Encode for str {
    fn encode(&self, out: &mut Writer) {
        out.put_str(self)
    }
}

impl Encode for String {
    fn encode(&self, out: &mut Writer) {
        out.put_str(self)
    }
}

impl Decode for String {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        input.string()
    }
}

impl Encode for () {
    fn encode(&self, _: &mut Writer) {}

    #[inline]
    fn to_slot(&self) -> Option<i64> {
        Some(0)
    }
}

impl Decode for () {
    fn decode(_: &mut Reader<'_>) -> Result<Self> {
        Ok(())
    }

    #[inline]
    fn from_slot(_: i64) -> Option<Self> {
        Some(())
    }
}

impl<T: Encode> Encode for Option<T> {
    fn encode(&self, out: &mut Writer) {
        match self {
            Some(value) => {
                out.put_bool(true);
                value.encode(out)
            }
            None => out.put_bool(false),
        }
    }
}

impl<T: Decode> Decode for Option<T> {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        if input.bool()? {
            Ok(Some(T::decode(input)?))
        } else {
            Ok(None)
        }
    }
}

impl<T: Encode> Encode for [T] {
    fn encode(&self, out: &mut Writer) {
        T::encode_slice(self, out)
    }
}

impl<T: Encode> Encode for Vec<T> {
    fn encode(&self, out: &mut Writer) {
        self.as_slice().encode(out)
    }
}

impl<T: Decode> Decode for Vec<T> {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        T::decode_vec(input)
    }
}

/// A byte: in a list, Kotlin's `ByteArray` (an `i32` count, then the raw bytes). On its own, Swift's `UInt8`, and on
/// Android Kotlin's `Int`, which holds every `u8` (as `u16`, above).
impl Encode for u8 {
    #[cfg(all(target_vendor = "apple", not(feature = "jvm")))]
    fn encode(&self, out: &mut Writer) {
        out.put_bytes(&[*self]);
    }
    #[cfg(not(all(target_vendor = "apple", not(feature = "jvm"))))]
    fn encode(&self, out: &mut Writer) {
        i32::from(*self).encode(out)
    }
    fn encode_slice(items: &[Self], out: &mut Writer) {
        out.put_count(items.len());
        out.put_bytes(items);
    }
}

impl Decode for u8 {
    #[cfg(all(target_vendor = "apple", not(feature = "jvm")))]
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(input.bytes(1)?[0])
    }
    #[cfg(not(all(target_vendor = "apple", not(feature = "jvm"))))]
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        unsigned(i32::decode(input)?)
    }
    fn decode_vec(input: &mut Reader<'_>) -> Result<Vec<Self>> {
        let count = input.count()?;
        Ok(input.bytes(count)?.to_vec())
    }
}

/// Kotlin's `Map<String, V>`: an `i32` count, then each key and value.
impl<V: Encode> Encode for std::collections::HashMap<String, V> {
    fn encode(&self, out: &mut Writer) {
        out.put_count(self.len());
        for (key, value) in self {
            key.encode(out);
            value.encode(out);
        }
    }
}

impl<V: Decode> Decode for std::collections::HashMap<String, V> {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let count = input.count()?;
        let mut map = std::collections::HashMap::with_capacity(count);
        for _ in 0..count {
            let key = String::decode(input)?;
            map.insert(key, V::decode(input)?);
        }
        Ok(map)
    }
}

/// Swift `URL`, as its absolute string.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Url(pub String);

impl Encode for Url {
    fn encode(&self, out: &mut Writer) {
        self.0.encode(out)
    }
}

impl Decode for Url {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Url(String::decode(input)?))
    }
}

/// Swift `Date`, as seconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Date(pub f64);

impl Encode for Date {
    fn encode(&self, out: &mut Writer) {
        self.0.encode(out)
    }
}

impl Decode for Date {
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Ok(Date(f64::decode(input)?))
    }
}

/// Decodes a whole buffer as one value: bytes left after it are an error, because the two sides disagree.
pub fn decode_all<T: Decode>(bytes: &[u8]) -> Result<T> {
    let mut reader = Reader::new(bytes);
    let value = T::decode(&mut reader)?;
    if reader.remaining() != 0 {
        return Err(Error::decode(format!("{} bytes left after the value", reader.remaining())));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// On Android `u8` and `u16` cross as Kotlin's `Int` and `u32` as its `Long`: every value round-trips, and a wider
    /// value from Kotlin is refused naming the type. A list of `u8` is still a `ByteArray`.
    #[cfg(not(all(target_vendor = "apple", not(feature = "jvm"))))]
    #[test]
    fn unsigned_integers_cross_android_as_the_signed_type_that_holds_them() {
        fn wire<T: Encode>(value: T) -> Vec<u8> {
            let mut out = Writer::new();
            value.encode(&mut out);
            out.into_bytes()
        }
        assert_eq!(wire(u8::MAX), wire(255i32));
        assert_eq!(wire(u16::MAX), wire(65_535i32));
        assert_eq!(wire(u32::MAX), wire(4_294_967_295i64));
        assert_eq!(decode_all::<u8>(&wire(255i32)).unwrap(), u8::MAX);
        assert_eq!(decode_all::<u16>(&wire(65_535i32)).unwrap(), u16::MAX);
        assert_eq!(decode_all::<u32>(&wire(4_294_967_295i64)).unwrap(), u32::MAX);
        assert_eq!(decode_all::<Option<u16>>(&wire(Some(7u16))).unwrap(), Some(7));
        let refused = decode_all::<u8>(&wire(256i32)).unwrap_err();
        assert_eq!(
            (refused.code.as_str(), refused.message.as_str()),
            ("ERR_REXC_DECODE", "256 is out of range for a Rust u8")
        );
        assert_eq!(decode_all::<u16>(&wire(-1i32)).unwrap_err().message, "-1 is out of range for a Rust u16");
        assert_eq!(
            decode_all::<u32>(&wire(1i64 << 32)).unwrap_err().message,
            "4294967296 is out of range for a Rust u32"
        );
        assert_eq!(wire(vec![1u8, 2]), wire(&[1u8, 2][..]), "a list of u8 is still its bytes");
        assert_eq!(wire(vec![1u8, 2]).len(), 4 + 2);
    }

    #[test]
    fn primitives_cross_as_slots_and_other_types_do_not() {
        fn slot<T: Encode + Decode + PartialEq + std::fmt::Debug>(value: T) -> i64 {
            let slot = value.to_slot().expect("a primitive has a slot");
            assert_eq!(T::from_slot(slot), Some(value));
            slot
        }
        assert_eq!(slot(true), 1);
        assert_eq!(slot(-7i32), -7);
        assert_eq!(slot(i64::MIN), i64::MIN);
        // Floats as their bits, zero-extended: a negative zero and a NaN keep theirs.
        assert_eq!(slot(-0.0f32), 0x8000_0000);
        assert_eq!(slot(-0.0f64), i64::MIN);
        assert_eq!(f32::from_slot(f32::NAN.to_bits() as i64).map(f32::to_bits), Some(f32::NAN.to_bits()));
        assert_eq!(slot(()), 0);
        assert_eq!(String::new().to_slot(), None);
        assert_eq!(String::from_slot(0), None);

        use crate::closure::Args;
        let mut slots = [0i64; crate::MAX_CLOSURE_ARGUMENTS];
        slots[..5].copy_from_slice(&[-3, 5, 1.5f32.to_bits() as i64, 2.25f64.to_bits() as i64, 1]);
        assert_eq!(<(i32, i64, f32, f64, bool)>::from_slots(&slots), Some((-3, 5, 1.5, 2.25, true)));
        assert_eq!(<(i32, String)>::from_slots(&slots), None);
    }

    fn round_trip<T: Encode + Decode + PartialEq + std::fmt::Debug>(value: T) -> Vec<u8> {
        let mut writer = Writer::new();
        value.encode(&mut writer);
        let bytes = writer.into_bytes();
        assert_eq!(decode_all::<T>(&bytes).unwrap(), value);
        // The fixed-buffer writer that Android's calls use writes the same bytes.
        let mut buffer = vec![0u8; 256];
        let mut fixed = Writer::into_vec(&mut buffer);
        value.encode(&mut fixed);
        assert!(!fixed.overflowed());
        assert_eq!(fixed.bytes(), &bytes[..]);
        bytes
    }

    #[test]
    fn scalars_are_little_endian() {
        assert_eq!(round_trip(1i32), vec![1, 0, 0, 0]);
        assert_eq!(round_trip(true), vec![1]);
        assert_eq!(round_trip(2.0f64), 2.0f64.to_le_bytes().to_vec());
        assert_eq!(round_trip(-2i8), vec![0xfe]);
        #[cfg(all(target_vendor = "apple", not(feature = "jvm")))]
        assert_eq!(round_trip(0x0102u16), vec![2, 1]);
        #[cfg(not(all(target_vendor = "apple", not(feature = "jvm"))))]
        assert_eq!(round_trip(0x0102u16), vec![2, 1, 0, 0], "Kotlin's Int");
        assert_eq!(round_trip(u64::MAX), vec![0xff; 8]);
    }

    #[test]
    fn strings_use_ascii_or_utf16() {
        assert_eq!(round_trip("Rexc".to_owned()), vec![4, 0, 0, 0, b'R', b'e', b'x', b'c']);
        #[cfg(all(target_vendor = "apple", not(feature = "jvm")))]
        assert_eq!(round_trip("é".to_owned()), vec![2, 0, 0, 0, 0xc3, 0xa9]);
        #[cfg(not(all(target_vendor = "apple", not(feature = "jvm"))))]
        assert_eq!(round_trip("é".to_owned()), vec![0xff, 0xff, 0xff, 0xff, 0xe9, 0x00]);
        assert_eq!(round_trip(Url("https://x".into()))[0], 9);
    }

    #[test]
    fn options_lists_bytes_and_maps() {
        assert_eq!(round_trip(Some(7i32)), vec![1, 7, 0, 0, 0]);
        assert_eq!(round_trip(None::<i32>), vec![0]);
        assert_eq!(round_trip(vec![1i32, 2]), vec![2, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(round_trip(vec![1u8, 2]), vec![2, 0, 0, 0, 1, 2]);
        assert_eq!(round_trip(HashMap::from([("k".to_string(), true)])), vec![1, 0, 0, 0, 1, 0, 0, 0, b'k', 1]);
    }

    #[test]
    fn any_nonzero_presence_byte_is_present() {
        assert_eq!(decode_all::<Option<bool>>(&[2, 1]).unwrap(), Some(true));
    }

    /// The bytes Swift's codec writes for the same values (`rexc-apple/Tests/RexcCoreTests/CodecTests.swift`).
    #[test]
    fn the_golden_bytes_of_both_platforms() {
        #[cfg(all(target_vendor = "apple", not(feature = "jvm")))]
        let golden = "0700000005000000706c61696e01000000000000f83f00000000000000c00a00000068c3a96c6c6f20e29c93\
                      020000000100000000000000feffffffffffffff000100000000000000000008400000000000001040010000803e";
        #[cfg(not(all(target_vendor = "apple", not(feature = "jvm"))))]
        let golden = "0700000005000000706c61696e01000000000000f83f00000000000000c0f9ffffff6800e9006c006c006f0020001327\
                      020000000100000000000000feffffffffffffff000100000000000000000008400000000000001040010000803e";
        let golden: Vec<u8> =
            (0..golden.len()).step_by(2).map(|i| u8::from_str_radix(&golden[i..i + 2], 16).unwrap()).collect();
        let mut writer = Writer::new();
        7i32.encode(&mut writer);
        "plain".encode(&mut writer);
        Some((1.5f64, -2.0f64)).map(|(x, y)| {
            true.encode(&mut writer);
            x.encode(&mut writer);
            y.encode(&mut writer);
        });
        "héllo ✓".encode(&mut writer);
        vec![1i64, -2].encode(&mut writer);
        None::<String>.encode(&mut writer);
        1i32.encode(&mut writer);
        3.0f64.encode(&mut writer);
        4.0f64.encode(&mut writer);
        true.encode(&mut writer);
        0.25f32.encode(&mut writer);
        assert_eq!(writer.into_bytes(), golden);
    }

    #[test]
    fn a_short_value_or_a_huge_count_is_an_error_not_a_crash() {
        let error = Vec::<i64>::decode(&mut Reader::new(&[5, 0, 0, 0, 1])).unwrap_err();
        assert_eq!(error.code, "ERR_REXC_DECODE");
        assert!(Vec::<u8>::decode(&mut Reader::new(&[0xff, 0xff, 0xff, 0x7f, 1])).is_err());
        assert!(decode_all::<i32>(&[1, 0, 0, 0, 9]).is_err());
    }

    #[test]
    fn a_spilling_writer_moves_to_the_heap_past_its_buffer() {
        let mut buffer = vec![0u8; 4];
        let mut writer = unsafe { Writer::spilling(buffer.as_mut_ptr(), buffer.len()) };
        "longer than four".encode(&mut writer);
        assert_eq!(writer.spilled().map(|s| s.len()), Some(20));
    }
}
