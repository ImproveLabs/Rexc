//! Plain JavaScript values at the wasm boundary (no TypeScript codec).

#[cfg(target_arch = "wasm32")]
use crate::{Error, Result};
#[cfg(target_arch = "wasm32")]
pub use js_sys::{Array, Object};
use js_sys::{BigInt, Uint8Array};
#[cfg(target_arch = "wasm32")]
use std::collections::HashMap;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;
pub use wasm_bindgen::JsValue;

#[cfg(target_arch = "wasm32")]
fn bad_arg(message: impl Into<String>) -> Error {
    Error::new("ERR_REXC_ARGUMENT", message)
}

#[cfg(target_arch = "wasm32")]
pub fn read_i32(value: &JsValue) -> Result<i32> {
    read_i64(value).and_then(|n| i32::try_from(n).map_err(|_| bad_arg("i32 out of range")))
}

#[cfg(target_arch = "wasm32")]
pub fn read_i8(value: &JsValue) -> Result<i8> {
    read_i32(value).and_then(|n| i8::try_from(n).map_err(|_| bad_arg("i8 out of range")))
}

#[cfg(target_arch = "wasm32")]
pub fn read_i16(value: &JsValue) -> Result<i16> {
    read_i32(value).and_then(|n| i16::try_from(n).map_err(|_| bad_arg("i16 out of range")))
}

#[cfg(target_arch = "wasm32")]
fn js_kind(value: &JsValue) -> &'static str {
    if value.is_undefined() {
        "undefined"
    } else if value.is_null() {
        "null"
    } else if value.as_bool().is_some() {
        "boolean"
    } else if value.as_f64().is_some() {
        "number"
    } else if value.as_string().is_some() {
        "string"
    } else if value.dyn_ref::<BigInt>().is_some() {
        "bigint"
    } else if value.is_object() {
        "object"
    } else {
        "symbol"
    }
}

#[cfg(target_arch = "wasm32")]
pub fn read_i64(value: &JsValue) -> Result<i64> {
    let Some(n) = value.as_f64() else {
        return Err(bad_arg(format!("expected i64, got {}", js_kind(value))));
    };
    if n >= i64::MIN as f64 && n < (i64::MAX as f64 + 1.) && n.trunc() == n {
        Ok(n as i64)
    } else {
        Err(bad_arg(format!("expected i64, got {n}")))
    }
}

#[cfg(target_arch = "wasm32")]
pub fn read_u8(value: &JsValue) -> Result<u8> {
    read_i32(value).and_then(|n| u8::try_from(n).map_err(|_| bad_arg("u8 out of range")))
}

#[cfg(target_arch = "wasm32")]
pub fn read_u16(value: &JsValue) -> Result<u16> {
    read_i32(value).and_then(|n| u16::try_from(n).map_err(|_| bad_arg("u16 out of range")))
}

#[cfg(target_arch = "wasm32")]
pub fn read_u32(value: &JsValue) -> Result<u32> {
    read_i64(value).and_then(|n| u32::try_from(n).map_err(|_| bad_arg("u32 out of range")))
}

#[cfg(target_arch = "wasm32")]
pub fn read_u64(value: &JsValue) -> Result<u64> {
    if let Some(n) = value.as_f64() {
        if (0.0..(u64::MAX as f64)).contains(&n) && n.trunc() == n {
            return Ok(n as u64);
        }
    }
    let Some(bigint) = value.dyn_ref::<BigInt>() else {
        return Err(bad_arg("expected a bigint or number"));
    };
    u64::try_from(bigint.clone()).map_err(|_| bad_arg("expected a bigint or number"))
}

#[cfg(target_arch = "wasm32")]
pub fn read_bool(value: &JsValue) -> Result<bool> {
    value.as_bool().ok_or_else(|| bad_arg("expected a boolean"))
}

#[cfg(target_arch = "wasm32")]
pub fn read_f32(value: &JsValue) -> Result<f32> {
    read_f64(value).map(|n| n as f32)
}

#[cfg(target_arch = "wasm32")]
pub fn read_f64(value: &JsValue) -> Result<f64> {
    value.as_f64().ok_or_else(|| bad_arg("expected a number"))
}

#[cfg(target_arch = "wasm32")]
pub fn read_string(value: &JsValue) -> Result<String> {
    value.as_string().ok_or_else(|| bad_arg("expected a string"))
}

