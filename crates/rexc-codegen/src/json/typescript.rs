//! TypeScript types of JSON values, and how they are written.

use crate::typescript::{doc, literal, property};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ts {
    /// A type written as it is: `string`, `null`, a string literal, a type parameter.
    Text(String),
    /// A declared type, with its arguments.
    Named(String, Vec<Ts>),
    Array(Box<Ts>),
    Tuple(Vec<Ts>),
    /// A map: its keys and values. The keys of an enum need not all be there.
    Map(Box<Ts>, Box<Ts>),
    Object(Vec<Property>),
    /// What is flattened into an object.
    And(Vec<Ts>),
    /// The cases of a union, each with its documentation.
    Or(Vec<(Option<String>, Ts)>),
    /// A flattened value that may be left out.
    Partial(Box<Ts>),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Property {
    pub name: String,
    pub optional: bool,
    pub ty: Ts,
    pub doc: Option<String>,
}

/// The name of the type for a value that can be any JSON.
pub(super) const JSON_VALUE: &str = "JsonValue";
pub(super) const JSON_VALUE_TYPE: &str =
    "export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };";

impl Ts {
    pub fn text(text: &str) -> Ts {
        Ts::Text(text.to_string())
    }

    pub fn string(value: &str) -> Ts {
        Ts::Text(literal(value))
    }

    fn is_null(&self) -> bool {
        matches!(self, Ts::Text(text) if text == "null")
    }

    /// `Option<self>`.
    pub fn or_null(self) -> Ts {
        match self {
            null if null.is_null() => null,
            Ts::Or(cases) if cases.iter().any(|(_, case)| case.is_null()) => Ts::Or(cases),
            inner => Ts::Or(vec![(None, inner), (None, Ts::text("null"))]),
        }
    }

    /// The type without `null`, for a value that is left out when it would be that.
    pub fn without_null(self) -> Ts {
        match self {
            Ts::Or(mut cases) => {
                cases.retain(|(_, case)| !case.is_null());
                if cases.len() == 1 {
                    cases.remove(0).1
                } else {
                    Ts::Or(cases)
                }
            }
            other => other,
        }
    }

    /// `self` with the entries of `other` in the same object.
    pub fn and(self, other: Ts) -> Ts {
        match (self, other) {
            (Ts::Object(own), other) if own.is_empty() => other,
            (own, Ts::Object(other)) if other.is_empty() => own,
            // The JSON of `()`: nothing to add.
            (own, other) if other.is_null() => own,
            (Ts::Object(mut own), Ts::Object(other)) => {
                own.extend(other);
                Ts::Object(own)
            }
            (own, Ts::And(parts)) => parts.into_iter().fold(own, Ts::and),
            (Ts::And(mut parts), other) => {
                parts.push(other);
                Ts::And(parts)
            }
            (own, other) => Ts::And(vec![own, other]),
        }
    }

    /// Visits every type in it.
    pub fn each(&self, visit: &mut impl FnMut(&Ts)) {
        visit(self);
        match self {
            Ts::Text(_) => {}
            Ts::Array(inner) | Ts::Partial(inner) => inner.each(visit),
            Ts::Map(key, value) => {
                key.each(visit);
                value.each(visit);
            }
            Ts::Named(_, parts) | Ts::Tuple(parts) | Ts::And(parts) => parts.iter().for_each(|part| part.each(visit)),
            Ts::Object(properties) => properties.iter().for_each(|property| property.ty.each(visit)),
            Ts::Or(cases) => cases.iter().for_each(|(_, case)| case.each(visit)),
        }
    }

    /// The declared types it names.
    pub fn names(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        self.each(&mut |ty| {
            if let Ts::Named(name, _) = ty {
                names.insert(name.clone());
            }
        });
        names
    }

    pub fn mentions(&self, text: &str) -> bool {
        let mut found = false;
        self.each(&mut |ty| found |= matches!(ty, Ts::Text(own) if own == text));
        found
    }
}

/// Writes types with the declared ones in `inputs` taken from the namespace of what Rust accepts.
pub(super) struct Printer<'a> {
    pub inputs: &'a BTreeSet<String>,
    pub namespace: &'a str,
    /// What the declared types are in, with its dot, for a file that imports them.
    pub from: &'a str,
}

