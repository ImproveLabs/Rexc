use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use rexc_decl::{codes, ConstantLanguage as Language, Declarations};
use syn::{ext::IdentExt, spanned::Spanned};

use crate::coded;
use crate::rust_types::{lower_camel_ident, screaming_snake, swift_identifier};

use super::evaluate::{enums, key, kind, Evaluator, Kind, Value};
use super::number::{Number, Numeric};

pub(crate) fn files(
    declarations: &Declarations,
    krate: &str,
    kotlin_package: &str,
    header: &str,
    typescript_file: &str,
    placed: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let package = if kotlin_package.is_empty() { krate } else { kotlin_package };
    // An enum that only a module of another package uses is in that package.
    let kotlin_enum = |name: &str| match placed.get(name) {
        Some(placed) if placed != package => format!("{placed}.{name}"),
        _ => name.to_string(),
    };
    let mut evaluator = Evaluator::new(declarations);
    let mut bodies: BTreeMap<Language, String> = BTreeMap::new();
    let mut names = BTreeMap::new();
    for constant in declarations.constants.iter().filter(|entry| !entry.export.languages.is_empty()) {
        let rust_name = constant.item.ident.unraw().to_string();
        let path = format!("{krate}::{}", key(constant));
        let value =
            evaluator.evaluate(constant).map_err(|error| error.within(key(constant)).in_file(&constant.file))?;
        for &language in &constant.export.languages {
            let name = if language == Language::TypeScript {
                constant.export.typescript_name.as_deref().unwrap_or(&rust_name)
            } else {
                &rust_name
            };
            if let Some(previous) = names.insert((language, name.to_string()), path.clone()) {
                let help = if language == Language::TypeScript {
                    "add name = \"OTHER_NAME\" to one TypeScript export"
                } else {
                    "rename one constant"
                };
                return Err(coded(
                    codes::OUTPUT_COLLISION,
                    &path,
                    format!("{previous} and {path} both export {name} in {language:?}"),
                    help,
                ));
            }
            let failure = |reason| {
                rexc_decl::Diagnostic::new(
                    codes::CONSTANT_REPRESENTATION,
                    constant.item.expr.span(),
                    format!("{language:?} cannot export {name} exactly: {reason}"),
                )
                .within(key(constant))
                .help("choose a representable value or remove that language from the attribute")
                .in_file(&constant.file)
            };
            let literal = render(&value, language, &kotlin_enum).map_err(failure)?;
            let body = bodies.entry(language).or_default();
            let indent = if language == Language::TypeScript { "" } else { "  " };
            if let Some(doc) = rexc_decl::doc_text(&constant.item.attrs) {
                match language {
                    Language::Swift => {
                        for line in doc.lines() {
                            writeln!(body, "{indent}/// {line}").unwrap();
                        }
                    }
                    _ => {
                        writeln!(body, "{indent}/**").unwrap();
                        for line in doc.lines() {
                            writeln!(body, "{indent} * {}", line.replace("*/", "* /")).unwrap();
                        }
                        writeln!(body, "{indent} */").unwrap();
                    }
                }
            }
            match language {
                Language::TypeScript => {
                    if rexc_decl::names::is_javascript_reserved(name) {
                        return Err(failure("the name is reserved in TypeScript"));
                    }
                    let kind =
                        kind(&constant.item.ty).map_err(|error| error.within(key(constant)).in_file(&constant.file))?;
                    let (ty, nullable) = typescript_type(&kind, declarations).map_err(failure)?;
                    let annotation = if nullable { format!(": {ty}") } else { String::new() };
                    // TypeScript rejects a const assertion on null.
                    let narrow = if literal != "null"
                        && (nullable || matches!(value, Value::List(..) | Value::Tuple(_) | Value::Record(_)))
                    {
                        " as const"
                    } else {
                        ""
                    };
                    writeln!(body, "export const {name}{annotation} = {literal}{narrow};").unwrap();
                }
                Language::Kotlin => {
                    let modifier = if matches!(value, Value::List(..) | Value::Record(_) | Value::Case(..)) {
                        ""
                    } else {
                        "const "
                    };
                    let name = native_name(name, rexc_decl::names::KOTLIN_KEYWORDS);
                    let annotation = match &value {
                        Value::Number(ty, _) => format!(": {}", numeric_type(*ty, language)),
                        _ => String::new(),
                    };
                    writeln!(body, "{indent}{modifier}val {name}{annotation} = {literal}").unwrap();
                }
                Language::Swift => {
                    let name = native_name(name, rexc_decl::names::SWIFT_KEYWORDS);
                    writeln!(body, "{indent}public static let {name} = {literal}").unwrap();
                }
            }
        }
    }
    let object = format!("{}Constants", rexc_decl::names::upper_camel(krate));
    Ok(bodies
        .into_iter()
        .map(|(language, body)| match language {
            Language::TypeScript => (
                format!("typescript/{}", crate::typescript::file_names::file(typescript_file, "constants")),
                format!("// {header}\n\n{body}"),
            ),
            Language::Kotlin => (
                format!("kotlin/{}/{object}.kt", package.replace('.', "/")),
                format!("// {header}\npackage {package}\n\nobject {object} {{\n{body}}}\n"),
            ),
            Language::Swift => {
                (format!("swift/{object}.swift"), format!("// {header}\n\npublic enum {object} {{\n{body}}}\n"))
            }
        })
        .collect())
}

