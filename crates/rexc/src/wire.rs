//! The canonical text of a type (REXC.md 10.3), worked out from the compiled types: what a module's caller binds with.
//! `rexc-decl` writes the same text from the declarations for the Kotlin and Swift Specs, and the two must agree, so a
//! Rust library and a platform binary built from different revisions of a declaration fail at bind with
//! `ERR_REXC_DRIFT`.
//!
//! Every type that crosses implements [`Wire`]: the built-in ones here, records, enums and unions through their
//! derives (`#[derive(rexc::Record)]` and its siblings).

use std::collections::HashMap;

/// A type that crosses, by its canonical text: scalars by width (`i32`), `string`, `bytes`, `T?`, `[T]`,
/// `{string:T}`, records `Name{field:T,...}`, enums `Name{raw|raw}`, unions `Name(Case:T|Case:tag)`, closures
/// `fn(A,B)->R`, `ref`, `buffer`, `activity`.
pub trait Wire {
    fn write(text: &mut Text);

    /// `u8` only: a list of it is `bytes`.
    #[doc(hidden)]
    const BYTE: bool = false;
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[inline]
const fn fnv_step(mut hash: u64, bytes: &[u8]) -> u64 {
    let mut index = 0;
    while index < bytes.len() {
        hash ^= bytes[index] as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
        index += 1;
    }
    hash
}

enum Sink {
    String(String),
    Hash(u64),
}

impl Default for Sink {
    fn default() -> Self {
        Sink::String(String::new())
    }
}

impl Sink {
    #[inline]
    fn push_str(&mut self, s: &str) {
        match self {
            Sink::String(out) => out.push_str(s),
            Sink::Hash(hash) => *hash = fnv_step(*hash, s.as_bytes()),
        }
    }

    #[inline]
    fn push_byte(&mut self, b: u8) {
        match self {
            Sink::String(out) => out.push(b as char),
            Sink::Hash(hash) => {
                *hash ^= b as u64;
                *hash = hash.wrapping_mul(FNV_PRIME);
            }
        }
    }
}

/// Canonical text being written, with the declared types it is inside (a type inside itself is written by name).
#[derive(Default)]
pub struct Text {
    out: Sink,
    open: Vec<&'static str>,
}

/// One part of a text: a type's [`Wire::write`].
pub type Part = fn(&mut Text);

impl Text {
    /// The text of `T`.
    pub fn of<T: Wire + ?Sized>() -> String {
        let mut text = Text::default();
        T::write(&mut text);
        match text.out {
            Sink::String(out) => out,
            Sink::Hash(_) => unreachable!(),
        }
    }

    /// The FNV-1a fingerprint of `T`'s canonical text, without allocating a `String`.
    pub fn fingerprint_of<T: Wire + ?Sized>() -> u64 {
        let mut text = Text { out: Sink::Hash(FNV_OFFSET), open: Vec::new() };
        T::write(&mut text);
        match text.out {
            Sink::Hash(hash) => hash,
            Sink::String(_) => unreachable!(),
        }
    }

    #[inline]
    pub fn push(&mut self, s: &str) {
        self.out.push_str(s);
    }

    /// Writes `name` and, unless inside itself, its layout from `body`.
    fn declared(&mut self, name: &'static str, body: impl FnOnce(&mut Text)) {
        self.out.push_str(name);
        if self.open.contains(&name) {
            return;
        }
        self.open.push(name);
        body(self);
        self.open.pop();
    }

    fn record_fields(&mut self, fields: &[(&str, Part)]) {
        self.out.push_byte(b'{');
        for (index, (field, part)) in fields.iter().enumerate() {
            if index > 0 {
                self.out.push_byte(b',');
            }
            self.out.push_str(field);
            self.out.push_byte(b':');
            part(self);
        }
        self.out.push_byte(b'}');
    }

    /// A record: `Name{field:T,...}`.
    pub fn record(&mut self, name: &'static str, fields: &[(&str, Part)]) {
        self.declared(name, |text| text.record_fields(fields));
    }

    /// A multi-field named union case's inline record: `Case{field:T,...}`.
    ///
    /// Unlike [`Self::record`], a case name is scoped to its enclosing union and is not pushed onto
    /// `open`, matching `rexc-decl`'s canonical text when a field's type shares the case's name.
    pub fn case_record(&mut self, name: &'static str, fields: &[(&str, Part)]) {
        self.out.push_str(name);
        self.record_fields(fields);
    }

