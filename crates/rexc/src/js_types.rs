//! Cross-platform JavaScript-faithful value types:
//!
//! - [`JsOption<T>`]: three-state optional distinguishing `undefined` from `null`.
//! - [`OrderedMap<V>`]: insertion-ordered string-keyed map preserving key order and `"__proto__"`.
//! - [`JsonValue`]: arbitrary JSON value preserving `undefined` vs `null`, insertion order, and `"__proto__"`.

use crate::codec::{Decode, Encode, Reader, Writer};
use crate::wire::{Text, Wire};
use crate::{Error, Result};
use std::ops::Deref;

/// Three-state optional matching JavaScript's `T | null | undefined`.
///
/// Unlike `Option<T>` (which collapses `undefined` and `null` together), `JsOption<T>` keeps
/// `Undefined` (absent / leave unchanged) distinct from `Null` (explicit reset / null) and
/// `Value(T)`.
///
/// Wire format (Expo binary codec): one tag byte (`0` = `Undefined`, `1` = `Null`, `2` = `Value`)
/// followed by the encoded `T` when the tag is `2`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JsOption<T> {
    #[default]
    Undefined,
    Null,
    Value(T),
}

impl<T> JsOption<T> {
    #[inline]
    pub fn is_undefined(&self) -> bool {
        matches!(self, Self::Undefined)
    }

    #[inline]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    #[inline]
    pub fn is_value(&self) -> bool {
        matches!(self, Self::Value(_))
    }

    #[inline]
    pub fn as_ref(&self) -> JsOption<&T> {
        match self {
            Self::Undefined => JsOption::Undefined,
            Self::Null => JsOption::Null,
            Self::Value(v) => JsOption::Value(v),
        }
    }

    #[inline]
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> JsOption<U> {
        match self {
            Self::Undefined => JsOption::Undefined,
            Self::Null => JsOption::Null,
            Self::Value(v) => JsOption::Value(f(v)),
        }
    }

    #[inline]
    pub fn into_option(self) -> Option<T> {
        match self {
            Self::Value(v) => Some(v),
            Self::Undefined | Self::Null => None,
        }
    }

    #[inline]
    pub fn from_option(value: Option<T>) -> Self {
        match value {
            Some(v) => Self::Value(v),
            None => Self::Null,
        }
    }

    #[inline]
    pub fn unwrap_or(self, default: T) -> T {
        match self {
            Self::Value(v) => v,
            Self::Undefined | Self::Null => default,
        }
    }
}

impl<T> From<T> for JsOption<T> {
    #[inline]
    fn from(value: T) -> Self {
        Self::Value(value)
    }
}

impl<T: Wire> Wire for JsOption<T> {
    fn write(text: &mut Text) {
        text.push("jsOption<");
        T::write(text);
        text.push(">");
    }
}

impl<T: Encode> Encode for JsOption<T> {
    #[inline]
    fn encode(&self, out: &mut Writer) {
        match self {
            Self::Undefined => out.put_u8(0),
            Self::Null => out.put_u8(1),
            Self::Value(v) => {
                out.put_u8(2);
                v.encode(out);
            }
        }
    }
}

impl<T: Decode> Decode for JsOption<T> {
    const MIN_WIRE_SIZE: usize = 1;

    #[inline]
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        match input.bytes(1)?[0] {
            0 => Ok(Self::Undefined),
            1 => Ok(Self::Null),
            2 => Ok(Self::Value(T::decode(input)?)),
            tag => Err(Error::decode(format!("invalid JsOption tag {tag}"))),
        }
    }
}

/// An insertion-ordered string-keyed map.
///
/// Unlike `HashMap<String, V>`, `OrderedMap<V>` preserves entry order across every target
/// (Rust, TypeScript, Node, Web, Kotlin, Swift) and safely handles keys like `"__proto__"`.
///
/// Wire format (Expo binary codec): same as `HashMap<String, V>` — an `i32` count followed by
/// `(String, V)` pairs in exact insertion order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderedMap<V>(Vec<(String, V)>);

impl<V> Default for OrderedMap<V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<V> Deref for OrderedMap<V> {
    type Target = [(String, V)];

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<V> OrderedMap<V> {
    #[inline]
    pub fn new() -> Self {
        Self(Vec::new())
    }

    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self(Vec::with_capacity(capacity))
    }

    #[inline]
    pub fn from_vec(entries: Vec<(String, V)>) -> Self {
        Self(entries)
    }