fn native_name(name: &str, reserved: &[&str]) -> String {
    if reserved.contains(&name) {
        format!("`{name}`")
    } else {
        name.to_string()
    }
}

fn quoted(text: &str, language: Language) -> String {
    let mut result = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            '$' if language == Language::Kotlin => result.push_str("\\$"),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
                if language == Language::Swift {
                    write!(result, "\\u{{{:x}}}", c as u32).unwrap();
                } else {
                    write!(result, "\\u{:04x}", c as u32).unwrap();
                }
            }
            _ => result.push(c),
        }
    }
    result.push('"');
    result
}

/// `value` as a literal; `kotlin_enum` gives an enum's name in the Kotlin file.
fn render(value: &Value, language: Language, kotlin_enum: &dyn Fn(&str) -> String) -> Result<String, &'static str> {
    match value {
        Value::Bool(value) => Ok(value.to_string()),
        Value::Text(value) => Ok(quoted(value, language)),
        Value::Case(name, case) => Ok(match language {
            Language::TypeScript => quoted(&lower_camel_ident(case), language),
            Language::Kotlin => format!("{}.{}", kotlin_enum(name), screaming_snake(case)),
            Language::Swift => format!("{name}.{}", swift_identifier(&lower_camel_ident(case))),
        }),
        Value::Number(ty, value) => number(*ty, *value, language),
        Value::Tuple(items) if language == Language::TypeScript => {
            let values =
                items.iter().map(|item| render(item, language, kotlin_enum)).collect::<Result<Vec<_>, _>>()?.join(", ");
            Ok(format!("[{values}]"))
        }
        Value::Optional(value) if language == Language::TypeScript => {
            value.as_deref().map_or_else(|| Ok("null".into()), |value| render(value, language, kotlin_enum))
        }
        Value::Tuple(_) | Value::Optional(_) => Err("tuples and Option are supported for TypeScript exports"),
        Value::List(element, items) => {
            let values =
                items.iter().map(|item| render(item, language, kotlin_enum)).collect::<Result<Vec<_>, _>>()?.join(", ");
            if language == Language::TypeScript {
                return Ok(format!("[{values}]"));
            }
            let element = element_type(element, language, kotlin_enum)?;
            Ok(match language {
                Language::Kotlin if items.is_empty() => format!("emptyList<{element}>()"),
                Language::Kotlin => format!("listOf<{element}>({values})"),
                Language::Swift if items.is_empty() => format!("[] as [{element}]"),
                Language::Swift => format!("[{values}]"),
                Language::TypeScript => unreachable!(),
            })
        }
        Value::Record(fields) => {
            let mut values = Vec::new();
            for (name, value) in fields {
                let name = quoted(name, language);
                let value = render(value, language, kotlin_enum)?;
                values.push(if language == Language::Kotlin {
                    format!("{name} to {value}")
                } else {
                    format!("{name}: {value}")
                });
            }
            let values = values.join(", ");
            Ok(match language {
                Language::TypeScript => format!("{{ {values} }}"),
                Language::Kotlin => format!("mapOf<String, Any>({values})"),
                Language::Swift if fields.is_empty() => "[:] as [String: Any]".to_string(),
                Language::Swift => format!("[{values}] as [String: Any]"),
            })
        }
    }
}