    /// An enum: `Name{raw|raw}`.
    pub fn enumeration(&mut self, name: &'static str, raws: &[&str]) {
        self.declared(name, |text| {
            text.out.push_byte(b'{');
            for (index, raw) in raws.iter().enumerate() {
                if index > 0 {
                    text.out.push_byte(b'|');
                }
                text.out.push_str(raw);
            }
            text.out.push_byte(b'}');
        });
    }

    /// A union: `Name(Case:T|Case:tag)`, `None` for a case that carries nothing.
    pub fn union(&mut self, name: &'static str, cases: &[(&str, Option<Part>)]) {
        self.declared(name, |text| {
            text.out.push_byte(b'(');
            for (index, (case, part)) in cases.iter().enumerate() {
                if index > 0 {
                    text.out.push_byte(b'|');
                }
                text.out.push_str(case);
                text.out.push_byte(b':');
                match part {
                    Some(part) => part(text),
                    None => text.out.push_str("tag"),
                }
            }
            text.out.push_byte(b')');
        });
    }

    fn list(&mut self, parts: &[Part]) {
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                self.out.push_byte(b',');
            }
            part(self);
        }
    }
}

/// A function's or accessor's text: `(A,B)->R`, `async (A)->R`.
pub fn function(is_async: bool, parameters: &[Part], result: Part) -> String {
    let mut text = Text::default();
    text.out.push_str(if is_async { "async (" } else { "(" });
    text.list(parameters);
    text.out.push_str(")->");
    result(&mut text);
    match text.out {
        Sink::String(out) => out,
        Sink::Hash(_) => unreachable!(),
    }
}

/// A function's or accessor's FNV-1a fingerprint, without allocating a `String`.
pub fn function_fingerprint(is_async: bool, parameters: &[Part], result: Part) -> u64 {
    let mut text = Text { out: Sink::Hash(FNV_OFFSET), open: Vec::new() };
    text.out.push_str(if is_async { "async (" } else { "(" });
    text.list(parameters);
    text.out.push_str(")->");
    result(&mut text);
    match text.out {
        Sink::Hash(hash) => hash,
        Sink::String(_) => unreachable!(),
    }
}

/// The 64-bit FNV-1a of a text: a member's fingerprint.
pub const fn fingerprint(text: &str) -> u64 {
    fnv_step(FNV_OFFSET, text.as_bytes())
}

/// What a member is, on every backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Function,
    Getter,
    Setter,
    Event,
}

/// One member as this Rust code was compiled from its declaration: what binding checks against the platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    pub kind: Kind,
    /// Kotlin's, Swift's and JavaScript's name.
    pub name: &'static str,
    /// The canonical text (REXC.md 10.3).
    pub text: String,
    /// Android's shape; `None` for an event, or a module with no Kotlin side.
    pub shape: Option<&'static str>,
}

impl Signature {
    /// The fingerprint, as 16 lowercase hexadecimal digits.
    pub fn fingerprint(&self) -> String {
        format!("{:016x}", fingerprint(&self.text))
    }

    /// Android's binding: `shape#fingerprint`.
    pub fn android(&self) -> Option<String> {
        self.shape.map(|shape| android_binding(shape, &self.text))
    }
}

/// Android's binding of a member: `shape#fingerprint`, the fingerprint as 16 lowercase hexadecimal digits.
pub fn android_binding(shape: &str, text: &str) -> String {
    format!("{shape}#{:016x}", fingerprint(text))
}

macro_rules! named {
    ($($t:ty => $name:literal),* $(,)?) => {$(
        impl Wire for $t {
            fn write(text: &mut Text) {
                text.push($name)
            }
        }
    )*};
}

named! {
    bool => "bool", i8 => "i8", i16 => "i16", i32 => "i32", i64 => "i64", u16 => "u16", u32 => "u32",
    u64 => "u64", f32 => "f32", f64 => "f64", str => "string", String => "string", () => "()",
    crate::Url => "url", crate::Date => "date", crate::RexcBuffer => "buffer", crate::SharedRef => "ref",
    crate::ActivityId => "activity",
}

impl Wire for u8 {
    fn write(text: &mut Text) {
        text.push("u8")
    }
    const BYTE: bool = true;
}