#[cfg(target_arch = "wasm32")]
pub fn read_bytes(value: &JsValue) -> Result<Vec<u8>> {
    value.dyn_ref::<Uint8Array>().map(Uint8Array::to_vec).ok_or_else(|| bad_arg("expected Uint8Array"))
}

#[cfg(target_arch = "wasm32")]
pub fn read_date(value: &JsValue) -> Result<crate::Date> {
    let date = value.dyn_ref::<js_sys::Date>().ok_or_else(|| bad_arg("expected a Date"))?;
    let millis = date.get_time();
    if !millis.is_finite() {
        return Err(bad_arg("invalid Date"));
    }
    Ok(crate::Date(millis / 1000.0))
}

#[cfg(target_arch = "wasm32")]
pub fn read_optional<T>(value: &JsValue, read: impl FnOnce(&JsValue) -> Result<T>) -> Result<Option<T>> {
    if value.is_null() || value.is_undefined() {
        return Ok(None);
    }
    Ok(Some(read(value)?))
}

#[cfg(target_arch = "wasm32")]
pub fn read_list<T>(value: &JsValue, read: impl Fn(&JsValue) -> Result<T>) -> Result<Vec<T>> {
    let array = value.dyn_ref::<Array>().ok_or_else(|| bad_arg("expected an array"))?;
    let mut out = Vec::with_capacity(array.length().min(1024) as usize);
    for index in 0..array.length() {
        out.push(read(&array.get(index))?);
    }
    Ok(out)
}

#[cfg(target_arch = "wasm32")]
pub fn write_i32(value: i32) -> JsValue {
    JsValue::from(value)
}

#[cfg(target_arch = "wasm32")]
pub fn write_i8(value: i8) -> JsValue {
    write_i32(value as i32)
}

#[cfg(target_arch = "wasm32")]
pub fn write_i16(value: i16) -> JsValue {
    write_i32(value as i32)
}

#[cfg(target_arch = "wasm32")]
pub fn write_i64(value: i64) -> JsValue {
    JsValue::from(value as f64)
}

#[cfg(target_arch = "wasm32")]
pub fn write_u8(value: u8) -> JsValue {
    write_i32(value as i32)
}

#[cfg(target_arch = "wasm32")]
pub fn write_u16(value: u16) -> JsValue {
    write_i32(value as i32)
}

#[cfg(target_arch = "wasm32")]
pub fn write_u32(value: u32) -> JsValue {
    JsValue::from(value as f64)
}

#[cfg(target_arch = "wasm32")]
pub fn write_u64(value: u64) -> JsValue {
    JsValue::from(BigInt::from(value))
}

#[cfg(target_arch = "wasm32")]
pub fn write_bool(value: bool) -> JsValue {
    JsValue::from(value)
}

#[cfg(target_arch = "wasm32")]
pub fn write_f32(value: f32) -> JsValue {
    write_f64(value as f64)
}

#[cfg(target_arch = "wasm32")]
pub fn write_f64(value: f64) -> JsValue {
    JsValue::from(value)
}

#[cfg(target_arch = "wasm32")]
pub fn write_string(value: &str) -> JsValue {
    JsValue::from_str(value)
}

#[cfg(target_arch = "wasm32")]
pub fn write_bytes(value: &[u8]) -> JsValue {
    Uint8Array::from(value).into()
}

#[cfg(target_arch = "wasm32")]
pub fn write_date(value: crate::Date) -> JsValue {
    js_sys::Date::new(&JsValue::from(value.0 * 1000.0)).into()
}

#[cfg(target_arch = "wasm32")]
pub fn write_unit() -> JsValue {
    JsValue::UNDEFINED
}

#[cfg(target_arch = "wasm32")]
pub fn write_optional<T>(value: &Option<T>, write: impl Fn(&T) -> JsValue) -> JsValue {
    match value {
        Some(inner) => write(inner),
        None => JsValue::NULL,
    }
}

#[cfg(target_arch = "wasm32")]
pub fn write_list<T>(values: &[T], write: impl Fn(&T) -> JsValue) -> JsValue {
    let array = Array::new();
    for value in values {
        array.push(&write(value));
    }
    array.into()
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static FIELD_NAMES: std::cell::RefCell<HashMap<&'static str, &'static JsValue>> =
        std::cell::RefCell::new(HashMap::new());
}

