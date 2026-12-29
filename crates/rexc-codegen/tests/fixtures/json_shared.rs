//! A crate that `json_types.rs` depends on.

use serde::{Deserialize, Serialize};

/// Written as `#rrggbb`.
#[derive(Clone, Copy, rexc::Json)]
#[rexc(json = "String")]
pub struct Color(pub u32);

impl Serialize for Color {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("#{:06x}", self.0))
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        u32::from_str_radix(text.trim_start_matches('#'), 16).map(Color).map_err(serde::de::Error::custom)
    }
}

/// Named by no type of the other crate.
#[derive(Serialize, rexc::Json)]
pub struct Unused {
    pub a: u8,
}
