//! Types that Rust declares and Swift or Kotlin use: a crate's records, enums and unions (REXC.md section 5.4),
//! written once in Rust, become the Swift a module uses (`@RexcRecord` structs, `RexcEnum` enums, `@RexcUnion` enums)
//! and the Kotlin (`@Record` classes, `Enumerable` enums, `@Union` sealed interfaces), which read and write the same
//! bytes as the Rust codec the derives expand to.
//!
//! What a declaration may be: a `pub struct` with named fields (a record), a `pub enum` whose variants carry nothing
//! (an enum, crossing by its Swift case name), or a `pub enum` whose variants carry values (a union: a variant with no
//! value is a tag, `V(T)` or `V { x: T }` carries one value, `V { x: T, y: U }` carries its fields as the record `V`).
//! Field types: `bool`, `i8`…`i64`, `u8`…`u64`, `f32`, `f64`, `String`, `Vec<u8>` (Swift `Data`), `Vec<T>`,
//! `Option<T>`, `HashMap<String, T>`, `rexc::Url`, `rexc::Date` and the other declared types. Anything else is an
//! error naming the type and the field.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

pub use rexc_decl::{CaseStyle, RustType, Shape, UnionCase};

/// The types a Rust source file declares, in order, or those of several files ([`RustTypes::parse_files`]).
pub struct RustTypes {
    pub types: Vec<RustType>,
    /// The doc comments of the declarations, by [`RustTypes::doc`]'s keys.
    docs: BTreeMap<String, String>,
    /// For each type another crate owns ([`RustTypes::parse_files_using`]), the Kotlin package that crate writes it in:
    /// this crate uses it but writes no Swift, Kotlin or codec for it.
    elsewhere: Vec<Option<String>>,
    /// The Kotlin package of each type this crate writes, when they go to several ([`RustTypes::place`]); a type
    /// not here goes to the package [`RustTypes::kotlin`] is asked for.
    placed: BTreeMap<String, String>,
}

/// The types of a record's fields, or of the values a union's cases carry.
fn shapes(ty: &RustType) -> Vec<&Shape> {
    match ty {
        RustType::Record { fields, .. } => fields.iter().map(|(_, shape)| shape).collect(),
        RustType::Union { cases, .. } => cases.iter().flat_map(|case| &case.values).map(|(_, shape)| shape).collect(),
        RustType::Enum { .. } => Vec::new(),
    }
}

/// A name that a type's Kotlin mentions.
#[derive(Clone, Copy)]
enum KotlinName<'a> {
    /// A type a Rexc crate declares, by its name.
    Declared(&'a str),
    /// A type or annotation of Kotlin's or Rexc's library, by its full name.
    Library(&'a str),
}

impl<'a> KotlinName<'a> {
    fn short(self) -> &'a str {
        match self {
            KotlinName::Declared(name) => name,
            KotlinName::Library(path) => path.rsplit('.').next().unwrap(),
        }
    }
}

impl RustTypes {
    /// The doc comment Rust gives a declaration: `Type`, `Type.field`, `Type::Case` (an enum or union case), or
    /// `Type::Case.field` (`value` for a tuple case's one value).
    pub fn doc(&self, key: &str) -> Option<&str> {
        self.docs.get(key).map(String::as_str)
    }

    /// The types of a crate's declarations (`own`), which this crate writes, and those of the Rexc crates it uses, each
    /// with the Kotlin package that crate writes them in.
    pub fn from_declarations(
        own: &rexc_decl::Declarations,
        used: &[(&rexc_decl::Declarations, &BTreeMap<String, String>)],
    ) -> RustTypes {
        let mut types = own.types.clone();
        let mut docs = own.docs.clone();
        let mut elsewhere = vec![None; types.len()];
        for (declarations, package) in used {
            types.extend(declarations.types.iter().cloned());
            for (name, doc) in &declarations.docs {
                docs.entry(name.clone()).or_insert_with(|| doc.clone());
            }
            elsewhere.extend(declarations.types.iter().map(|ty| Some(package[ty.name()].clone())));
        }
        RustTypes { elsewhere, types, docs, placed: BTreeMap::new() }
    }

    /// Puts each named type in a Kotlin package: [`RustTypes::kotlin`] of a package writes only the types placed there
    /// (and those placed nowhere), and imports the others.
    pub fn place(&mut self, placed: BTreeMap<String, String>) {
        self.placed = placed;
    }