impl<T: Wire + ?Sized> Wire for &T {
    fn write(text: &mut Text) {
        T::write(text)
    }
}

/// A closure's borrowed argument crosses as an owned one does.
impl<T: Wire + ?Sized> Wire for crate::Borrowed<T> {
    fn write(text: &mut Text) {
        T::write(text)
    }
}

impl<T: Wire> Wire for Option<T> {
    fn write(text: &mut Text) {
        T::write(text);
        text.push("?");
    }
}

impl<T: Wire> Wire for [T] {
    fn write(text: &mut Text) {
        if T::BYTE {
            text.push("bytes");
        } else {
            text.push("[");
            T::write(text);
            text.push("]");
        }
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn write(text: &mut Text) {
        <[T]>::write(text)
    }
}

impl<V: Wire, S> Wire for HashMap<String, V, S> {
    fn write(text: &mut Text) {
        text.push("{string:");
        V::write(text);
        text.push("}");
    }
}

/// A closure's arguments: a tuple of what crosses.
pub trait Arguments {
    fn write(text: &mut Text);
}

macro_rules! arguments {
    ($($name:ident),*) => {
        impl<$($name: Wire),*> Arguments for ($($name,)*) {
            #[allow(unused_variables, unused_mut, unused_assignments)]
            fn write(text: &mut Text) {
                let mut first = true;
                $(
                    if !first {
                        text.push(",");
                    }
                    first = false;
                    $name::write(text);
                )*
            }
        }
    };
}

arguments!();
arguments!(A);
arguments!(A, B);
arguments!(A, B, C);
arguments!(A, B, C, D);
arguments!(A, B, C, D, E);
arguments!(A, B, C, D, E, F);
arguments!(A, B, C, D, E, F, G);
arguments!(A, B, C, D, E, F, G, H);

#[cfg(not(target_arch = "wasm32"))]
impl<A: Arguments + crate::closure::ClosureArgs, R: Wire> Wire for crate::Closure<A, R> {
    fn write(text: &mut Text) {
        text.push("fn(");
        A::write(text);
        text.push(")->");
        R::write(text);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<A: Arguments, R: Wire> Wire for crate::AsyncClosure<A, R> {
    fn write(text: &mut Text) {
        text.push("async fn(");
        A::write(text);
        text.push(")->");
        R::write(text);
    }
}

#[cfg(target_arch = "wasm32")]
impl<A: Arguments + crate::closure::ClosureArgs, R: Wire> Wire for crate::Closure<A, R> {
    fn write(text: &mut Text) {
        text.push("fn(");
        A::write(text);
        text.push(")->");
        R::write(text);
    }
}

#[cfg(target_arch = "wasm32")]
impl<A: Arguments, R: Wire> Wire for crate::AsyncClosure<A, R> {
    fn write(text: &mut Text) {
        text.push("async fn(");
        A::write(text);
        text.push(")->");
        R::write(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        assert_eq!(Text::of::<Vec<u8>>(), "bytes");
        assert_eq!(Text::of::<Option<&[i32]>>(), "[i32]?");
        assert_eq!(Text::of::<HashMap<String, Option<String>>>(), "{string:string?}");
        assert_eq!(Text::of::<crate::Closure<(i32, String), bool>>(), "fn(i32,string)->bool");
        assert_eq!(
            Text::of::<crate::Closure<(crate::Borrowed<[u8]>, crate::Borrowed<str>), Vec<u8>>>(),
            Text::of::<crate::Closure<(Vec<u8>, String), Vec<u8>>>(),
        );
        assert_eq!(function(true, &[<&str as Wire>::write], <() as Wire>::write), "async (string)->()");
        assert_eq!(format!("{:016x}", fingerprint("")), "cbf29ce484222325");
    }

    #[test]
    fn case_record_does_not_shadow_nested_type_name() {
        let mut text = Text::default();
        text.union(
            "Dispatch",
            &[(
                "WindowAction",
                Some(|t| {
                    t.case_record(
                        "WindowAction",
                        &[("action", |inner| inner.enumeration("WindowAction", &["close", "undo"]))],
                    );
                }),
            )],
        );
        let out = match text.out {
            Sink::String(s) => s,
            Sink::Hash(_) => unreachable!(),
        };
        assert_eq!(out, "Dispatch(WindowAction:WindowAction{action:WindowAction{close|undo}})");
    }
}
