//! Leaves out the items that declare nothing to Rexc before `syn` parses a file, which is most of what it would parse.
//! [`rexc_decl::read_source()`] reads `mod`, `use`, `const`, `type` and `layout!` items, and others for their attributes alone.

use super::walk::{is_ident_continue, is_ident_start, skip_non_code};

/// Attributes that say nothing to Rexc, whatever they hold.
const PLAIN: &[&str] = &[
    "allow",
    "automatically_derived",
    "cfg",
    "cold",
    "default",
    "deny",
    "deprecated",
    "doc",
    "expect",
    "ignore",
    "inline",
    "macro_export",
    "macro_use",
    "must_use",
    "no_mangle",
    "non_exhaustive",
    "repr",
    "rustfmt",
    "serde",
    "should_panic",
    "target_feature",
    "test",
    "track_caller",
    "warn",
];

/// Derives that are not Rexc's.
const DERIVES: &[&str] =
    &["Clone", "Copy", "Debug", "Default", "Deserialize", "Eq", "Hash", "Ord", "PartialEq", "PartialOrd", "Serialize"];

/// Blanks each function, struct, enum, trait, `impl`, `static` and `macro_rules!` of `code`, and keeps every line where it is. One
/// with an attribute that this does not know is kept, and so is all that follows an item it cannot follow.
pub(super) fn blank_undeclared(code: &mut [u8]) {
    let mut at = 0;
    while let Some(item) = next_item(code, at) {
        if item.blank {
            for byte in &mut code[item.start..item.end] {
                if *byte != b'\n' && *byte != b'\r' {
                    *byte = b' ';
                }
            }
        }
        at = item.end;
    }
}

struct Item {
    /// Where it starts, its documentation and attributes included.
    start: usize,
    /// Where the next one can start: past it, or in it for a module.
    end: usize,
    blank: bool,
}

fn next_item(code: &[u8], from: usize) -> Option<Item> {
    let (mut i, mut start, mut plain) = (from, from, true);
    loop {
        // Documentation of the file or module, and not of the item after it.
        let inner = code[i..].starts_with(b"//!") || code[i..].starts_with(b"/*!");
        if let Some(next) = (code.get(i) == Some(&b'/')).then(|| skip_non_code(code, i)).flatten() {
            i = next;
            if inner {
                start = i;
            }
            continue;
        }
        match *code.get(i)? {
            byte if byte.is_ascii_whitespace() => i += 1,
            b'#' => {
                let inner = code.get(i + 1) == Some(&b'!');
                let open = i + 1 + usize::from(inner);
                if code.get(open) != Some(&b'[') {
                    return None;
                }
                let end = past_group(code, open)?;
                plain &= is_plain(&code[open + 1..end - 1]);
                i = end;
                if inner {
                    (start, plain) = (i, true);
                }
            }
            // The end of a module, or a stray one of these.
            b'}' | b';' => return Some(Item { start: i, end: i + 1, blank: false }),
            _ => break,
        }
    }
    let mut constant = false;
    loop {
        i = past_space(code, i);
        let (word, next) = word_at(code, i)?;
        i = past_space(code, next);
        let item = |end: usize, blank: bool| Some(Item { start, end, blank });
        match word {
            b"pub" => {
                if code.get(i) == Some(&b'(') {
                    i = past_group(code, i)?;
                }
            }
            b"async" | b"unsafe" => {}
            b"extern" => {
                if code.get(i) == Some(&b'"') {
                    i = skip_non_code(code, i)?;
                }
            }
            b"const" if matches!(word_at(code, i), Some((b"fn" | b"unsafe" | b"async" | b"extern", _))) => {
                constant = true;
            }
            b"const" | b"use" | b"crate" | b"type" if !constant => return item(past_semicolon(code, i)?, false),
            b"static" => return item(past_semicolon(code, i)?, plain),
            b"fn" | b"struct" | b"enum" | b"trait" | b"impl" => return item(past_header(code, i)?, plain),
            b"mod" => {
                let end = past_space(code, word_at(code, i)?.1);
                return matches!(code.get(end)?, b';' | b'{').then_some(Item { start, end: end + 1, blank: false });
            }
            b"macro_rules" if code.get(i) == Some(&b'!') => {
                let (_, next) = word_at(code, past_space(code, i + 1))?;
                let open = past_space(code, next);
                let end = past_group(code, open)?;
                return (code[open] == b'{').then_some(Item { start, end, blank: plain });
            }
            _ => return None,
        }
    }
}

fn is_plain(attribute: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(attribute) else { return false };
    let text = text.trim();
    let name = text.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default();
    if name == "derive" {
        let listed = text[name.len()..].trim().strip_prefix('(').and_then(|rest| rest.strip_suffix(')'));
        return listed.is_some_and(|all| {
            all.split(',').map(str::trim).all(|path| {
                let name = path.strip_prefix("serde::").unwrap_or(path);
                name.is_empty() || DERIVES.contains(&name)
            })
        });
    }
    // `rustfmt::skip` has the name of its tool.
    PLAIN.contains(&name)
}