    /// Whether the Kotlin of `ty` goes in `package`.
    fn writes_in(&self, ty: &RustType, package: &str, default: &str) -> bool {
        self.writes(ty) && self.placed.get(ty.name()).map_or(default, String::as_str) == package
    }

    /// Whether this crate writes `ty`'s Swift, Kotlin and codec: not when another crate owns it.
    fn writes(&self, ty: &RustType) -> bool {
        let index = self.types.iter().position(|t| t.name() == ty.name()).expect("a declared type");
        self.elsewhere[index].is_none()
    }

    fn find(&self, name: &str) -> Option<&RustType> {
        self.types.iter().find(|t| t.name() == name)
    }

    /// The Swift declarations, one file.
    pub(crate) fn swift(&self, selected: &BTreeSet<String>) -> Result<String, String> {
        let mut out = String::from(
            "// Generated by rexc-codegen from the Rust declarations. Don't edit.\nimport Foundation\nimport RexcCore\n#if REXC_NODE\nimport RexcNodeAPI\n#endif\n",
        );
        for ty in self.types.iter().filter(|t| selected.contains(t.name()) && self.writes(t)) {
            out.push('\n');
            match ty {
                RustType::Record { name, fields } => {
                    out.push_str(&swift_doc(self.doc(name), ""));
                    writeln!(out, "@RexcRecord\nnonisolated public struct {name} {{").unwrap();
                    for (field, shape) in fields {
                        out.push_str(&swift_doc(self.doc(&format!("{name}.{field}")), "  "));
                        writeln!(
                            out,
                            "  public var {}: {} = {}",
                            swift_identifier(&lower_camel(field)),
                            Self::swift_type(shape),
                            self.default(shape, 0)?
                        )
                        .unwrap();
                    }
                    writeln!(out, "}}").unwrap();
                }
                RustType::Enum { name, cases } => {
                    out.push_str(&swift_doc(self.doc(name), ""));
                    writeln!(out, "nonisolated public enum {name}: String, Sendable, RexcEnum {{").unwrap();
                    for case in cases {
                        out.push_str(&swift_doc(self.doc(&format!("{name}::{case}")), "  "));
                        writeln!(out, "  case {}", swift_identifier(&lower_camel_ident(case))).unwrap();
                    }
                    writeln!(out, "}}").unwrap();
                }
                RustType::Union { name, cases } => {
                    out.push_str(&swift_doc(self.doc(name), ""));
                    writeln!(out, "@RexcUnion\nnonisolated public enum {name} {{").unwrap();
                    for case in cases {
                        let swift_case = swift_identifier(&lower_camel_ident(&case.name));
                        out.push_str(&swift_doc(self.union_case_doc(name, case).as_deref(), "  "));
                        match case.style {
                            CaseStyle::Unit => writeln!(out, "  case {swift_case}").unwrap(),
                            CaseStyle::Tuple => {
                                writeln!(out, "  case {swift_case}({})", Self::swift_type(&case.values[0].1)).unwrap()
                            }
                            CaseStyle::Named => {
                                let values: Vec<String> = case
                                    .values
                                    .iter()
                                    .map(|(field, shape)| {
                                        format!(
                                            "{}: {}",
                                            swift_identifier(&lower_camel(field)),
                                            Self::swift_type(shape)
                                        )
                                    })
                                    .collect();
                                writeln!(out, "  case {swift_case}({})", values.join(", ")).unwrap()
                            }
                        }
                    }
                    writeln!(out, "}}").unwrap();
                }
            }
        }
        Ok(out)
    }

    /// A union case's doc comment for Swift: the case's, then a `- name: doc` line per documented value (`value` for a
    /// tuple case's one value), which Swift shows as the associated value's.
    fn union_case_doc(&self, union: &str, case: &UnionCase) -> Option<String> {
        let mut doc = self.doc(&format!("{union}::{}", case.name)).map(str::to_string);
        for (field, _) in &case.values {
            let Some(value_doc) = self.doc(&format!("{union}::{}.{field}", case.name)) else { continue };
            let label = if case.style == CaseStyle::Tuple { "value".to_string() } else { lower_camel(field) };
            let line = format!("- {label}: {}", value_doc.replace('\n', " "));
            doc = Some(match doc {
                Some(doc) => format!("{doc}\n\n{line}"),
                None => line,
            });
        }
        doc
    }