    #[inline]
    pub fn into_vec(self) -> Vec<(String, V)> {
        self.0
    }

    #[inline]
    pub fn as_slice(&self) -> &[(String, V)] {
        &self.0
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[inline]
    pub fn get(&self, key: &str) -> Option<&V> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    #[inline]
    pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.0.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    #[inline]
    pub fn contains_key(&self, key: &str) -> bool {
        self.0.iter().any(|(k, _)| k == key)
    }

    /// Inserts `(key, value)`. If `key` already exists, replaces its value in place (keeping its
    /// original position) and returns the previous value.
    pub fn insert(&mut self, key: String, value: V) -> Option<V> {
        if let Some((_, existing)) = self.0.iter_mut().find(|(k, _)| k == &key) {
            Some(std::mem::replace(existing, value))
        } else {
            self.0.push((key, value));
            None
        }
    }

    /// Removes `key` while preserving the order of all remaining entries.
    pub fn remove(&mut self, key: &str) -> Option<V> {
        let index = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(index).1)
    }

    #[inline]
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(k, _)| k.as_str())
    }

    #[inline]
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.0.iter().map(|(_, v)| v)
    }

    #[inline]
    pub fn iter(&self) -> std::slice::Iter<'_, (String, V)> {
        self.0.iter()
    }

    #[inline]
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, (String, V)> {
        self.0.iter_mut()
    }
}

impl<V> From<Vec<(String, V)>> for OrderedMap<V> {
    fn from(entries: Vec<(String, V)>) -> Self {
        Self::from_vec(entries)
    }
}

impl<V> From<OrderedMap<V>> for Vec<(String, V)> {
    fn from(map: OrderedMap<V>) -> Self {
        map.0
    }
}

impl<V> FromIterator<(String, V)> for OrderedMap<V> {
    fn from_iter<I: IntoIterator<Item = (String, V)>>(iter: I) -> Self {
        let mut map = Self::new();
        for (k, v) in iter {
            map.insert(k, v);
        }
        map
    }
}

impl<V> IntoIterator for OrderedMap<V> {
    type Item = (String, V);
    type IntoIter = std::vec::IntoIter<(String, V)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a, V> IntoIterator for &'a OrderedMap<V> {
    type Item = &'a (String, V);
    type IntoIter = std::slice::Iter<'a, (String, V)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<V: Wire> Wire for OrderedMap<V> {
    fn write(text: &mut Text) {
        text.push("{ordered:");
        V::write(text);
        text.push("}");
    }
}

impl<V: Encode> Encode for OrderedMap<V> {
    #[inline]
    fn encode(&self, out: &mut Writer) {
        out.put_count(self.0.len());
        for (key, value) in &self.0 {
            key.encode(out);
            value.encode(out);
        }
    }
}

impl<V: Decode> Decode for OrderedMap<V> {
    const MIN_WIRE_SIZE: usize = 4;

    #[inline]
    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        let count = input.count()?;
        let cap = count.min(input.remaining() / (String::MIN_WIRE_SIZE + V::MIN_WIRE_SIZE).max(1));
        let mut entries = Vec::with_capacity(cap);
        for _ in 0..count {
            let key = String::decode(input)?;
            let value = V::decode(input)?;
            entries.push((key, value));
        }
        Ok(Self(entries))
    }
}

/// Arbitrary JSON-compatible value preserving `Undefined` vs `Null`, object key insertion order,
/// and `"__proto__"` keys across every Rexc target.
///
/// Wire format (Expo binary codec): one tag byte (`0` = `Undefined`, `1` = `Null`, `2` = `Bool`,
/// `3` = `Number`, `4` = `String`, `5` = `Array`, `6` = `Object`) followed by the payload.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum JsonValue {
    #[default]
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(OrderedMap<JsonValue>),
}

const MAX_JSON_DEPTH: usize = 128;

impl JsonValue {
    #[inline]
    pub fn is_undefined(&self) -> bool {
        matches!(self, Self::Undefined)
    }

