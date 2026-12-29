//! The JSON of structs and enums, by the rules of serde's derives (serde.rs/attributes.html, serde.rs/enum-representations.html).

use super::names::{Found, Scope};
use super::typescript::{Property, Ts};
use super::{Reader, Way};
use rexc_decl::{codes, doc_text, json_attribute, Diagnostic, JsonAttribute};
use serde_derive_internals::ast::{Container, Data, Field, Style, Variant};
use serde_derive_internals::attr::{self, Identifier, TagType};
use serde_derive_internals::{Ctxt, Derive};
use syn::spanned::Spanned;

fn name(names: &serde_derive_internals::name::MultiName, way: Way) -> String {
    match way {
        Way::Out => names.serialize_name().value.clone(),
        Way::In => names.deserialize_name().value.clone(),
    }
}

fn skipped(field: &Field<'_>, way: Way) -> bool {
    match way {
        Way::Out => field.attrs.skip_serializing(),
        Way::In => field.attrs.skip_deserializing(),
    }
}

/// The function that writes or reads a value in place of its type.
fn function<'f>(ser: Option<&'f syn::ExprPath>, de: Option<&'f syn::ExprPath>, way: Way) -> Option<&'f syn::ExprPath> {
    match way {
        Way::Out => ser,
        Way::In => de,
    }
}

fn unreadable(path: &syn::ExprPath) -> Diagnostic {
    let name = path.path.segments.iter().map(|part| part.ident.to_string()).collect::<Vec<_>>().join("::");
    Diagnostic::new(codes::JSON_SHAPE, path.span(), format!("Rexc can't see what JSON `{name}` is for"))
        .help("say whose JSON it has: `#[rexc(json = \"String\")]`")
}

fn replacement(attrs: &[syn::Attribute], place: proc_macro2::Span) -> Result<Option<Box<syn::Type>>, Diagnostic> {
    match json_attribute(attrs)? {
        None => Ok(None),
        Some(JsonAttribute::As(ty)) => Ok(Some(ty)),
        Some(JsonAttribute::AsDeclared) => {
            Err(Diagnostic::new(codes::ATTRIBUTE, place, "`#[rexc(json)]` with no type is for a whole struct or enum")
                .help("name the type whose JSON it has: `#[rexc(json = \"String\")]`"))
        }
    }
}

impl<'a> Reader<'a> {
    pub(super) fn container(
        &mut self,
        scope: &Scope<'a, '_>,
        item: &syn::DeriveInput,
        way: Way,
    ) -> Result<Ts, Diagnostic> {
        let context = Ctxt::new();
        let derive = if way == Way::Out { Derive::Serialize } else { Derive::Deserialize };
        let private = syn::Ident::new("__private", proc_macro2::Span::call_site());
        let container = Container::from_ast(&context, item, derive, &private);
        context.check().map_err(|error| {
            Diagnostic::new(codes::JSON_SHAPE, error.span(), format!("serde refuses it: {error}"))
                .help("correct the `#[serde(...)]` attribute, which does not compile either")
        })?;
        let container = container.expect("serde reads what it has no error for");
        let attrs = &container.attrs;
        let other = match way {
            Way::Out => attrs.type_into(),
            Way::In => attrs.type_from().or(attrs.type_try_from()),
        };
        if let Some(other) = other {
            return self.ty(scope, other, way);
        }
        if attrs.remote().is_some() || !matches!(attrs.identifier(), Identifier::No) {
            return Err(Diagnostic::new(
                codes::JSON_SHAPE,
                item.ident.span(),
                "a serde type with `remote`, `field_identifier` or `variant_identifier` has no JSON of its own",
            )
            .help("derive `rexc::Json` on the types that use it, with `#[rexc(json = \"...\")]` on their fields"));
        }
        match &container.data {
            Data::Struct(_, fields) if attrs.transparent() => {
                let field = fields.iter().find(|field| field.attrs.transparent()).expect("serde found one");
                self.field(scope, field, way)
            }
            Data::Struct(style, fields) => {
                let content = self.content(scope, *style, fields, attrs, way)?;
                Ok(match attrs.tag() {
                    // Rust writes the tag of a struct and does not read it.
                    TagType::Internal { tag } => {
                        let value = Ts::string(&name(attrs.name(), way));
                        tagged(tag, value, way == Way::In).and(content)
                    }
                    _ => content,
                })
            }
            Data::Enum(variants) => {
                let mut cases = Vec::new();
                for variant in variants {
                    let skipped = match way {
                        Way::Out => variant.attrs.skip_serializing(),
                        Way::In => variant.attrs.skip_deserializing(),
                    };
                    if !skipped {
                        let case = self.variant(scope, variant, attrs, way);
                        let place = || format!("{}::{}", item.ident, variant.ident);
                        cases.push((doc_text(&variant.original.attrs), case.map_err(|error| error.within(place()))?));
                    }
                }
                Ok(Ts::Or(match attrs.tag() {
                    TagType::None => told_apart(cases),
                    _ => cases,
                }))
            }
        }
    }