    pub(crate) fn swift_type(shape: &Shape) -> String {
        match shape {
            Shape::Scalar(rust) => swift_scalar(rust).to_string(),
            Shape::String => "String".into(),
            Shape::Data => "Data".into(),
            Shape::Activity => "ActivityId".into(),
            Shape::Url => "URL".into(),
            Shape::Date => "Date".into(),
            Shape::Optional(inner) => format!("{}?", Self::swift_type(inner)),
            Shape::Array(inner) => format!("[{}]", Self::swift_type(inner)),
            Shape::Dictionary(inner) => format!("[String: {}]", Self::swift_type(inner)),
            Shape::JsOption(inner) => format!("JsOption<{}>", Self::swift_type(inner)),
            Shape::OrderedMap(inner) => format!("OrderedMap<{}>", Self::swift_type(inner)),
            Shape::JsonValue => "JsonValue".into(),
            Shape::Named(name) => name.clone(),
        }
    }

    /// A Swift default for a record field, which Expo's `@Record` needs for `init()`.
    fn default(&self, shape: &Shape, depth: usize) -> Result<String, String> {
        if depth > 16 {
            return Err("a record field's type contains itself with no optional between: it has no default".into());
        }
        Ok(match shape {
            Shape::Scalar("bool") => "false".into(),
            Shape::Scalar(_) => "0".into(),
            Shape::String => "\"\"".into(),
            Shape::Data => "Data()".into(),
            Shape::Activity => "ActivityId(0)".into(),
            Shape::Url => "URL(fileURLWithPath: \"/\")".into(),
            Shape::Date => "Date(timeIntervalSince1970: 0)".into(),
            Shape::Optional(_) => "nil".into(),
            Shape::Array(_) => "[]".into(),
            Shape::Dictionary(_) => "[:]".into(),
            Shape::JsOption(_) => ".undefined".into(),
            Shape::OrderedMap(_) => "OrderedMap()".into(),
            Shape::JsonValue => ".undefined".into(),
            Shape::Named(name) => match self.find(name) {
                Some(RustType::Record { .. }) => format!("{name}()"),
                Some(RustType::Enum { cases, .. }) => format!(".{}", swift_identifier(&lower_camel_ident(&cases[0]))),
                Some(RustType::Union { cases, .. }) => {
                    let case = &cases[0];
                    let swift_case = swift_identifier(&lower_camel_ident(&case.name));
                    match case.style {
                        CaseStyle::Unit => format!(".{swift_case}"),
                        CaseStyle::Tuple => format!(".{swift_case}({})", self.default(&case.values[0].1, depth + 1)?),
                        CaseStyle::Named => {
                            let values = case
                                .values
                                .iter()
                                .map(|(field, shape)| {
                                    Ok(format!(
                                        "{}: {}",
                                        swift_identifier(&lower_camel(field)),
                                        self.default(shape, depth + 1)?
                                    ))
                                })
                                .collect::<Result<Vec<_>, String>>()?;
                            format!(".{swift_case}({})", values.join(", "))
                        }
                    }
                }
                None => return Err(format!("{name} is not declared")),
            },
        })
    }

