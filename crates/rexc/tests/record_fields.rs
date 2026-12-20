use rexc::Encode;

#[derive(Debug, PartialEq, rexc::Record)]
pub struct Tree {
    pub children: Vec<Tree>,
    pub number: u32,
}

#[test]
fn recursive_fields_retain_their_binary_codec() {
    let value = Tree { children: vec![Tree { children: vec![], number: 7 }], number: 42 };
    let mut writer = rexc::Writer::new();
    value.encode(&mut writer);
    assert_eq!(rexc::decode_all::<Tree>(&writer.into_bytes()).unwrap(), value);
    assert_eq!(rexc::wire::Text::of::<Tree>(), "Tree{children:[Tree],number:u32}");
}

#[derive(Debug, PartialEq, rexc::Record)]
pub struct InherentCollision {
    pub label: String,
    pub value: u32,
}

impl InherentCollision {
    pub const MIN_WIRE_SIZE: usize = 999;

    pub fn encode(&self) -> Vec<u8> {
        vec![self.value as u8]
    }

    pub fn decode(_bytes: &[u8]) -> Self {
        Self { label: "inherent".into(), value: 0 }
    }
}

#[test]
fn record_list_codec_ignores_inherent_encode_and_decode_methods() {
    let items = vec![
        InherentCollision { label: "a".into(), value: 1 },
        InherentCollision { label: "bb".into(), value: 2 },
    ];
    let mut writer = rexc::Writer::new();
    rexc::Encode::encode(&items, &mut writer);
    let decoded: Vec<InherentCollision> = rexc::decode_all(&writer.into_bytes()).unwrap();
    assert_eq!(decoded, items);
}

#[path = "fixtures/platform_fields.rs"]
mod platform_fields;

#[test]
fn platform_fields_keep_their_binary_codec() {
    use platform_fields::{Batch, Change, Event, Handles};
    let activity = rexc::ActivityId(42);
    let value = Change::Event(Event { activity });
    let mut writer = rexc::Writer::new();
    value.encode(&mut writer);
    assert_eq!(rexc::decode_all::<Change>(&writer.into_bytes()).unwrap(), value);
    assert_eq!(rexc::wire::Text::of::<Batch>(), "Batch{events:[Event{activity:activity}?]}");
    assert_eq!(rexc::wire::Text::of::<Handles>(), "Handles{buffer:buffer,reference:ref}");
}

#[cfg(feature = "js")]
#[test]
fn recursive_fields_keep_their_js_conversion() {
    fn check<T: rexc::js::ToJs + rexc::js::FromJs + rexc::js::Visit + rexc::js::Snapshot>() {}
    check::<Tree>();
}

#[cfg(feature = "js")]
#[test]
fn platform_fields_fail_at_js_exports() {
    use std::{fs, path::Path, process::Command};
    // Ask cargo to check a consumer with the same locked dependencies, outside
    // this workspace and its target lock. Check the message as well as E0277.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::env::current_exe().unwrap().parent().unwrap().join("js-field-check");
    fs::create_dir_all(&dir).unwrap();
    fs::copy(root.join("../Cargo.lock"), dir.join("Cargo.lock")).unwrap();
    let fixture = root.join("tests/fixtures/export_platform_fields.rs");
    fs::write(
        dir.join("Cargo.toml"),
        format!(
            r#"
[workspace]
[package]
name = "export-platform-fields"
version = "0.0.0"
edition = "2021"
[lib]
path = {fixture:?}
[dependencies]
rexc = {{ path = {root:?}, features = ["js"] }}
"#
        ),
    )
    .unwrap();
    let result = Command::new(env!("CARGO"))
        .current_dir(&dir)
        .args(["check", "--offline", "--quiet", "--color", "never", "--target-dir", "target"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success(), "{stderr}");
    for expected in [
        concat!(
            "error[E0277]: `Event.activity` cannot cross the JavaScript bridge ",
            "because `ActivityId` has no JavaScript representation"
        ),
        "pub fn submit(event: Event)",
        "`Batch.events` cannot cross the JavaScript bridge",
        "`Change::Presented.activity` cannot cross the JavaScript bridge",
        "`Handles.buffer` cannot cross the JavaScript bridge",
        "`Handles.reference` cannot cross the JavaScript bridge",
        "`ExportError::Gone.activity` cannot cross the JavaScript bridge",
    ] {
        assert!(stderr.contains(expected), "missing {expected} in {stderr}");
    }
}
