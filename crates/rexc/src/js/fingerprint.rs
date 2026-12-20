//! Walk compiled Rust types once per descriptor to match rexc-decl's extend_rust_fingerprint.
use std::any::TypeId;
use std::collections::{BTreeSet, HashSet};

#[derive(Default)]
pub struct Dependencies {
    visited: HashSet<TypeId>,
    entries: BTreeSet<(&'static str, u64)>,
}
impl Dependencies {
    pub fn visit<T: Visit + ?Sized + 'static>(&mut self) {
        if self.visited.insert(TypeId::of::<T>()) {
            T::visit(self);
        }
    }
    pub fn add(&mut self, name: &'static str, hash: u64) {
        self.entries.insert((name, hash));
    }
    pub fn finish(self, base: u64) -> u64 {
        if self.entries.is_empty() {
            return base;
        }
        use std::fmt::Write;
        let mut text = format!("{base:016x}");
        for (name, hash) in self.entries {
            let _ = write!(&mut text, ";{name}:{hash:016x}");
        }
        crate::wire::fingerprint(&text)
    }
}

pub trait Visit {
    fn visit(deps: &mut Dependencies);
}

// Traverse the same concrete types in fields and in function signatures.
// Only named objects and listeners contribute entries to the fingerprint.
macro_rules! scalar {
    ($($ty:ty),*) => {
        $(impl Visit for $ty {
            fn visit(_: &mut Dependencies) {}
        })*
    };
}
scalar!((), bool, i8, i16, i32, i64, u8, u16, u32, u64, f32, f64, str, String, crate::Url, crate::Date, crate::JsonValue);

macro_rules! container {
    ($($ty:ty),*) => {
        $(impl<T: Visit + 'static> Visit for $ty {
            fn visit(deps: &mut Dependencies) {deps.visit::<T>();}
        })*
    };
}
container!(Vec<T>, [T], Option<T>, std::collections::HashMap<String,T>, crate::JsOption<T>, crate::OrderedMap<T>);

macro_rules! pointer {
    ($($ty:ty),*) => {
        $(impl<T: Visit + ?Sized + 'static> Visit for $ty {
            fn visit(deps: &mut Dependencies) {deps.visit::<T>();}
        })*
    };
}
pointer!(&T, Box<T>, std::sync::Arc<T>);