    /// [`RustTypes::kotlin`] of the types placed in `package` ([`RustTypes::place`]), where the unplaced ones go to
    /// `default`.
    pub(crate) fn kotlin_in(
        &self,
        package: &str,
        default: &str,
        selected: &BTreeSet<String>,
    ) -> Result<String, String> {
        let mut body = String::new();
        let (mut record, mut enumerable, mut union, mut tag, mut rexc_union) = (false, false, false, false, false);
        let types = || self.types.iter().filter(|t| selected.contains(t.name()) && self.writes_in(t, package, default));
        for ty in types() {
            body.push('\n');
            match ty {
                RustType::Record { name, fields } => {
                    if fields.is_empty() {
                        return Err(format!("{name} has no fields: a Kotlin record needs one"));
                    }
                    record = true;
                    let fields = self
                        .kotlin_fields(fields, name, &|name| Ok(name.short().to_string()))
                        .map_err(|e| format!("{name}.{e}"))?;
                    body.push_str(&kdoc(self.doc(name), ""));
                    writeln!(body, "@Record\ndata class {name}(\n{fields})").unwrap();
                }
                RustType::Enum { name, cases } => {
                    enumerable = true;
                    body.push_str(&kdoc(self.doc(name), ""));
                    writeln!(body, "enum class {name}(val value: String) : Enumerable {{").unwrap();
                    for case in cases {
                        body.push_str(&kdoc(self.doc(&format!("{name}::{case}")), "  "));
                        writeln!(body, "  {}({:?}),", screaming_snake(case), lower_camel_ident(case)).unwrap();
                    }
                    writeln!(body, "}}").unwrap();
                }
                RustType::Union { name, cases } => {
                    let ambiguity = self.javascript_ambiguity(cases);
                    if let Some(reason) = &ambiguity {
                        rexc_union = true;
                        writeln!(body, "// JavaScript can't pass it: {reason}. Not an error: Kotlin and Rust pass a @RexcUnion; mark the members that use it @RS, or give the cases values JavaScript tells apart to make it an @Union.").unwrap();
                    } else {
                        union = true;
                    }
                    body.push_str(&kdoc(self.doc(name), ""));
                    body.push_str(if ambiguity.is_some() { "@RexcUnion\n" } else { "@Union\n" });
                    writeln!(body, "sealed interface {name} {{").unwrap();
                    let qualified = self.qualifier(cases, package, default);
                    let annotation = |name| qualified(KotlinName::Library(name));
                    let tag_annotation = annotation("io.github.expo.modules.v2.Tag")?;
                    let record_annotation = annotation("io.github.expo.modules.v2.Record")?;
                    let inline_annotation = annotation("kotlin.jvm.JvmInline")?;
                    for case in cases {
                        let variant = &case.name;
                        let case_doc = self.doc(&format!("{name}::{variant}"));
                        match case.values.as_slice() {
                            [] => {
                                tag = true;
                                body.push_str(&kdoc(case_doc, "  "));
                                writeln!(
                                    body,
                                    "  @{tag_annotation}({:?})\n  data object {variant} : {name}\n",
                                    lower_camel_ident(variant)
                                )
                                .unwrap();
                            }
                            [(field, shape)] => {
                                let value =
                                    if case.style == CaseStyle::Tuple { "value".into() } else { lower_camel(field) };
                                let ty = self
                                    .kotlin_type_with(shape, &qualified)
                                    .map_err(|e| format!("{name}::{variant}: {e}"))?;
                                let value_doc = self
                                    .doc(&format!("{name}::{variant}.{field}"))
                                    .map(|doc| format!("@property {value} {doc}"));
                                let doc = match (case_doc, value_doc) {
                                    (Some(case), Some(value)) => Some(format!("{case}\n\n{value}")),
                                    (case, value) => case.map(str::to_string).or(value),
                                };
                                body.push_str(&kdoc(doc.as_deref(), "  "));
                                writeln!(
                                    body,
                                    "  @{inline_annotation}\n  value class {variant}(val {}: {ty}) : {name}\n",
                                    kotlin_identifier(&value)
                                )
                                .unwrap();
                            }
                            values => {
                                record = true;
                                let fields = self
                                    .kotlin_fields(values, &format!("{name}::{variant}"), &qualified)
                                    .map_err(|e| format!("{name}::{variant}.{e}"))?
                                    .lines()
                                    .map(|line| format!("  {line}\n"))
                                    .collect::<String>();
                                body.push_str(&kdoc(case_doc, "  "));
                                writeln!(
                                    body,
                                    "  @{record_annotation}\n  data class {variant}(\n{fields}  ) : {name}\n"
                                )
                                .unwrap();
                            }
                        }
                    }
                    // The blank line after the last case.
                    body.pop();
                    writeln!(body, "}}").unwrap();
                }
            }
        }
        let mut out = format!(
            "// Generated by rexc-codegen from the Rust declarations. Don't edit: change them and generate again.\npackage {package}\n\n"
        );
        for (used, import) in [(enumerable, "Enumerable"), (record, "Record"), (tag, "Tag"), (union, "Union")] {
            if used {
                writeln!(out, "import io.github.expo.modules.v2.{import}").unwrap();
            }
        }
        if rexc_union {
            writeln!(out, "import dev.improve.rexc.RexcUnion").unwrap();
        }
        // Rexc's own types that these use, such as `ActivityId` and `JsOption`.
        let library = RefCell::new(BTreeSet::new());
        for shape in types().flat_map(shapes) {
            self.kotlin_type_with(shape, &|name| {
                if let KotlinName::Library(path) = name {
                    if path.starts_with("dev.improve.rexc.") {
                        library.borrow_mut().insert(path.to_string());
                    }
                }
                Ok(String::new())
            })?;
        }
        for path in library.into_inner() {
            writeln!(out, "import {path}").unwrap();
        }
        // The types another crate owns that these use, from the package it writes them in.
        let mut used = BTreeSet::new();
        for ty in types() {
            let mut named = Vec::new();
            shapes(ty).into_iter().for_each(|shape| shape.names(&mut named));
            for name in named {
                let index = self.types.iter().position(|t| t.name() == name).expect("checked when parsed");
                let owner = self.elsewhere[index]
                    .as_deref()
                    .or_else(|| Some(self.placed.get(name.as_str()).map_or(default, String::as_str)));
                if let Some(owner) = owner.filter(|owner| !owner.is_empty() && *owner != package) {
                    used.insert(format!("{owner}.{name}"));
                }
            }
        }
        for import in used {
            writeln!(out, "import {import}").unwrap();
        }
        out.push_str(&body);
        Ok(out)
    }