/// A declared field's name as a JavaScript string, made once for the life of the page. Only for names the code declares:
/// a key of a dictionary or of JSON is read with [`item_get`].
#[cfg(target_arch = "wasm32")]
fn field_name(name: &'static str) -> &'static JsValue {
    FIELD_NAMES
        .with_borrow_mut(|names| *names.entry(name).or_insert_with(|| Box::leak(Box::new(JsValue::from_str(name)))))
}

/// Test hook: the names [`field_name`] keeps.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn rexc_web_field_name_count() -> usize {
    FIELD_NAMES.with(|names| names.borrow().len())
}

/// Reads a declared field.
#[cfg(target_arch = "wasm32")]
pub fn object_get(obj: &Object, key: &'static str) -> Result<JsValue> {
    js_sys::Reflect::get(obj, field_name(key)).map_err(|error| bad_arg(format!("property {key}: {error:?}")))
}

/// Reads an entry by the key `Object.keys` returned.
#[cfg(target_arch = "wasm32")]
fn item_get(obj: &Object, key: &JsValue) -> Result<JsValue> {
    js_sys::Reflect::get(obj, key).map_err(|error| bad_arg(format!("property {key:?}: {error:?}")))
}

#[cfg(target_arch = "wasm32")]
pub fn as_object(value: &JsValue) -> Result<Object> {
    thread_local! {
        static OBJECT_PROTO: Object = Object::get_prototype_of(&Object::new());
    }
    // instanceof Object excludes valid Object.create(null) dictionaries.
    if !value.is_object() {
        return Err(bad_arg("expected an object"));
    }
    let object = value.unchecked_ref::<Object>();
    // Object.keys(Map) and Object.keys(Date) would silently yield empty dictionaries.
    let prototype = js_sys::Reflect::get_prototype_of(object).map_err(|_| bad_arg("invalid object prototype"))?;
    if !prototype.is_null() && OBJECT_PROTO.with(|proto| prototype != *proto) {
        return Err(bad_arg("expected a plain object"));
    }
    Ok(object.clone())
}

/// Values that cross the wasm↔JavaScript boundary as ordinary JS values.
#[cfg(target_arch = "wasm32")]
pub trait JsArg: Sized {
    fn from_js(value: &JsValue) -> Result<Self>;
    fn to_js_value(&self) -> JsValue;
    fn into_js(self) -> JsValue {
        self.to_js_value()
    }

    // Rust exports have internally tagged unions, including in nested containers.
    fn from_export(value: &JsValue) -> Result<Self> {
        Self::from_js(value)
    }
    fn to_export(&self) -> Result<JsValue> {
        Ok(self.to_js_value())
    }
    fn from_export_list(value: &JsValue) -> Result<Vec<Self>> {
        read_list(value, Self::from_export)
    }
    fn export_list(values: &[Self]) -> Result<JsValue> {
        let array = Array::new();
        for value in values {
            array.push(&value.to_export()?);
        }
        Ok(array.into())
    }

    // u8 overrides the list form so bytes stay Uint8Array at every nesting level.
    fn from_list(value: &JsValue) -> Result<Vec<Self>> {
        read_list(value, Self::from_js)
    }
    fn list_to_js(values: &[Self]) -> JsValue {
        write_list(values, Self::to_js_value)
    }
}

/// An owned object result transfers ownership to the handle store. Other values
/// use the same borrowed export codec as fields inside records and unions.
pub trait ExportResult {
    fn into_result(self) -> Result<JsValue>;
}

impl<T: JsArg> ExportResult for T {
    fn into_result(self) -> Result<JsValue> {
        self.to_export()
    }
}

/// Borrowed or owned call arguments pushed into a `js_sys::Array` for platform invoke.
#[cfg(target_arch = "wasm32")]
pub trait IntoJsArg {
    fn into_js_arg(&self) -> JsValue;
}

#[cfg(target_arch = "wasm32")]
impl IntoJsArg for str {
    fn into_js_arg(&self) -> JsValue {
        write_string(self)
    }
}

#[cfg(target_arch = "wasm32")]
impl IntoJsArg for &str {
    fn into_js_arg(&self) -> JsValue {
        write_string(self)
    }
}

#[cfg(target_arch = "wasm32")]
impl<T: JsArg> IntoJsArg for T {
    fn into_js_arg(&self) -> JsValue {
        self.to_js_value()
    }
}

#[cfg(target_arch = "wasm32")]
impl<T: JsArg> IntoJsArg for &[T] {
    fn into_js_arg(&self) -> JsValue {
        T::list_to_js(self)
    }
}

#[cfg(target_arch = "wasm32")]
impl IntoJsArg for [u8] {
    fn into_js_arg(&self) -> JsValue {
        write_bytes(self)
    }
}