fn typescript_type(kind: &Kind, declarations: &Declarations) -> Result<(String, bool), &'static str> {
    fn describe(
        kind: &Kind,
        declarations: &Declarations,
        active: &mut BTreeSet<String>,
    ) -> Result<(String, bool), &'static str> {
        Ok(match kind {
            Kind::Numeric(Numeric::Signed(128) | Numeric::Unsigned(128)) => ("number | bigint".into(), false),
            Kind::Numeric(_) => ("number".into(), false),
            Kind::Bool => ("boolean".into(), false),
            Kind::Text => ("string".into(), false),
            Kind::Optional(inner) => {
                let (ty, _) = describe(inner, declarations, active)?;
                if matches!(**inner, Kind::Optional(_)) {
                    (ty, true)
                } else {
                    (format!("{ty} | null"), true)
                }
            }
            Kind::List(inner) => {
                let (ty, nullable) = describe(inner, declarations, active)?;
                (format!("ReadonlyArray<{ty}>"), nullable)
            }
            Kind::Tuple(items) => {
                let mut types = Vec::new();
                let mut nullable = false;
                for item in items {
                    let (ty, optional) = describe(item, declarations, active)?;
                    types.push(ty);
                    nullable |= optional;
                }
                (format!("readonly [{}]", types.join(", ")), nullable)
            }
            Kind::Record(name) | Kind::Enum(name) if enums(declarations).contains_key(name.as_str()) => {
                let cases = enums(declarations)[name.as_str()];
                let cases: Vec<_> =
                    cases.iter().map(|case| quoted(&lower_camel_ident(case), Language::TypeScript)).collect();
                (cases.join(" | "), false)
            }
            Kind::Record(name) | Kind::Enum(name) => {
                if !active.insert(name.clone()) {
                    return Err("recursive record types cannot describe a constant");
                }
                let record =
                    declarations.record_fields.get(name).ok_or("a constant record must derive rexc::Record")?;
                let mut fields = Vec::new();
                let mut nullable = false;
                for field in record {
                    let name = field.ident.as_ref().unwrap().unraw().to_string();
                    let field_kind =
                        super::evaluate::kind(&field.ty).map_err(|_| "unsupported constant record field")?;
                    let (ty, optional) = describe(&field_kind, declarations, active)?;
                    fields.push(format!(
                        "readonly {}: {ty}",
                        quoted(&rexc_decl::names::lower_camel(&name), Language::TypeScript)
                    ));
                    nullable |= optional;
                }
                active.remove(name);
                (format!("{{ {} }}", fields.join("; ")), nullable)
            }
        })
    }
    describe(kind, declarations, &mut BTreeSet::new())
}