    /// A record's fields as Kotlin constructor properties, one per line.
    fn kotlin_fields(
        &self,
        fields: &[(String, Shape)],
        owner: &str,
        named: &dyn Fn(KotlinName) -> Result<String, String>,
    ) -> Result<String, String> {
        let mut out = String::new();
        for (field, shape) in fields {
            let doc = self.doc(&format!("{owner}.{field}"));
            let doc = match (doc, unsigned_range(shape)) {
                (doc, None) => doc.map(str::to_owned),
                (None, Some(range)) => Some(range),
                (Some(doc), Some(range)) => Some(format!("{doc}\n\n{range}")),
            };
            out.push_str(&kdoc(doc.as_deref(), "  "));
            let ty = self.kotlin_type_with(shape, named).map_err(|e| format!("{field}: {e}"))?;
            writeln!(out, "  val {}: {ty},", kotlin_identifier(&lower_camel(field))).unwrap();
        }
        Ok(out)
    }

    pub(crate) fn kotlin_type(&self, shape: &Shape) -> Result<String, String> {
        self.kotlin_type_with(shape, &|name| Ok(name.short().to_string()))
    }

    /// The Kotlin name of a type or annotation in a union that has a case of the same name, such as `List`: inside the
    /// sealed type the bare name is the case, so it is written with its package.
    fn qualifier<'a>(
        &'a self,
        cases: &'a [UnionCase],
        package: &'a str,
        default: &'a str,
    ) -> impl Fn(KotlinName) -> Result<String, String> + 'a {
        move |name| {
            if !cases.iter().any(|case| case.name == name.short()) {
                return Ok(name.short().to_string());
            }
            let name = match name {
                KotlinName::Library(path) => return Ok(path.to_string()),
                KotlinName::Declared(name) => name,
            };
            let index = self.types.iter().position(|t| t.name() == name).expect("checked when parsed");
            let owner = self.elsewhere[index]
                .as_deref()
                .unwrap_or_else(|| self.placed.get(name).map_or(default, String::as_str));
            let owner = if owner.is_empty() { package } else { owner };
            if owner.is_empty() {
                return Err(format!(
                    "{name} is a case of this union and the type of a field, which Kotlin can only tell apart with a \
                     package: set `kotlin-package`, or rename the case"
                ));
            }
            Ok(format!("{owner}.{name}"))
        }
    }

    fn kotlin_type_with(
        &self,
        shape: &Shape,
        named: &dyn Fn(KotlinName) -> Result<String, String>,
    ) -> Result<String, String> {
        let library = |path| named(KotlinName::Library(path));
        Ok(match shape {
            Shape::Scalar(rust) => library(match *rust {
                "bool" => "kotlin.Boolean",
                "i8" => "kotlin.Byte",
                "i16" => "kotlin.Short",
                "i32" => "kotlin.Int",
                "i64" => "kotlin.Long",
                "f32" => "kotlin.Float",
                "f64" => "kotlin.Double",
                // Kotlin's unsigned integers don't cross: the signed type that holds every value does, and Rust's
                // codec refuses a value outside the range (`ERR_REXC_DECODE`).
                "u8" | "u16" => "kotlin.Int",
                "u32" => "kotlin.Long",
                unsigned => {
                    return Err(format!(
                        "`{unsigned}` has no Kotlin form: Kotlin's widest integer that crosses is Long (i64). Use i64, \
                         or a String for values past i64::MAX"
                    ))
                }
            })?,
            Shape::String => library("kotlin.String")?,
            Shape::Data => library("kotlin.ByteArray")?,
            Shape::Activity => library("dev.improve.rexc.ActivityId")?,
            Shape::Url | Shape::Date => {
                return Err("rexc::Url and rexc::Date have no Kotlin form: use a String or an i64".into())
            }
            Shape::Optional(inner) if matches!(**inner, Shape::Optional(_)) => {
                return Err("an optional of an optional has no Kotlin form".into())
            }
            Shape::Optional(inner) => format!("{}?", self.kotlin_type_with(inner, named)?),
            Shape::Array(inner) => {
                format!("{}<{}>", library("kotlin.collections.List")?, self.kotlin_type_with(inner, named)?)
            }
            Shape::Dictionary(inner) => format!(
                "{}<{}, {}>",
                library("kotlin.collections.Map")?,
                library("kotlin.String")?,
                self.kotlin_type_with(inner, named)?
            ),
            Shape::JsOption(inner) => {
                format!("{}<{}>", library("dev.improve.rexc.JsOption")?, self.kotlin_type_with(inner, named)?)
            }
            Shape::OrderedMap(inner) => {
                format!("{}<{}>", library("dev.improve.rexc.OrderedMap")?, self.kotlin_type_with(inner, named)?)
            }
            Shape::JsonValue => library("dev.improve.rexc.JsonValue")?,
            Shape::Named(name) => named(KotlinName::Declared(name))?,
        })
    }

    /// Why JavaScript can't tell the cases of a union apart, or `None` when it may: then Kotlin declares it an
    /// `@Union`, which JavaScript passes too, and otherwise a `@RexcUnion`. A JavaScript value goes to the first case
    /// that takes it, so Expo's `@Union` rejects a case an earlier one takes every value of, and a case whose single
    /// value is optional. This finds only cases it is sure of, all of which the compiler plugin rejects, so a union
    /// that compiled as an `@Union` stays one.
    pub fn javascript_ambiguity<'a>(&'a self, cases: &'a [UnionCase]) -> Option<String> {
        #[derive(PartialEq)]
        enum Kind<'a> {
            Tag,
            Boolean,
            Number(&'a str),
            Text,
            Enum,
            Binary,
            Array,
            Map,
            Record(Vec<&'a str>),
            Other,
        }
        let required = |fields: &'a [(String, Shape)]| -> Vec<&'a str> {
            fields.iter().filter(|(_, s)| !matches!(s, Shape::Optional(_))).map(|(f, _)| f.as_str()).collect()
        };
        let kind = |case: &'a UnionCase| -> Kind<'a> {
            match case.values.as_slice() {
                [] => Kind::Tag,
                [(_, shape)] => match shape {
                    Shape::Scalar("bool") => Kind::Boolean,
                    Shape::Scalar(n @ ("i32" | "i64" | "f32" | "f64")) => Kind::Number(n),
                    Shape::String => Kind::Text,
                    Shape::Data => Kind::Binary,
                    Shape::Array(_) => Kind::Array,
                    Shape::Dictionary(_) => Kind::Map,
                    Shape::Named(name) => match self.types.iter().find(|t| t.name() == name) {
                        Some(RustType::Record { fields, .. }) => Kind::Record(required(fields)),
                        Some(RustType::Enum { .. }) => Kind::Enum,
                        _ => Kind::Other,
                    },
                    _ => Kind::Other,
                },
                values => Kind::Record(required(values)),
            }
        };
        if let Some(case) = cases.iter().find(|c| matches!(c.values.as_slice(), [(_, Shape::Optional(_))])) {
            return Some(format!("{}'s single value is optional, and JavaScript's null would pick no case", case.name));
        }
        for case in cases {
            if let [(_, Shape::Named(name))] = case.values.as_slice() {
                if let Some(RustType::Union { .. }) = self.types.iter().find(|t| t.name() == name) {
                    return Some(format!(
                        "{} holds the union {name}, and JavaScript can't pick a case inside a case",
                        case.name
                    ));
                }
            }
        }
        for (at, later) in cases.iter().enumerate() {
            for earlier in &cases[..at] {
                let (mine, theirs) = (kind(earlier), kind(later));
                let same_value = match (earlier.values.as_slice(), later.values.as_slice()) {
                    ([(_, a)], [(_, b)]) => a == b,
                    _ => false,
                };
                let shadows = same_value
                    || match (&mine, &theirs) {
                        (Kind::Boolean, Kind::Boolean) => true,
                        (Kind::Number("f32" | "f64"), Kind::Number(_)) => true,
                        (Kind::Number("i64"), Kind::Number("i32" | "i64")) => true,
                        (Kind::Number("i32"), Kind::Number("i32")) => true,
                        (Kind::Text, Kind::Text | Kind::Tag | Kind::Enum) => true,
                        (Kind::Map, Kind::Record(_)) => true,
                        (Kind::Record(mine), Kind::Record(theirs)) => mine.iter().all(|f| theirs.contains(f)),
                        _ => false,
                    };
                if shadows {
                    return Some(format!("{} takes every value {} would", earlier.name, later.name));
                }
            }
        }
        None
    }
}