#[cfg(target_arch = "wasm32")]
impl<A: crate::closure::ClosureArgs, R> IntoJsArg for super::Closure<A, R> {
    fn into_js_arg(&self) -> JsValue {
        write_i32(self.js_id())
    }
}

#[cfg(target_arch = "wasm32")]
impl<A: crate::closure::ClosureArgs, R> IntoJsArg for &super::Closure<A, R> {
    fn into_js_arg(&self) -> JsValue {
        write_i32(self.js_id())
    }
}

#[cfg(target_arch = "wasm32")]
impl IntoJsArg for &super::RexcBuffer {
    fn into_js_arg(&self) -> JsValue {
        write_bytes(self.as_slice())
    }
}

#[cfg(target_arch = "wasm32")]
pub fn into_js_arg<T: IntoJsArg + ?Sized>(value: &T) -> JsValue {
    value.into_js_arg()
}

#[cfg(target_arch = "wasm32")]
macro_rules! js_scalar {
    ($ty:ty, $read:ident, $write:ident) => {
        impl JsArg for $ty {
            fn from_js(value: &JsValue) -> Result<Self> {
                $read(value)
            }
            fn to_js_value(&self) -> JsValue {
                $write(*self)
            }
        }
    };
}

#[cfg(target_arch = "wasm32")]
js_scalar!(i8, read_i8, write_i8);
#[cfg(target_arch = "wasm32")]
js_scalar!(i16, read_i16, write_i16);
#[cfg(target_arch = "wasm32")]
js_scalar!(i32, read_i32, write_i32);
#[cfg(target_arch = "wasm32")]
js_scalar!(i64, read_i64, write_i64);
#[cfg(target_arch = "wasm32")]
impl JsArg for u8 {
    fn from_js(value: &JsValue) -> Result<Self> {
        read_u8(value)
    }
    fn to_js_value(&self) -> JsValue {
        write_u8(*self)
    }
    fn from_export_list(value: &JsValue) -> Result<Vec<Self>> {
        read_bytes(value)
    }
    fn export_list(values: &[Self]) -> Result<JsValue> {
        Ok(write_bytes(values))
    }
    fn from_list(value: &JsValue) -> Result<Vec<Self>> {
        read_bytes(value)
    }
    fn list_to_js(values: &[Self]) -> JsValue {
        write_bytes(values)
    }
}
#[cfg(target_arch = "wasm32")]
js_scalar!(u16, read_u16, write_u16);
#[cfg(target_arch = "wasm32")]
js_scalar!(u32, read_u32, write_u32);
#[cfg(target_arch = "wasm32")]
js_scalar!(u64, read_u64, write_u64);
#[cfg(target_arch = "wasm32")]
js_scalar!(bool, read_bool, write_bool);
#[cfg(target_arch = "wasm32")]
js_scalar!(f32, read_f32, write_f32);
#[cfg(target_arch = "wasm32")]
js_scalar!(f64, read_f64, write_f64);

#[cfg(target_arch = "wasm32")]
impl JsArg for String {
    fn from_js(value: &JsValue) -> Result<Self> {
        read_string(value)
    }
    fn to_js_value(&self) -> JsValue {
        write_string(self)
    }
}

#[cfg(target_arch = "wasm32")]
impl JsArg for crate::Date {
    fn from_js(value: &JsValue) -> Result<Self> {
        read_date(value)
    }
    fn to_js_value(&self) -> JsValue {
        write_date(*self)
    }
}

#[cfg(target_arch = "wasm32")]
impl JsArg for () {
    fn from_js(value: &JsValue) -> Result<Self> {
        if value.is_undefined() || value.is_null() {
            Ok(())
        } else {
            Err(bad_arg("expected void"))
        }
    }
    fn to_js_value(&self) -> JsValue {
        write_unit()
    }
}

#[cfg(target_arch = "wasm32")]
impl<T: JsArg> JsArg for Option<T> {
    fn from_export(value: &JsValue) -> Result<Self> {
        read_optional(value, T::from_export)
    }
    fn to_export(&self) -> Result<JsValue> {
        Ok(self.as_ref().map(T::to_export).transpose()?.unwrap_or(JsValue::NULL))
    }
    fn from_js(value: &JsValue) -> Result<Self> {
        read_optional(value, T::from_js)
    }
    fn to_js_value(&self) -> JsValue {
        write_optional(self, T::to_js_value)
    }
}

