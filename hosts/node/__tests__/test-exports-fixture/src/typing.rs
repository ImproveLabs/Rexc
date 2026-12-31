//! Private code, as an app has it: its tests are in `../../test-exports.test.ts`.

use std::sync::atomic::{AtomicU32, Ordering};

#[derive(serde::Serialize, serde::Deserialize, rexc::Json)]
#[serde(rename_all = "camelCase")]
struct Key {
    usage: u16,
    with_shift: bool,
}

static PRESSED: AtomicU32 = AtomicU32::new(0);

/// The keys that write `text`, or none if a letter has no key.
#[cfg_attr(test, rexc::test_export)]
fn strokes(text: &str) -> Option<Vec<Key>> {
    text.chars()
        .map(|letter| {
            let lower = letter.to_ascii_lowercase();
            lower.is_ascii_lowercase().then(|| Key { usage: lower as u16 - 93, with_shift: letter != lower })
        })
        .collect()
}

/// Presses `keys`, and says how many were pressed since the program started.
#[cfg_attr(test, rexc::test_export)]
async fn press(keys: &[Key]) -> Result<u32, String> {
    if keys.is_empty() {
        return Err("nothing to press".into());
    }
    Ok(PRESSED.fetch_add(keys.len() as u32, Ordering::Relaxed) + keys.len() as u32)
}

#[cfg_attr(test, rexc::test_export)]
fn shortest(first: f64) -> f64 {
    assert!(first >= 0.0, "a length is not negative: {first}");
    first / 2.0
}