pub(crate) fn kotlin_identifier(name: &str) -> String {
    if rexc_decl::names::KOTLIN_KEYWORDS.contains(&name) {
        format!("`{name}`")
    } else {
        name.to_string()
    }
}

/// A Rust variant (`OpenConnection`) as a Kotlin enum entry (`OPEN_CONNECTION`).
pub(crate) fn screaming_snake(name: &str) -> String {
    let mut out = String::new();
    for (index, character) in name.chars().enumerate() {
        if character.is_uppercase() && index > 0 {
            out.push('_');
        }
        out.extend(character.to_uppercase());
    }
    out
}

fn swift_scalar(rust: &str) -> &'static str {
    match rust {
        "bool" => "Bool",
        "i8" => "Int8",
        "i16" => "Int16",
        "i32" => "Int32",
        "i64" => "Int",
        "u8" => "UInt8",
        "u16" => "UInt16",
        "u32" => "UInt32",
        "u64" => "UInt",
        "f32" => "Float",
        _ => "Double",
    }
}

/// `pinch_strength` -> `pinchStrength`.
pub(crate) fn lower_camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for character in name.chars() {
        if character == '_' {
            upper = true;
        } else if upper {
            out.extend(character.to_uppercase());
            upper = false;
        } else {
            out.push(character);
        }
    }
    out
}