fn past_space(code: &[u8], mut i: usize) -> usize {
    while i < code.len() {
        if code[i].is_ascii_whitespace() {
            i += 1;
        } else if code[i] == b'/' {
            match skip_non_code(code, i) {
                Some(next) => i = next,
                None => break,
            }
        } else {
            break;
        }
    }
    i
}

fn word_at(code: &[u8], start: usize) -> Option<(&[u8], usize)> {
    if !is_ident_start(*code.get(start)?) {
        return None;
    }
    let length = code[start..].iter().take_while(|byte| is_ident_continue(**byte)).count();
    Some((&code[start..start + length], start + length))
}

/// Past the group that opens at `open`.
fn past_group(code: &[u8], open: usize) -> Option<usize> {
    let (mut i, mut depth) = (open, 0usize);
    while i < code.len() {
        if let Some(next) = skip_non_code(code, i) {
            i = next;
            continue;
        }
        match code[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.checked_sub(1)?,
            _ => {}
        }
        i += 1;
        if depth == 0 {
            return (i > open + 1).then_some(i);
        }
    }
    None
}

/// Past the `;` that ends an item, and not one in a group.
fn past_semicolon(code: &[u8], mut i: usize) -> Option<usize> {
    while i < code.len() {
        if let Some(next) = skip_non_code(code, i) {
            i = next;
            continue;
        }
        match code[i] {
            b'(' | b'[' | b'{' => i = past_group(code, i)?,
            b')' | b']' | b'}' => return None,
            b';' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// Past the `;` or the body that ends an item with a header. A `{` in angle brackets is a const argument's.
fn past_header(code: &[u8], mut i: usize) -> Option<usize> {
    let mut angles = 0usize;
    while i < code.len() {
        if let Some(next) = skip_non_code(code, i) {
            i = next;
            continue;
        }
        match code[i] {
            b'<' => angles += 1,
            // Not the end of an arrow, as in `Fn() -> T`.
            b'>' if code[i - 1] != b'-' => angles = angles.checked_sub(1)?,
            b'{' if angles == 0 => return past_group(code, i),
            b';' if angles == 0 => return Some(i + 1),
            b'(' | b'[' | b'{' => {
                i = past_group(code, i)?;
                continue;
            }
            b')' | b']' | b'}' | b';' => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::blank_undeclared;

    fn left(source: &str) -> String {
        let mut code = source.as_bytes().to_vec();
        blank_undeclared(&mut code);
        let out = String::from_utf8(code).expect("still text");
        assert_eq!(out.matches('\n').count(), source.matches('\n').count());
        syn::parse_file(&out).expect("still Rust");
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn items_that_declare_nothing_are_left_out() {
        let source = "//! The file.\n#![allow(dead_code)]\nuse a::B;\n/// Docs.\n#[derive(Debug, Clone, serde::Serialize)]\npub struct S<T: Fn() -> u8> { a: T }\nstruct U(u8);\nstruct V;\npub(crate) const fn f(a: [u8; { 1 }]) -> u8 { 1 }\npub unsafe extern \"C\" fn g() {}\nimpl<const N: usize> T<{ N + 1 }> for U where U: Sized {}\nstatic X: S = S { a: 1 };\ntype Y = Vec<u8>;\nmacro_rules! m { () => { ; } }\npub const K: S = S { a: 1 };\nmod inside { trait No { fn a(&self); } const IN: u8 = 1; }\nmod file;";
        assert_eq!(
            left(source),
            "//! The file. #![allow(dead_code)] use a::B; type Y = Vec<u8>; pub const K: S = S { a: 1 }; mod inside { const IN: u8 = 1; } mod file;"
        );
    }

    #[test]
    fn items_with_an_attribute_of_another_kind_are_kept() {
        for item in [
            "#[derive(Debug, Record)] struct A { a: u8 }",
            "#[derive(Clone, rexc::Constant)] enum A { B }",
            "#[cfg_attr(unix, derive(Record))] struct A;",
            "#[rexc::module] trait A { fn a(&self); }",
            "#[cfg(unix)] #[module] impl A { fn a(&self) {} }",
            "#[rexc::start] pub fn start() {}",
            "#[record] /** Docs. */ struct A;",
        ] {
            assert_eq!(left(item), item);
            assert_eq!(left(&format!("fn b() {{}} {item} fn c() {{}}")), item);
        }
    }

    #[test]
    fn what_follows_something_unknown_is_kept() {
        let source = "fn gone() {} thing! { a } fn kept() {}";
        assert_eq!(left(source), "thing! { a } fn kept() {}");
        assert_eq!(
            left("rexc_buffer::layout! { struct A { a: u8 } } struct B;"),
            "rexc_buffer::layout! { struct A { a: u8 } } struct B;"
        );
    }
}
