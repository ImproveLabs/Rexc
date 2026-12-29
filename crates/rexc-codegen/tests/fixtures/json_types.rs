//! What `tests/json.rs` compiles and generates from: one of each thing serde's attributes can do.
#![allow(clippy::type_complexity)]

use super::json_shared::Color;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

pub type Names = BTreeMap<String, Vec<String>>;
pub type MaybeText = Option<String>;

/// A window.
#[derive(Serialize, Deserialize, rexc::Json)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Window {
    /// Its title, with */ in it.
    pub window_title: String,
    #[serde(rename = "kebab-name")]
    pub renamed: u64,
    #[serde(rename(serialize = "written", deserialize = "read"))]
    pub both: i128,
    pub always: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maybe: Option<Color>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub list: Vec<(String, f64)>,
    #[serde(skip)]
    pub hidden: Hidden,
    #[serde(skip_deserializing)]
    pub only_written: bool,
    pub point: [f32; 2],
    pub bytes: [u8; 32],
    pub names: Names,
    pub alias: MaybeText,
    pub r#type: char,
    pub unit: (),
}

#[derive(Default)]
pub struct Hidden;

#[derive(Serialize, Deserialize, rexc::Json)]
pub struct Meters(pub f64);

#[derive(Serialize, Deserialize, rexc::Json)]
pub struct Pair(pub String, #[serde(skip)] pub Hidden, pub Option<bool>);

#[derive(Serialize, Deserialize, rexc::Json)]
pub struct Marker;

#[derive(Serialize, Deserialize, rexc::Json)]
#[serde(transparent)]
pub struct Wrapper {
    pub inner: Meters,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Hash, rexc::Json)]
#[serde(rename_all = "SCREAMING-KEBAB-CASE")]
pub enum Side {
    /// The left one.
    FarLeft,
    #[serde(rename = "r")]
    Right,
}

/// Tagged from outside, with [`Window`]'s cases.
#[derive(Serialize, Deserialize, rexc::Json)]
#[serde(rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum External {
    NoValue,
    OneValue(Meters),
    /// Two of them.
    TwoValues(u8, String),
    NamedValues {
        first_value: u8,
        #[serde(default)]
        second_value: u8,
    },
    #[serde(untagged)]
    Anything(bool),
}

#[derive(Serialize, Deserialize, rexc::Json)]
#[serde(tag = "kind")]
pub enum Internal {
    Empty,
    Point(Position),
    Named { x: u8 },
}

#[derive(Serialize, Deserialize, rexc::Json)]
#[serde(tag = "t", content = "c")]
pub enum Adjacent {
    Empty,
    One(u8),
    Two(u8, u8),
    Named { x: u8 },
}

#[derive(Serialize, Deserialize, rexc::Json)]
#[serde(untagged)]
pub enum Untagged {
    Text(String),
    List(Vec<Untagged>),
    Map { entries: HashMap<String, Untagged> },
    Nothing,
}

#[derive(Serialize, Deserialize, rexc::Json)]
#[serde(untagged)]
pub enum Choice {
    Value {
        value: String,
        #[serde(default)]
        more: u8,
    },
    Preset {
        values: Vec<String>,
    },
}

#[derive(Serialize, Deserialize, rexc::Json)]
pub struct Position {
    pub x: f64,
}

#[derive(Serialize, Deserialize, rexc::Json)]
#[serde(tag = "type", rename = "flat")]
pub struct Flat {
    pub own: u8,
    #[serde(flatten)]
    pub position: Position,
    #[serde(flatten)]
    pub maybe: Option<Extra>,
}

#[derive(Serialize, Deserialize, rexc::Json)]
pub struct Extra {
    pub extra: u8,
}

#[derive(Serialize, Deserialize, rexc::Json)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<Box<Page<T>>>,
}

#[derive(Serialize, Deserialize, rexc::Json)]
pub struct Pages {
    pub windows: Page<Defaults>,
    pub text: Page<String>,
}

#[derive(Serialize, Deserialize, Default, rexc::Json)]
#[serde(default)]
pub struct Defaults {
    pub a: u8,
    pub b: String,
}

#[derive(Serialize, Deserialize, rexc::Json)]
pub struct Maps {
    pub by_side: HashMap<Side, u8>,
    pub by_number: BTreeMap<u16, bool>,
    pub by_flag: BTreeMap<bool, u8>,
    pub anything: serde_json::Value,
    pub object: serde_json::Map<String, serde_json::Value>,
    pub result: Result<u8, String>,
}

mod hex {
    pub fn serialize<S: serde::Serializer>(value: &Option<u32>, serializer: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(&value.map(|value| format!("{value:x}")), serializer)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
        let text = <Option<String> as serde::Deserialize>::deserialize(deserializer)?;
        text.map(|text| u32::from_str_radix(&text, 16).map_err(serde::de::Error::custom)).transpose()
    }
}

#[derive(Serialize, Deserialize, rexc::Json)]
pub struct Functions {
    /// Read by a function, so it can't be left out.
    #[serde(with = "hex")]
    #[rexc(json = "Option<String>")]
    pub required: Option<u32>,
    #[serde(with = "hex", default, skip_serializing_if = "Option::is_none")]
    #[rexc(json = "Option<String>")]
    pub optional: Option<u32>,
}

#[derive(Serialize, rexc::Json)]
pub struct Borrowed<'a> {
    pub text: &'a str,
    pub cow: Cow<'a, str>,
    pub slice: &'a [u8],
}

#[derive(Deserialize, rexc::Json)]
pub struct Request {
    pub id: Option<u8>,
    pub defaults: Defaults,
}

#[derive(Clone, Serialize, Deserialize, rexc::Json)]
#[serde(from = "String", into = "String")]
pub struct Converted(pub Vec<char>);

impl From<String> for Converted {
    fn from(text: String) -> Self {
        Converted(text.chars().collect())
    }
}

impl From<Converted> for String {
    fn from(value: Converted) -> Self {
        value.0.into_iter().collect()
    }
}

/// Serde's traits by hand, as its fields say.
#[derive(rexc::Json)]
#[rexc(json)]
pub struct ByHand {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<u8>,
}

impl Serialize for ByHand {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.a.map(|a| ("a", a)).into_iter().collect::<BTreeMap<_, _>>().serialize(serializer)
    }
}

/// Crosses in calls too, where its names and values are others.
#[derive(Serialize, Deserialize, rexc::Record, rexc::Json)]
#[serde(rename_all = "kebab-case")]
pub struct InCalls {
    pub total_bytes: u64,
    #[rexc(json = "u64")]
    pub other_bytes: u64,
}
