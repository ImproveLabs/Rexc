//! A JavaScript record can contain an object handle several records deep.
//! Derive the binary traits only when all fields have a binary representation.
//! An associated type keeps this bound generic until the caller asks for a
//! codec, so a JS-only record does not need to implement any binary traits.
use crate::{wire::Text, Decode, Encode, Reader, Result, Wire, Writer};

pub trait Fields {
    type Codec;
}
impl<T> Fields for T {
    type Codec = ();
}

pub trait Field<T> {
    const WIRE_SIZE: Option<usize>;
    const IS_CONTIGUOUS_LE_POD: bool;
    fn encode(value: &T, out: &mut Writer);
    fn decode(input: &mut Reader<'_>) -> Result<T>;
    fn write(text: &mut Text);
}
impl<T: Encode + Decode + Wire> Field<T> for () {
    const WIRE_SIZE: Option<usize> = <T as Encode>::WIRE_SIZE;
    const IS_CONTIGUOUS_LE_POD: bool = <T as Encode>::IS_CONTIGUOUS_LE_POD && <T as Decode>::IS_CONTIGUOUS_LE_POD;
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