impl Printer<'_> {
    /// `export type <name> = ...;` with its documentation.
    pub fn declaration(&self, name: &str, parameters: &[String], docs: Option<&str>, ty: &Ts) -> String {
        let parameters = if parameters.is_empty() { String::new() } else { format!("<{}>", parameters.join(", ")) };
        let mut out = doc("", docs, &[]);
        let documented = matches!(ty, Ts::Or(cases) if cases.iter().any(|(doc, _)| doc.is_some()));
        let long = |text: String| text.len() > 80 || text.contains('\n');
        match ty {
            Ts::Or(cases) if cases.len() > 1 && (documented || long(self.ty(ty, ""))) => {
                out.push_str(&format!("export type {name}{parameters} ="));
                for (docs, case) in cases {
                    out.push('\n');
                    out.push_str(&doc("  ", docs.as_deref(), &[]));
                    out.push_str(&format!("  | {}", self.ty(case, "    ")));
                }
                out.push_str(";\n");
            }
            _ => out.push_str(&format!("export type {name}{parameters} = {};\n", self.ty(ty, ""))),
        }
        out
    }

    /// `ty`, whose further lines start with `indent`.
    pub fn ty(&self, ty: &Ts, indent: &str) -> String {
        match ty {
            Ts::Text(text) if text == JSON_VALUE => format!("{}{text}", self.from),
            Ts::Text(text) => text.clone(),
            Ts::Named(name, arguments) => {
                let from = self.from;
                let name = if self.inputs.contains(name) {
                    format!("{from}{}.{name}", self.namespace)
                } else {
                    format!("{from}{name}")
                };
                if arguments.is_empty() {
                    return name;
                }
                format!("{name}<{}>", self.list(arguments, indent, ", "))
            }
            Ts::Array(inner) => format!("{}[]", self.grouped(inner, indent)),
            Ts::Tuple(parts) => format!("[{}]", self.list(parts, indent, ", ")),
            // A literal type and not `Record`, through which a type can't refer to itself.
            Ts::Map(key, value) => match &**key {
                Ts::Text(key) if key == "string" || key == "number" => {
                    format!("{{ [key: {key}]: {} }}", self.ty(value, indent))
                }
                key => format!("{{ [key in {}]?: {} }}", self.ty(key, indent), self.ty(value, indent)),
            },
            Ts::Object(properties) if properties.is_empty() => "{}".to_string(),
            Ts::Object(properties) => {
                let inner = format!("{indent}  ");
                let mut out = "{\n".to_string();
                for Property { name, optional, ty, doc: docs } in properties {
                    out.push_str(&doc(&inner, docs.as_deref(), &[]));
                    let optional = if *optional { "?" } else { "" };
                    out.push_str(&format!("{inner}{}{optional}: {};\n", property(name), self.ty(ty, &inner)));
                }
                out.push_str(&format!("{indent}}}"));
                out
            }
            Ts::And(parts) => {
                let parts: Vec<_> = parts.iter().map(|part| self.grouped(part, indent)).collect();
                parts.join(" & ")
            }
            Ts::Or(cases) if cases.is_empty() => "never".to_string(),
            Ts::Or(cases) => {
                let cases: Vec<_> = cases.iter().map(|(_, case)| self.ty(case, indent)).collect();
                cases.join(" | ")
            }
            Ts::Partial(inner) => format!("Partial<{}>", self.ty(inner, indent)),
        }
    }

    fn list(&self, parts: &[Ts], indent: &str, between: &str) -> String {
        parts.iter().map(|part| self.ty(part, indent)).collect::<Vec<_>>().join(between)
    }

    fn grouped(&self, ty: &Ts, indent: &str) -> String {
        let text = self.ty(ty, indent);
        match ty {
            Ts::Or(cases) if cases.len() > 1 => format!("({text})"),
            Ts::And(_) => format!("({text})"),
            _ => text,
        }
    }
}
