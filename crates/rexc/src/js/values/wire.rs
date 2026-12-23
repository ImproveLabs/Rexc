//! Values as JSON. What JSON has no form for is an object with a `$rexc` property, and so is an object that has such a
//! property itself:
//!
//! | value | JSON |
//! | --- | --- |
//! | `undefined`, a symbol | `{"$rexc":"undefined"}`, `{"$rexc":"symbol"}` |
//! | NaN, the infinities, -0 | `{"$rexc":"number","value":"NaN"}` |
//! | a bigint | `{"$rexc":"bigint","value":"12"}` |
//! | a `Date` | `{"$rexc":"date","value":12750}` |
//! | a `Uint8Array` | `{"$rexc":"bytes","value":"<base64>"}` |
//! | a function of the page | `{"$rexc":"function","value":3}` |
//! | a Rust object | `{"$rexc":"object","value":7,"type":"Item"}` |
//! | an object with a `$rexc` property | `{"$rexc":"record","value":[["$rexc",…],…]}` |
use super::nodes::{Node, Nodes};
use super::scope::Raised;
use base64::display::Base64Display;
use base64::prelude::{Engine, BASE64_STANDARD};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer};
use serde_json::Value;

const TAG: &str = "$rexc";

impl Nodes {
    /// The value `json` stands for.
    pub fn read(&mut self, json: Value) -> Result<usize, &'static str> {
        let node = match json {
            Value::Null => Node::Null,
            Value::Bool(value) => Node::Boolean(value),
            Value::Number(value) => Node::Number(value.as_f64().ok_or("a number")?),
            Value::String(value) => Node::Text(value),
            Value::Array(items) => {
                Node::List(items.into_iter().map(|item| self.read(item)).collect::<Result<_, _>>()?)
            }
            Value::Object(mut fields) => match fields.remove(TAG) {
                Some(Value::String(tag)) => self.read_tagged(&tag, fields.remove("value").unwrap_or_default())?,
                Some(_) => return Err("a tag"),
                None => Node::Object(
                    fields.into_iter().map(|(key, value)| Ok((key, self.read(value)?))).collect::<Result<_, _>>()?,
                ),
            },
        };
        Ok(self.add(node))
    }

    fn read_tagged(&mut self, tag: &str, value: Value) -> Result<Node, &'static str> {
        Ok(match (tag, value) {
            ("undefined", _) => Node::Undefined,
            ("symbol", _) => Node::Symbol,
            ("number", Value::String(text)) => Node::Number(text.parse().map_err(|_| "a number")?),
            ("bigint", Value::String(text)) => Node::BigInt(text),
            ("date", value) => {
                let time = self.read(value)?;
                let Node::Number(time) = *self.at(time) else { return Err("a date") };
                Node::Date(time)
            }
            ("bytes", Value::String(text)) => Node::Bytes(BASE64_STANDARD.decode(text).map_err(|_| "bytes")?),
            ("function", Value::Number(id)) => Node::Function(id.as_u64().ok_or("a function")?),
            ("object", Value::Number(id)) => Node::Rust(id.as_u64().ok_or("an object")?, None),
            ("record", Value::Array(entries)) => {
                let mut fields = Vec::with_capacity(entries.len());
                for entry in entries {
                    let Value::Array(entry) = entry else { return Err("a record") };
                    let Ok([Value::String(key), value]) = <[Value; 2]>::try_from(entry) else { return Err("a record") };
                    fields.push((key, self.read(value)?));
                }
                Node::Object(fields)
            }
            _ => return Err("a tag"),
        })
    }
}

/// A value of a call, written as JSON.
pub(super) struct Written<'a>(pub &'a Nodes, pub usize);

impl Serialize for Written<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let Self(nodes, index) = *self;
        let child = |index: &usize| Written(nodes, *index);
        match nodes.at(index) {
            Node::Undefined => tagged(to, "undefined", &()),
            Node::Null => to.serialize_unit(),
            Node::Boolean(value) => to.serialize_bool(*value),
            Node::Number(value) => number(to, *value),
            Node::Text(value) => to.serialize_str(value),
            Node::BigInt(value) => tagged(to, "bigint", value),
            Node::Symbol => tagged(to, "symbol", &()),
            Node::Date(time) => tagged(to, "date", &Time(*time)),
            Node::Bytes(bytes) => tagged(to, "bytes", &Base64(bytes)),
            Node::List(items) => to.collect_seq(items.iter().map(child)),
            Node::Object(fields) if fields.iter().any(|(key, _)| key == TAG) => {
                tagged(to, "record", &fields.iter().map(|(key, value)| (key, child(value))).collect::<Vec<_>>())
            }
            Node::Object(fields) => fields_of(to, nodes, fields),
            Node::Function(id) => tagged(to, "function", id),
            Node::Rust(id, name) => {
                let mut map = to.serialize_map(None)?;
                map.serialize_entry(TAG, "object")?;
                map.serialize_entry("value", id)?;
                if let Some(name) = name {
                    map.serialize_entry("type", name)?;
                }
                map.end()
            }
        }
    }
}

fn fields_of<S: Serializer>(to: S, nodes: &Nodes, fields: &[(String, usize)]) -> Result<S::Ok, S::Error> {
    to.collect_map(fields.iter().map(|(key, value)| (key, Written(nodes, *value))))
}

fn tagged<S: Serializer>(to: S, tag: &str, value: &impl Serialize) -> Result<S::Ok, S::Error> {
    let mut map = to.serialize_map(Some(2))?;
    map.serialize_entry(TAG, tag)?;
    map.serialize_entry("value", value)?;
    map.end()
}

fn number<S: Serializer>(to: S, value: f64) -> Result<S::Ok, S::Error> {
    let name = match value {
        value if value.is_nan() => "NaN",
        f64::INFINITY => "Infinity",
        f64::NEG_INFINITY => "-Infinity",
        value if value == 0.0 && value.is_sign_negative() => "-0",
        value => return to.serialize_f64(value),
    };
    tagged(to, "number", &name)
}

struct Time(f64);

impl Serialize for Time {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        number(to, self.0)
    }
}

struct Base64<'a>(&'a [u8]);

impl Serialize for Base64<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(&Base64Display::new(self.0, &BASE64_STANDARD))
    }
}

/// Several values of a call.
pub(super) struct List<'a>(pub &'a Nodes, pub &'a [usize]);

impl Serialize for List<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut list = to.serialize_seq(Some(self.1.len()))?;
        for index in self.1 {
            list.serialize_element(&Written(self.0, *index))?;
        }
        list.end()
    }
}

/// An `Error` with a `code` and the failure's own fields.
pub(super) struct Failure<'a>(pub &'a Nodes, pub &'a Raised);

impl Serialize for Failure<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        struct Fields<'a>(&'a Nodes, &'a [(String, usize)]);
        impl Serialize for Fields<'_> {
            fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                fields_of(to, self.0, self.1)
            }
        }
        let mut map = to.serialize_map(Some(3))?;
        map.serialize_entry("code", &self.1.code)?;
        map.serialize_entry("message", &self.1.message)?;
        map.serialize_entry("fields", &Fields(self.0, &self.1.fields))?;
        map.end()
    }
}