fn element_type(kind: &Kind, language: Language, kotlin_enum: &dyn Fn(&str) -> String) -> Result<String, &'static str> {
    Ok(match (kind, language) {
        (Kind::Numeric(ty), _) => numeric_type(*ty, language),
        (Kind::Bool, Language::Kotlin) => "Boolean".into(),
        (Kind::Bool, _) => "Bool".into(),
        (Kind::Text, _) => "String".into(),
        (Kind::Enum(name), Language::Kotlin) => kotlin_enum(name),
        (Kind::Enum(name), _) => name.clone(),
        (Kind::Record(_), Language::Kotlin) => "Map<String, Any>".into(),
        (Kind::Record(_), _) => "[String: Any]".into(),
        (Kind::List(element), Language::Kotlin) => format!("List<{}>", element_type(element, language, kotlin_enum)?),
        (Kind::List(element), _) => format!("[{}]", element_type(element, language, kotlin_enum)?),
        (Kind::Tuple(_) | Kind::Optional(_), _) => {
            return Err("tuples and Option are supported for TypeScript exports")
        }
    })
}

fn numeric_type(ty: Numeric, language: Language) -> String {
    match (language, ty) {
        (Language::Kotlin, Numeric::Signed(8)) => "Byte".into(),
        (Language::Kotlin, Numeric::Signed(16)) => "Short".into(),
        (Language::Kotlin, Numeric::Signed(32)) => "Int".into(),
        (Language::Kotlin, Numeric::Signed(_)) => "Long".into(),
        (Language::Kotlin, Numeric::Unsigned(8)) => "UByte".into(),
        (Language::Kotlin, Numeric::Unsigned(16)) => "UShort".into(),
        (Language::Kotlin, Numeric::Unsigned(32)) => "UInt".into(),
        (Language::Kotlin, Numeric::Unsigned(_)) => "ULong".into(),
        (_, Numeric::Float(32)) => "Float".into(),
        (_, Numeric::Float(_)) => "Double".into(),
        (_, Numeric::Signed(bits)) => format!("Int{bits}"),
        (_, Numeric::Unsigned(bits)) => format!("UInt{bits}"),
    }
}

fn number(ty: Numeric, value: Number, language: Language) -> Result<String, &'static str> {
    if let Number::Float(value) = value {
        let value = if language != Language::TypeScript && ty == Numeric::Float(32) {
            format!("{:?}", value as f32)
        } else {
            format!("{value:?}")
        };
        return Ok(match language {
            Language::Kotlin if ty == Numeric::Float(32) => format!("{value}f"),
            Language::Swift => format!("{}({value})", numeric_type(ty, language)),
            _ => value,
        });
    }
    let (literal, magnitude) = match value {
        Number::Signed(n) => (n.to_string(), n.unsigned_abs()),
        Number::Unsigned(n) => (n.to_string(), n),
        _ => unreachable!(),
    };
    if language == Language::TypeScript {
        if magnitude > rexc_decl::MAX_SAFE_INTEGER as u128 && matches!(ty, Numeric::Signed(64) | Numeric::Unsigned(64))
        {
            return Err("the integer exceeds Number.MAX_SAFE_INTEGER in magnitude");
        }
        let wide = magnitude > 1_u128 << 53;
        return Ok(if wide { format!("{literal}n") } else { literal });
    }
    if language == Language::Swift {
        return Ok(format!("{}({literal})", numeric_type(ty, language)));
    }
    match value {
        Number::Signed(n) => {
            if i64::try_from(n).is_err() {
                return Err("the integer exceeds Kotlin's signed 64-bit range");
            }
            Ok(match ty {
                Numeric::Signed(8 | 16 | 32) if n == i32::MIN as i128 => "Int.MIN_VALUE".into(),
                Numeric::Signed(8 | 16 | 32) => literal,
                _ if n == i64::MIN as i128 => "Long.MIN_VALUE".into(),
                _ => format!("{literal}L"),
            })
        }
        Number::Unsigned(n) => {
            if u64::try_from(n).is_err() {
                return Err("the integer exceeds Kotlin's unsigned 64-bit range");
            }
            Ok(match ty {
                Numeric::Unsigned(8 | 16 | 32) => format!("{literal}u"),
                _ => format!("{literal}uL"),
            })
        }
        _ => unreachable!(),
    }
}
