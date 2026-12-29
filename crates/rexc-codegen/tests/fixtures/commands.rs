//! Commands, compiled into the test and read from here by the generator.

use super::json_shared::Color;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub struct Desk {
    pub user: String,
}

#[derive(Serialize, Deserialize, rexc::Json)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub the_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

/// What the window asks of the desk.
#[rexc::commands]
impl Desk {
    /// Adds a note.
    ///
    /// It answers how long the note is.
    pub async fn add_note(&self, note: Note, _at: Option<u32>) -> Result<usize, String> {
        if note.the_text.is_empty() {
            return Err(format!("{} wrote nothing", self.user));
        }
        Ok(note.the_text.len())
    }

    async fn notes(&self) -> Vec<Note> {
        vec![Note { the_text: "a".into(), color: None }]
    }

    fn close(&self) {}

    async fn refuse(&self) -> Result<(), Note> {
        Err(Note { the_text: "no".into(), color: None })
    }

    #[rexc(name = "raw")]
    async fn raw_json(&self, value: Value, r#type: bool) -> std::result::Result<Value, String> {
        Ok(if r#type { value } else { Value::Null })
    }
}

pub struct Bell;

#[rexc::commands]
impl Bell {
    fn ring(&self, times: u8) -> u8 {
        times
    }
}