#[cfg(target_arch = "wasm32")]
impl<T: JsArg> JsArg for Vec<T> {
    fn from_export(value: &JsValue) -> Result<Self> {
        T::from_export_list(value)
    }
    fn to_export(&self) -> Result<JsValue> {
        T::export_list(self)
    }
    fn from_js(value: &JsValue) -> Result<Self> {
        T::from_list(value)
    }
    fn to_js_value(&self) -> JsValue {
        T::list_to_js(self)
    }
}

impl JsArg for crate::Url {
    fn from_js(value: &JsValue) -> Result<Self> {
        read_string(value).map(crate::Url)
    }
    fn to_js_value(&self) -> JsValue {
        write_string(&self.0)
    }
}

impl JsArg for crate::ActivityId {
    fn from_js(value: &JsValue) -> Result<Self> {
        read_i32(value).map(crate::ActivityId)
    }
    fn to_js_value(&self) -> JsValue {
        write_i32(self.0)
    }
}

pub fn field<T: JsArg>(object: &Object, name: &'static str) -> Result<T> {
    read_field(object, name, T::from_js)
}

pub fn export_field<T: JsArg>(object: &Object, name: &'static str) -> Result<T> {
    read_field(object, name, T::from_export)
}

fn read_field<T>(object: &Object, name: &'static str, read: impl FnOnce(&JsValue) -> Result<T>) -> Result<T> {
    in_field(name, read(&object_get(object, name)?))
}

fn in_field<T>(name: &str, read: Result<T>) -> Result<T> {
    read.map_err(|mut error| {
        error.message = format!("{name}: {}", error.message);
        error
    })
}

#[wasm_bindgen]
extern "C" {
    /// An object Rexc made, whose fields are assigned (`object[name] = value`): `Reflect.set` would check each result and
    /// catch what cannot be thrown.
    type Fresh;
    #[wasm_bindgen(method, structural, indexing_setter)]
    fn assign(this: &Fresh, name: &JsValue, value: &JsValue);
}

/// Writes a declared field of an object made for it.
pub fn set(object: &Object, key: &'static str, value: JsValue) {
    object.unchecked_ref::<Fresh>().assign(field_name(key), &value);
}

fn read_map<T>(value: &JsValue, read: fn(&JsValue) -> Result<T>) -> Result<HashMap<String, T>> {
    let object = as_object(value)?;
    let mut out = HashMap::new();
    for key in Object::keys(&object).iter() {
        let value = item_get(&object, &key)?;
        let key = read_string(&key)?;
        let item = in_field(&key, read(&value))?;
        out.insert(key, item);
    }
    Ok(out)
}

fn write_map<T>(map: &HashMap<String, T>, write: fn(&T) -> Result<JsValue>) -> Result<JsValue> {
    // Define own properties even for a dictionary key named __proto__.
    let entries = Array::new();
    for (key, value) in map {
        entries.push(&Array::of2(&write_string(key), &write(value)?));
    }
    Object::from_entries(&entries).map(Into::into).map_err(|_| bad_arg("invalid dictionary entries"))
}

impl<T: JsArg> JsArg for HashMap<String, T> {
    fn from_js(value: &JsValue) -> Result<Self> {
        read_map(value, T::from_js)
    }
    fn to_js_value(&self) -> JsValue {
        write_map(self, |v| Ok(v.to_js_value())).expect("Rexc dictionary entries")
    }
    fn from_export(value: &JsValue) -> Result<Self> {
        read_map(value, T::from_export)
    }
    fn to_export(&self) -> Result<JsValue> {
        write_map(self, T::to_export)
    }
}

impl<T: JsArg> JsArg for crate::JsOption<T> {
    fn from_js(value: &JsValue) -> Result<Self> {
        if value.is_undefined() {
            Ok(crate::JsOption::Undefined)
        } else if value.is_null() {
            Ok(crate::JsOption::Null)
        } else {
            T::from_js(value).map(crate::JsOption::Value)
        }
    }
    fn to_js_value(&self) -> JsValue {
        match self {
            crate::JsOption::Undefined => JsValue::UNDEFINED,
            crate::JsOption::Null => JsValue::NULL,
            crate::JsOption::Value(v) => v.to_js_value(),
        }
    }
    fn from_export(value: &JsValue) -> Result<Self> {
        if value.is_undefined() {
            Ok(crate::JsOption::Undefined)
        } else if value.is_null() {
            Ok(crate::JsOption::Null)
        } else {
            T::from_export(value).map(crate::JsOption::Value)
        }
    }
    fn to_export(&self) -> Result<JsValue> {
        match self {
            crate::JsOption::Undefined => Ok(JsValue::UNDEFINED),
            crate::JsOption::Null => Ok(JsValue::NULL),
            crate::JsOption::Value(v) => v.to_export(),
        }
    }
}