pub(crate) fn swift_identifier(name: &str) -> String {
    if rexc_decl::names::SWIFT_KEYWORDS.contains(&name) {
        format!("`{name}`")
    } else {
        name.to_string()
    }
}

/// A Rust variant (`OnBattery`) as a Swift case (`onBattery`).
pub(crate) fn lower_camel_ident(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A Swift doc comment (`///`) of `doc` at `indent`, ending in a newline; nothing without one.
fn swift_doc(doc: Option<&str>, indent: &str) -> String {
    let Some(doc) = doc else { return String::new() };
    doc.lines()
        .map(|line| if line.is_empty() { format!("{indent}///\n") } else { format!("{indent}/// {line}\n") })
        .collect()
}

/// What a Kotlin field of a Rust unsigned integer may hold (the integer alone, or in an optional, list or map), for
/// its KDoc; `None` for any other field.
fn unsigned_range(shape: &Shape) -> Option<String> {
    let (rust, max) = match shape {
        Shape::Scalar("u8") => ("u8", "255"),
        Shape::Scalar("u16") => ("u16", "65535"),
        Shape::Scalar("u32") => ("u32", "4294967295"),
        Shape::Optional(inner) | Shape::Array(inner) | Shape::Dictionary(inner) => return unsigned_range(inner),
        _ => return None,
    };
    Some(format!("A `{rust}` in Rust: 0 to {max}. Rust refuses another value (`ERR_REXC_DECODE`)."))
}

/// A KDoc comment of `doc` at `indent`, ending in a newline; nothing without one.
fn kdoc(doc: Option<&str>, indent: &str) -> String {
    let Some(doc) = doc else { return String::new() };
    // `*/` would end the comment early.
    let doc = doc.replace("*/", "*&#47;");
    if !doc.contains('\n') {
        return format!("{indent}/** {doc} */\n");
    }
    let mut out = format!("{indent}/**\n");
    for line in doc.lines() {
        if line.is_empty() {
            out.push_str(&format!("{indent} *\n"));
        } else {
            out.push_str(&format!("{indent} * {line}\n"));
        }
    }
    out.push_str(&format!("{indent} */\n"));
    out
}
