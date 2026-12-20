use super::{FromJs, ToJs};
use crate::js::abi::Span;
use crate::js::call::host_error;
use crate::js::{Call, Snapshot, Value};
use crate::{Error, JsOption, JsonValue, OrderedMap, Result};

const MAX_JSON_DEPTH: usize = 128;

impl<T: FromJs> FromJs for JsOption<T> {
    fn from_js(value: Value<'_>) -> Result<Self> {
        match value.kind() {
            0 => Ok(JsOption::Undefined),
            1 => Ok(JsOption::Null),
            _ => T::from_js(value).map(JsOption::Value),
        }
    }
}

impl<T: ToJs> ToJs for JsOption<T> {
    fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
        match self {
            JsOption::Undefined => c.value(unsafe { (c.api.undefined)(c.raw) }),
            JsOption::Null => c.value(unsafe { (c.api.null_value)(c.raw) }),
            JsOption::Value(v) => v.to_js(c),
        }
    }
}

impl<T: Snapshot> Snapshot for JsOption<T> {
    fn snapshot(&self) -> Self {
        match self {
            JsOption::Undefined => JsOption::Undefined,
            JsOption::Null => JsOption::Null,
            JsOption::Value(v) => JsOption::Value(v.snapshot()),
        }
    }
}

impl<V: FromJs> FromJs for OrderedMap<V> {
    fn from_js(value: Value<'_>) -> Result<Self> {
        value.record("object")?;
        let c = value.call;
        let keys = c.value(unsafe { (c.api.keys)(c.raw, value.handle) })?;
        let mut entries = Vec::new();
        for key in Vec::<String>::from_js(keys)? {
            let item = c.value(unsafe { (c.api.lookup)(c.raw, value.handle, Span::new(&key)) })?;
            entries.push((key, V::from_js(item)?));
        }
        Ok(OrderedMap::from_vec(entries))
    }
}

impl<V: ToJs> ToJs for OrderedMap<V> {
    fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
        let map = c.object()?;
        for (key, value) in self {
            let item = value.to_js(c)?;
            if !unsafe { (c.api.insert)(c.raw, map.handle, Span::new(&key), item.handle) } {
                return Err(host_error());
            }
        }
        Ok(map)
    }
}

impl<V: Snapshot> Snapshot for OrderedMap<V> {
    fn snapshot(&self) -> Self {
        OrderedMap::from_vec(self.iter().map(|(k, v)| (k.clone(), v.snapshot())).collect())
    }
}

fn json_from_js(value: Value<'_>, depth: usize) -> Result<JsonValue> {
    if depth > MAX_JSON_DEPTH {
        return Err(Error::new("ERR_REXC_ARGUMENT", "JsonValue nesting exceeds maximum depth"));
    }
    match value.kind() {
        0 => Ok(JsonValue::Undefined),
        1 => Ok(JsonValue::Null),
        2 => bool::from_js(value).map(JsonValue::Bool),
        3 => f64::from_js(value).map(JsonValue::Number),
        4 => String::from_js(value).map(JsonValue::String),
        6 => {
            let c = value.call;
            let mut len = 0;
            if unsafe { (c.api.length)(c.raw, value.handle, &mut len) } {
                let mut items = Vec::with_capacity(len.min(1024));
                for i in 0..len {
                    let item = c.value(unsafe { (c.api.item)(c.raw, value.handle, i) })?;
                    items.push(json_from_js(item, depth + 1)?);
                }
                Ok(JsonValue::Array(items))
            } else {
                value.record("object")?;
                let keys = c.value(unsafe { (c.api.keys)(c.raw, value.handle) })?;
                let mut entries = Vec::new();
                for key in Vec::<String>::from_js(keys)? {
                    let item = c.value(unsafe { (c.api.lookup)(c.raw, value.handle, Span::new(&key)) })?;
                    entries.push((key, json_from_js(item, depth + 1)?));
                }
                Ok(JsonValue::Object(OrderedMap::from_vec(entries)))
            }
        }
        _ => Err(value.expected("JSON value")),
    }
}

impl FromJs for JsonValue {
    fn from_js(value: Value<'_>) -> Result<Self> {
        json_from_js(value, 0)
    }
}

impl ToJs for JsonValue {
    fn to_js(self, c: Call<'_>) -> Result<Value<'_>> {
        match self {
            JsonValue::Undefined => c.value(unsafe { (c.api.undefined)(c.raw) }),
            JsonValue::Null => c.value(unsafe { (c.api.null_value)(c.raw) }),
            JsonValue::Bool(v) => v.to_js(c),
            JsonValue::Number(v) => v.to_js(c),
            JsonValue::String(v) => v.to_js(c),
            JsonValue::Array(items) => items.to_js(c),
            JsonValue::Object(map) => map.to_js(c),
        }
    }
}

impl Snapshot for JsonValue {
    fn snapshot(&self) -> Self {
        match self {
            JsonValue::Undefined => JsonValue::Undefined,
            JsonValue::Null => JsonValue::Null,
            JsonValue::Bool(v) => JsonValue::Bool(*v),
            JsonValue::Number(v) => JsonValue::Number(*v),
            JsonValue::String(v) => JsonValue::String(v.clone()),
            JsonValue::Array(items) => JsonValue::Array(items.snapshot()),
            JsonValue::Object(map) => JsonValue::Object(map.snapshot()),
        }
    }
}