    #[inline]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    #[inline]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    #[inline]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(v) => Some(*v),
            _ => None,
        }
    }

    #[inline]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(v) => Some(v.as_str()),
            _ => None,
        }
    }

    #[inline]
    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    #[inline]
    pub fn as_object(&self) -> Option<&OrderedMap<JsonValue>> {
        match self {
            Self::Object(v) => Some(v),
            _ => None,
        }
    }

    fn decode_depth(input: &mut Reader<'_>, depth: usize) -> Result<Self> {
        if depth > MAX_JSON_DEPTH {
            return Err(Error::decode("JsonValue nesting exceeds maximum depth"));
        }
        match input.bytes(1)?[0] {
            0 => Ok(Self::Undefined),
            1 => Ok(Self::Null),
            2 => Ok(Self::Bool(bool::decode(input)?)),
            3 => Ok(Self::Number(f64::decode(input)?)),
            4 => Ok(Self::String(String::decode(input)?)),
            5 => {
                let count = input.count()?;
                let cap = count.min(input.remaining());
                let mut items = Vec::with_capacity(cap);
                for _ in 0..count {
                    items.push(Self::decode_depth(input, depth + 1)?);
                }
                Ok(Self::Array(items))
            }
            6 => {
                let count = input.count()?;
                let cap = count.min(input.remaining() / (String::MIN_WIRE_SIZE + 1));
                let mut entries = Vec::with_capacity(cap);
                for _ in 0..count {
                    let key = String::decode(input)?;
                    let value = Self::decode_depth(input, depth + 1)?;
                    entries.push((key, value));
                }
                Ok(Self::Object(OrderedMap(entries)))
            }
            tag => Err(Error::decode(format!("invalid JsonValue tag {tag}"))),
        }
    }
}

impl Wire for JsonValue {
    fn write(text: &mut Text) {
        text.push("json");
    }
}

impl Encode for JsonValue {
    fn encode(&self, out: &mut Writer) {
        match self {
            Self::Undefined => out.put_u8(0),
            Self::Null => out.put_u8(1),
            Self::Bool(v) => {
                out.put_u8(2);
                v.encode(out);
            }
            Self::Number(v) => {
                out.put_u8(3);
                v.encode(out);
            }
            Self::String(v) => {
                out.put_u8(4);
                v.encode(out);
            }
            Self::Array(items) => {
                out.put_u8(5);
                out.put_count(items.len());
                for item in items {
                    item.encode(out);
                }
            }
            Self::Object(map) => {
                out.put_u8(6);
                map.encode(out);
            }
        }
    }
}

impl Decode for JsonValue {
    const MIN_WIRE_SIZE: usize = 1;

    fn decode(input: &mut Reader<'_>) -> Result<Self> {
        Self::decode_depth(input, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::decode_all;

    fn roundtrip<T: Encode + Decode + PartialEq + std::fmt::Debug>(value: T) {
        let mut out = Writer::new();
        value.encode(&mut out);
        let decoded: T = decode_all(&out.into_bytes()).unwrap();
        assert_eq!(decoded, value);
    }

    #[test]
    fn js_option_wire_and_codec() {
        assert_eq!(Text::of::<JsOption<i32>>(), "jsOption<i32>");
        roundtrip(JsOption::<i32>::Undefined);
        roundtrip(JsOption::<i32>::Null);
        roundtrip(JsOption::Value(42));
        assert_eq!(JsOption::<i32>::Undefined.into_option(), None);
        assert_eq!(JsOption::<i32>::Null.into_option(), None);
        assert_eq!(JsOption::Value(7).into_option(), Some(7));
    }

    #[test]
    fn ordered_map_preserves_insertion_order_and_proto() {
        assert_eq!(Text::of::<OrderedMap<i32>>(), "{ordered:i32}");
        let mut map = OrderedMap::new();
        map.insert("z".into(), 1);
        map.insert("__proto__".into(), 2);
        map.insert("0".into(), 3);
        map.insert("a".into(), 4);
        assert_eq!(map.insert("__proto__".into(), 20), Some(2));
        assert_eq!(map.keys().collect::<Vec<_>>(), vec!["z", "__proto__", "0", "a"]);
        roundtrip(map);
    }

    #[test]
    fn json_value_roundtrip() {
        assert_eq!(Text::of::<JsonValue>(), "json");
        let mut obj = OrderedMap::new();
        obj.insert("u".into(), JsonValue::Undefined);
        obj.insert("n".into(), JsonValue::Null);
        obj.insert("__proto__".into(), JsonValue::Bool(true));
        obj.insert("x".into(), JsonValue::Number(1.5));
        obj.insert("s".into(), JsonValue::String("hi".into()));
        obj.insert("arr".into(), JsonValue::Array(vec![JsonValue::Undefined, JsonValue::Null]));
        roundtrip(JsonValue::Object(obj));
    }
}
