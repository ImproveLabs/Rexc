//! `#[rexc::test_export]`: this program is started again, as a test in TypeScript starts it.
#![cfg(all(unix, feature = "testing"))]

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;

mod typing {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Key {
        usage: u16,
    }

    #[cfg_attr(test, rexc::test_export)]
    fn strokes(text: &str) -> Option<Vec<Key>> {
        text.chars().map(|letter| letter.is_ascii().then_some(Key { usage: letter as u16 })).collect()
    }

    #[cfg_attr(test, rexc::test_export)]
    fn total(keys: &[Key], first: &Key, note: Option<&str>, last: Option<&Key>) -> usize {
        let last = last.map_or(0, |key| key.usage);
        keys.iter().map(|key| usize::from(key.usage)).sum::<usize>() + usize::from(first.usage + last) + note.map_or(0, str::len)
    }

    #[cfg_attr(test, rexc::test_export)]
    async fn half(of: u32) -> Result<u32, String> {
        if of % 2 == 0 { Ok(of / 2) } else { Err(format!("{of} is odd")) }
    }

    #[cfg_attr(test, rexc::test_export)]
    fn longer<'a>(one: &'a str, other: &'a str) -> &'a str {
        if one.len() >= other.len() { one } else { other }
    }
}

mod other {
    /// Of the same name as another module's.
    #[cfg_attr(test, rexc::test_export)]
    fn half() -> bool {
        true
    }
}

mod counting {
    use std::cell::Cell;

    #[derive(Default)]
    struct Counter(Cell<u32>);

    #[rexc::commands(test)]
    impl Counter {
        fn next(&self) -> u32 {
            self.0.set(self.0.get() + 1);
            self.0.get()
        }

        async fn refused(&self) -> Result<(), String> {
            Err("never".into())
        }
    }

    struct From(u32);

    #[rexc::commands(test = From(7))]
    impl From {
        fn start(&self) -> u32 {
            self.0
        }
    }
}

fn ask(entry: &str, calls: &[(&str, Value)]) -> Vec<Value> {
    let socket = std::env::temp_dir().join(format!("rexc-{}-{}", std::process::id(), entry.len()));
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", entry])
        .env("REXC_TEST_SOCKET", &socket)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
    let answers = calls
        .iter()
        .map(|(command, arguments)| {
            writeln!(stream, "{}", json!({ "command": command, "arguments": arguments })).unwrap();
            serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap()
        })
        .collect();
    drop((stream, lines));
    assert!(child.wait().unwrap().success());
    std::fs::remove_file(&socket).unwrap();
    answers
}

#[test]
fn private_functions_are_called_from_outside() {
    let key = |usage: u16| json!({ "usage": usage });
    let answers = ask(
        "typing::__rexc_serve_strokes",
        &[
            ("strokes", json!({ "text": "Hi" })),
            ("strokes", json!({ "text": "café" })),
            ("total", json!({ "keys": [key(1), key(2)], "first": key(4), "note": "four", "last": key(8) })),
            ("total", json!({ "keys": [], "first": key(4) })),
            ("half", json!({ "of": 8 })),
            ("half", json!({ "of": 7 })),
            ("longer", json!({ "one": "a", "other": "abc" })),
            ("missing", Value::Null),
        ],
    );
    assert_eq!(answers[0], json!({ "answer": [key(72), key(105)] }));
    assert_eq!(answers[1], json!({ "answer": null }));
    assert_eq!(answers[2], json!({ "answer": 19 }));
    assert_eq!(answers[3], json!({ "answer": 4 }));
    assert_eq!(answers[4], json!({ "answer": 4 }));
    assert_eq!(answers[5], json!({ "error": "7 is odd" }));
    assert_eq!(answers[6], json!({ "answer": "abc" }));
    assert_eq!(answers[7], json!({ "error": "test_exports::typing has no command `missing`" }));
    assert_eq!(ask("other::__rexc_serve_half", &[("half", Value::Null)]), [json!({ "answer": true })]);
}

#[test]
fn the_commands_of_a_value_are_called_from_outside() {
    let none = || Value::Null;
    let answers = ask(
        "counting::__rexc_serve_Counter",
        &[("next", none()), ("next", none()), ("refused", none()), ("missing", none())],
    );
    assert_eq!(answers[0], json!({ "answer": 1 }));
    assert_eq!(answers[1], json!({ "answer": 2 }));
    assert_eq!(answers[2], json!({ "error": "never" }));
    assert_eq!(answers[3], json!({ "error": "Counter has no command `missing`" }));
    assert_eq!(ask("counting::__rexc_serve_From", &[("start", none())]), [json!({ "answer": 7 })]);
}