fn read_ordered_map<T>(value: &JsValue, read: fn(&JsValue) -> Result<T>) -> Result<crate::OrderedMap<T>> {
    let object = as_object(value)?;
    let mut entries = Vec::new();
    for key in Object::keys(&object).iter() {
        let value = item_get(&object, &key)?;
        let key = read_string(&key)?;
        let item = in_field(&key, read(&value))?;
        entries.push((key, item));
    }
    Ok(crate::OrderedMap::from_vec(entries))
}

fn write_ordered_map<T>(map: &crate::OrderedMap<T>, write: fn(&T) -> Result<JsValue>) -> Result<JsValue> {
    // Define own properties even for a dictionary key named __proto__, preserving insertion order.
    let entries = Array::new();
    for (key, value) in map.iter() {
        entries.push(&Array::of2(&write_string(key), &write(value)?));
    }
    Object::from_entries(&entries).map(Into::into).map_err(|_| bad_arg("invalid ordered map entries"))
}

impl<T: JsArg> JsArg for crate::OrderedMap<T> {
    fn from_js(value: &JsValue) -> Result<Self> {
        read_ordered_map(value, T::from_js)
    }
    fn to_js_value(&self) -> JsValue {
        write_ordered_map(self, |v| Ok(v.to_js_value())).expect("Rexc ordered map entries")
    }
    fn from_export(value: &JsValue) -> Result<Self> {
        read_ordered_map(value, T::from_export)
    }
    fn to_export(&self) -> Result<JsValue> {
        write_ordered_map(self, T::to_export)
    }
}

fn read_json_value(value: &JsValue, depth: usize) -> Result<crate::JsonValue> {
    if depth > 128 {
        return Err(bad_arg("JsonValue nesting exceeds maximum depth"));
    }
    if value.is_undefined() {
        Ok(crate::JsonValue::Undefined)
    } else if value.is_null() {
        Ok(crate::JsonValue::Null)
    } else if let Some(b) = value.as_bool() {
        Ok(crate::JsonValue::Bool(b))
    } else if let Some(n) = value.as_f64() {
        Ok(crate::JsonValue::Number(n))
    } else if let Some(s) = value.as_string() {
        Ok(crate::JsonValue::String(s))
    } else if Array::is_array(value) {
        let array = Array::from(value);
        let mut items = Vec::with_capacity(array.length() as usize);
        for item in array.iter() {
            items.push(read_json_value(&item, depth + 1)?);
        }
        Ok(crate::JsonValue::Array(items))
    } else if value.is_object() {
        let object = Object::from(value.clone());
        let mut entries = Vec::new();
        for key in Object::keys(&object).iter() {
            let item = read_json_value(&item_get(&object, &key)?, depth + 1)?;
            entries.push((read_string(&key)?, item));
        }
        Ok(crate::JsonValue::Object(crate::OrderedMap::from_vec(entries)))
    } else {
        Err(bad_arg(format!("expected JSON value, got {}", js_kind(value))))
    }
}

fn write_json_value(value: &crate::JsonValue) -> Result<JsValue> {
    match value {
        crate::JsonValue::Undefined => Ok(JsValue::UNDEFINED),
        crate::JsonValue::Null => Ok(JsValue::NULL),
        crate::JsonValue::Bool(b) => Ok(JsValue::from_bool(*b)),
        crate::JsonValue::Number(n) => Ok(JsValue::from_f64(*n)),
        crate::JsonValue::String(s) => Ok(write_string(s)),
        crate::JsonValue::Array(items) => {
            let array = Array::new();
            for item in items {
                array.push(&write_json_value(item)?);
            }
            Ok(array.into())
        }
        crate::JsonValue::Object(map) => write_ordered_map(map, write_json_value),
    }
}

impl JsArg for crate::JsonValue {
    fn from_js(value: &JsValue) -> Result<Self> {
        read_json_value(value, 0)
    }
    fn to_js_value(&self) -> JsValue {
        write_json_value(self).expect("Rexc JsonValue")
    }
    fn from_export(value: &JsValue) -> Result<Self> {
        read_json_value(value, 0)
    }
    fn to_export(&self) -> Result<JsValue> {
        write_json_value(self)
    }
}