    fn variant(
        &mut self,
        scope: &Scope<'a, '_>,
        variant: &Variant<'_>,
        container: &attr::Container,
        way: Way,
    ) -> Result<Ts, Diagnostic> {
        let own = Ts::string(&name(variant.attrs.name(), way));
        let function = function(variant.attrs.serialize_with(), variant.attrs.deserialize_with(), way);
        let content = match (replacement(&variant.original.attrs, variant.ident.span())?, function) {
            (Some(ty), _) => Some(self.ty(scope, &ty, way)?),
            (None, Some(function)) => return Err(unreadable(function)),
            (None, None) => match (variant.style, variant.fields.as_slice()) {
                (Style::Unit, _) => None,
                // Serde treats it as a variant with nothing.
                (Style::Newtype, [field]) if skipped(field, way) => None,
                (style, fields) => Some(self.content(scope, style, fields, container, way)?),
            },
        };
        if variant.attrs.untagged() {
            return Ok(content.unwrap_or_else(|| Ts::text("null")));
        }
        Ok(match (container.tag(), content) {
            (TagType::None, content) => content.unwrap_or_else(|| Ts::text("null")),
            (TagType::External, None) => own,
            (TagType::External, Some(content)) => Ts::Object(vec![Property {
                name: name(variant.attrs.name(), way),
                optional: false,
                ty: content,
                doc: None,
            }]),
            (TagType::Internal { tag }, content) => {
                let tag = tagged(tag, own, false);
                content.map_or(tag.clone(), |content| tag.and(content))
            }
            (TagType::Adjacent { tag, .. }, None) => tagged(tag, own, false),
            (TagType::Adjacent { tag, content: key }, Some(content)) => {
                tagged(tag, own, false).and(tagged(key, content, false))
            }
        })
    }

    /// The JSON of the fields of a struct or a variant.
    fn content(
        &mut self,
        scope: &Scope<'a, '_>,
        style: Style,
        fields: &[Field<'_>],
        container: &attr::Container,
        way: Way,
    ) -> Result<Ts, Diagnostic> {
        match style {
            Style::Unit => return Ok(Ts::text("null")),
            Style::Newtype => return self.field(scope, &fields[0], way),
            Style::Tuple => {
                let parts = fields.iter().filter(|field| !skipped(field, way));
                return Ok(Ts::Tuple(parts.map(|field| self.field(scope, field, way)).collect::<Result<_, _>>()?));
            }
            Style::Struct => {}
        }
        let (mut own, mut flattened) = (Vec::new(), Vec::new());
        for field in fields.iter().filter(|field| !skipped(field, way)) {
            let mut ty = self.field(scope, field, way)?;
            let left_out = field.attrs.skip_serializing_if().filter(|_| way == Way::Out);
            if left_out.is_some_and(|path| path.path.segments.last().is_some_and(|last| last.ident == "is_none")) {
                ty = ty.without_null();
            }
            let optional = self.is_option(scope, field.ty)?;
            if field.attrs.flatten() {
                let absent = left_out.is_some() || optional;
                flattened.push(if absent { Ts::Partial(Box::new(ty.without_null())) } else { ty });
                continue;
            }
            let optional = match way {
                Way::Out => left_out.is_some(),
                // Serde reads a missing `Option` as `None`, unless a function reads it.
                Way::In => {
                    !field.attrs.default().is_none()
                        || !container.default().is_none()
                        || optional && field.attrs.deserialize_with().is_none()
                }
            };
            let doc = doc_text(&field.original.attrs);
            own.push(Property { name: name(field.attrs.name(), way), optional, ty, doc });
        }
        Ok(flattened.into_iter().fold(Ts::Object(own), Ts::and))
    }

    fn field(&mut self, scope: &Scope<'a, '_>, field: &Field<'_>, way: Way) -> Result<Ts, Diagnostic> {
        let read = |reader: &mut Self| {
            let function = function(field.attrs.serialize_with(), field.attrs.deserialize_with(), way);
            match (replacement(&field.original.attrs, field.ty.span())?, function) {
                (Some(ty), _) => reader.ty(scope, &ty, way),
                (None, Some(function)) => Err(unreadable(function)),
                (None, None) => reader.ty(scope, field.ty, way),
            }
        };
        read(self).map_err(|mut error| {
            let field = match &field.member {
                syn::Member::Named(name) => name.to_string(),
                syn::Member::Unnamed(index) => index.index.to_string(),
            };
            error.message = format!("field `{field}`: {}", error.message);
            error
        })
    }

    /// Whether `ty` is an `Option`, directly or by an alias.
    fn is_option(&self, scope: &Scope<'a, '_>, ty: &syn::Type) -> Result<bool, Diagnostic> {
        let syn::Type::Path(path) = ty else { return Ok(false) };
        Ok(match scope.find(self.projects, &path.path)? {
            Found::Elsewhere => path.path.segments.last().is_some_and(|last| last.ident == "Option"),
            Found::Renamed(path) => {
                self.is_option(scope, &syn::Type::Path(syn::TypePath { attrs: Vec::new(), qself: None, path }))?
            }
            Found::Alias(owner, alias) => {
                let scope = Scope { owner, module: &alias.module, imports: &alias.imports, parameters: &[] };
                self.is_option(&scope, &alias.item.ty)?
            }
            _ => false,
        })
    }
}

/// The cases of an enum with no tag, each object with the keys that only the others have as absent: TypeScript then lets
/// code read any of them and tell the cases apart by it.
fn told_apart(mut cases: Vec<(Option<String>, Ts)>) -> Vec<(Option<String>, Ts)> {
    let mut keys: Vec<String> = Vec::new();
    for (_, case) in &cases {
        let Ts::Object(properties) = case else { continue };
        for property in properties {
            if !keys.contains(&property.name) {
                keys.push(property.name.clone());
            }
        }
    }
    for (_, case) in &mut cases {
        let Ts::Object(own) = case else { continue };
        let absent: Vec<_> = keys.iter().filter(|key| own.iter().all(|property| property.name != **key)).collect();
        own.extend(absent.into_iter().map(|name| Property {
            name: name.clone(),
            optional: true,
            ty: Ts::text("never"),
            doc: None,
        }));
    }
    cases
}

fn tagged(name: &str, ty: Ts, optional: bool) -> Ts {
    Ts::Object(vec![Property { name: name.to_string(), optional, ty, doc: None }])
}
