use std::collections::{BTreeMap, BTreeSet};

use rexc_decl::{codes, Constant, ConstantType, Declarations, Diagnostic};
use syn::{ext::IdentExt, spanned::Spanned, BinOp, Expr, Lit, Member, Type, UnOp};

use super::number::{Number, Numeric};
use crate::project::Project;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Numeric(Numeric),
    Bool,
    Text,
    List(Box<Kind>),
    Tuple(Vec<Kind>),
    Optional(Box<Kind>),
    Record(String),
    /// A declared `rexc::Enum`. [`kind`] reads any type name as a record; [`Evaluator::declared`] tells the two apart.
    Enum(String),
}

#[derive(Clone)]
pub(super) enum Value {
    Number(Numeric, Number),
    Bool(bool),
    Text(String),
    List(Box<Kind>, Vec<Value>),
    Tuple(Vec<Value>),
    Optional(Option<Box<Value>>),
    /// A field that is `None` in a type that derives `rexc::Constant`: TypeScript's object is without it.
    Absent,
    Record(Vec<(String, Value)>),
    /// An enum and its case.
    Case(String, String),
    /// A case of an enum whose cases have fields, as TypeScript has it: the tag and the fields.
    Tagged(Vec<(String, Value)>),
}

/// A crate whose constants a constant can name.
struct Krate<'a> {
    declarations: &'a Declarations,
    constants: BTreeMap<String, &'a Constant>,
    project: Option<&'a Project>,
}

/// Where a path is read: a module of a crate, by the crate's index in [`Evaluator::crates`].
#[derive(Clone, Copy)]
pub(super) struct Scope<'s> {
    pub(super) krate: usize,
    pub(super) module: &'s str,
}

pub(super) struct Evaluator<'a> {
    /// The crate generated for, then each crate that a path reached.
    crates: Vec<Krate<'a>>,
    active: BTreeSet<(usize, String)>,
    cache: BTreeMap<(usize, String), Value>,
}

impl<'a> Evaluator<'a> {
    /// `declarations` are the crate's. Paths reach the crates that `project` depends on.
    pub(super) fn new(declarations: &'a Declarations, project: Option<&'a Project>) -> Self {
        Self {
            crates: vec![Krate { declarations, constants: by_name(declarations), project }],
            active: BTreeSet::new(),
            cache: BTreeMap::new(),
        }
    }

    pub(super) fn evaluate(&mut self, krate: usize, entry: &'a Constant) -> Result<Value, Diagnostic> {
        let name = (krate, key(entry));
        if let Some(value) = self.cache.get(&name) {
            return Ok(value.clone());
        }
        if !self.active.insert(name.clone()) {
            return Err(expression(entry.item.expr.span(), "a constant reference forms a cycle"));
        }
        let result = self.eval(&entry.item.expr, Some(&entry.item.ty), Scope { krate, module: &entry.module });
        self.active.remove(&name);
        if let Ok(value) = &result {
            self.cache.insert(name, value.clone());
        }
        // The expression spans below belong to this declaration unless it is evaluating a reference.
        result
    }

    /// The crate that code of `krate` calls `name`.
    fn dependency(&mut self, krate: usize, name: &str) -> Option<usize> {
        let project = self.crates[krate].project?;
        let root = project.dependency_imports.get(name)?.as_ref()?;
        if let Some(known) = self.crates.iter().position(|known| known.project.is_some_and(|p| p.root == *root)) {
            return Some(known);
        }
        let dependency: &'a Project = project.dependencies.iter().find(|dependency| dependency.root == *root)?;
        let declarations = &dependency.declarations;
        self.crates.push(Krate { declarations, constants: by_name(declarations), project: Some(dependency) });
        Some(self.crates.len() - 1)
    }

    fn resolve(&mut self, path: &syn::Path, scope: Scope<'_>) -> Option<(usize, &'a Constant)> {
        if path.leading_colon.is_some() || path.segments.iter().any(|part| !part.arguments.is_empty()) {
            return None;
        }
        let names: Vec<_> = path.segments.iter().map(|part| part.ident.to_string()).collect();
        self.lookup(scope, &names.iter().map(String::as_str).collect::<Vec<_>>(), None, &mut BTreeSet::new())
    }

    /// The constant that `path` names in `scope`, through its imports and re-exports. `imported` is the import that
    /// `path` comes from: `use sizes::sizes` names another `sizes`. A glob import brings in constants, not modules: a
    /// path that starts with a module names it, so that paths never grow from one glob to the next.
    fn lookup(
        &mut self,
        scope: Scope<'_>,
        path: &[&str],
        imported: Option<&str>,
        seen: &mut BTreeSet<(usize, String, String)>,
    ) -> Option<(usize, &'a Constant)> {
        let Scope { krate, module } = scope;
        let (&first, rest) = path.split_first()?;
        // Only imports that name each other, which Rust refuses, make a path this long.
        if path.len() > 32 {
            return None;
        }
        let parent = match first {
            "crate" => Some(""),
            "self" => Some(module),
            "super" => {
                let inner = module.strip_suffix("::")?;
                Some(inner.rfind("::").map_or("", |end| &inner[..end + 2]))
            }
            _ => None,
        };
        if let Some(module) = parent {
            return self.lookup(Scope { krate, module }, rest, None, seen);
        }
        if !seen.insert((krate, module.to_string(), path.join("::"))) {
            return None;
        }
        if rest.is_empty() {
            if let Some(entry) = self.crates[krate].constants.get(&format!("{module}{first}")).copied() {
                return Some((krate, entry));
            }
        }
        let imports = self.crates[krate].declarations.constant_imports.get(module);
        if let Some(import) = imports.and_then(|imports| imports.names.get(first)).filter(|_| imported != Some(first)) {
            let full: Vec<_> = import.split("::").chain(rest.iter().copied()).collect();
            return self.lookup(scope, &full, Some(first), seen);
        }
        if !rest.is_empty() {
            let inner = format!("{module}{first}::");
            if let Some(found) = self.lookup(Scope { krate, module: &inner }, rest, None, seen) {
                return Some(found);
            }
            if let Some(krate) = self.dependency(krate, first) {
                return self.lookup(Scope { krate, module: "" }, rest, None, seen);
            }
            return None;
        }
        imports.into_iter().flat_map(|imports| &imports.globs).find_map(|glob| {
            let full: Vec<_> = glob.split("::").chain(path.iter().copied()).collect();
            self.lookup(scope, &full, None, seen)
        })
    }

    /// The type that code in `scope` calls `name`: the crate it is imported from has it, or the crate itself, or a
    /// crate it depends on (behind a `use sizes::*`).
    pub(super) fn type_named(&mut self, name: &str, scope: Scope<'_>) -> Option<(usize, &'a ConstantType)> {
        let krate = scope.krate;
        let declarations = self.crates[krate].declarations;
        let import = declarations.constant_imports.get(scope.module).and_then(|imports| imports.names.get(name));
        let (first, name) = import.map_or(("", name), |import| {
            (import.split("::").next().unwrap_or_default(), import.rsplit("::").next().unwrap_or(name))
        });
        if let Some(krate) = self.dependency(krate, first) {
            if let Some(ty) = self.crates[krate].declarations.constant_types.get(name) {
                return Some((krate, ty));
            }
        }
        if let Some(ty) = declarations.constant_types.get(name) {
            return Some((krate, ty));
        }
        let project = self.crates[krate].project?;
        project.dependency_imports.keys().find_map(|import| {
            let krate = self.dependency(krate, import)?;
            Some((krate, self.crates[krate].declarations.constant_types.get(name)?))
        })
    }

    /// Whether `name` is an enum that this crate generates for Kotlin and Swift.
    fn generated_enum(&self, krate: usize, name: &str) -> bool {
        krate == 0 && matches!(self.crates[0].declarations.find(name), Some(rexc_decl::RustType::Enum { .. }))
    }

    /// `kind` with the names of declared enums told from records'.
    fn declared(&mut self, kind: Kind, scope: Scope<'_>) -> Kind {
        match kind {
            Kind::Record(name)
                if self.type_named(&name, scope).is_some_and(|(krate, _)| self.generated_enum(krate, &name)) =>
            {
                Kind::Enum(name)
            }
            Kind::List(element) => Kind::List(Box::new(self.declared(*element, scope))),
            Kind::Optional(inner) => Kind::Optional(Box::new(self.declared(*inner, scope))),
            Kind::Tuple(items) => Kind::Tuple(items.into_iter().map(|item| self.declared(item, scope)).collect()),
            kind => kind,
        }
    }

    /// The case that `path` (`Color::Red`, also behind a module path) names of the enum `kind`.
    fn case(&mut self, kind: Option<&Kind>, path: &syn::Path, scope: Scope<'_>) -> Option<Case<'a>> {
        let Some(Kind::Record(name)) = kind else { return None };
        let (krate, ty) = self.type_named(name, scope)?;
        let syn::Data::Enum(data) = &ty.item.data else { return None };
        let mut names = path.segments.iter().rev().map(|part| &part.ident);
        let case = names.next()?;
        if names.next()? != name.as_str() {
            return None;
        }
        let variant = data.variants.iter().find(|variant| variant.ident == *case)?;
        Some(Case { krate, ty, variant, has_fields: has_fields(data) })
    }

    /// The values of `fields` of `owner`, which `written` gives, except those that `base` has.
    fn fields(
        &mut self,
        owner: &'a ConstantType,
        fields: &'a syn::Fields,
        written: &syn::ExprStruct,
        base: Option<Vec<(String, Value)>>,
        krate: usize,
        scope: Scope<'_>,
    ) -> Result<Vec<(String, Value)>, Diagnostic> {
        let types = Scope { krate, module: &owner.module };
        let known = |member: &Member| matches!(member, Member::Named(name) if fields.iter().any(|f| f.ident.as_ref() == Some(name)));
        if let Some(value) = written.fields.iter().find(|value| !known(&value.member)) {
            return Err(expression(value.span(), "the type has no such field"));
        }
        let mut base: BTreeMap<_, _> = base.into_iter().flatten().collect();
        let mut values = Vec::new();
        for field in fields {
            let id = field
                .ident
                .as_ref()
                .ok_or_else(|| expression(written.span(), "write a case with an unnamed value as `Case(value)`"))?;
            let mut matches =
                written.fields.iter().filter(|value| matches!(&value.member, Member::Named(member) if member == id));
            let name = rexc_decl::names::lower_camel(&id.unraw().to_string());
            let value = match (matches.next(), matches.next(), base.remove(&name)) {
                (Some(value), None, _) => self.eval_as(&value.expr, &field.ty, types, scope)?,
                (None, None, Some(value)) => value,
                _ => return Err(expression(written.span(), format!("expected one value for field {id}"))),
            };
            values.push((
                name,
                if owner.named && matches!(value, Value::Optional(None)) { Value::Absent } else { value },
            ));
        }
        Ok(values)
    }

    fn hint(&mut self, expr: &Expr, scope: Scope<'_>) -> Option<Numeric> {
        match expr {
            Expr::Lit(lit) => match &lit.lit {
                Lit::Int(n) => Numeric::named(n.suffix()),
                Lit::Float(n) => Numeric::named(n.suffix()),
                _ => None,
            },
            Expr::Unary(unary) => self.hint(&unary.expr, scope),
            Expr::Paren(paren) => self.hint(&paren.expr, scope),
            Expr::Group(group) => self.hint(&group.expr, scope),
            Expr::Cast(cast) => match kind(&cast.ty).ok()? {
                Kind::Numeric(n) => Some(n),
                _ => None,
            },
            Expr::Path(path) => {
                if let Some((_, entry)) = self.resolve(&path.path, scope) {
                    match kind(&entry.item.ty).ok()? {
                        Kind::Numeric(n) => Some(n),
                        _ => None,
                    }
                } else {
                    integer_limit(&path.path).map(|(ty, _)| ty)
                }
            }
            Expr::Index(index) => match self.element(index, scope)? {
                Kind::Numeric(n) => Some(n),
                _ => None,
            },
            Expr::Binary(binary) => self.hint(&binary.left, scope).or_else(|| {
                (!matches!(binary.op, BinOp::Shl(_) | BinOp::Shr(_))).then(|| self.hint(&binary.right, scope)).flatten()
            }),
            _ => None,
        }
    }

    /// The kind of the items of the list constant that `index` takes one of.
    fn element(&mut self, index: &syn::ExprIndex, scope: Scope<'_>) -> Option<Kind> {
        let Expr::Path(path) = &*index.expr else { return None };
        match kind(&self.resolve(&path.path, scope)?.1.item.ty).ok()? {
            Kind::List(element) => Some(*element),
            _ => None,
        }
    }

    /// [`eval`](Self::eval) for a `ty` written in `types`, another module than `expr`'s.
    fn eval_as(&mut self, expr: &Expr, ty: &Type, types: Scope<'_>, scope: Scope<'_>) -> Result<Value, Diagnostic> {
        self.eval_typed(expr, Some(ty), types, scope)
    }

    fn eval(&mut self, expr: &Expr, ty: Option<&Type>, scope: Scope<'_>) -> Result<Value, Diagnostic> {
        self.eval_typed(expr, ty, scope, scope)
    }

    fn eval_typed(
        &mut self,
        expr: &Expr,
        ty: Option<&Type>,
        types: Scope<'_>,
        scope: Scope<'_>,
    ) -> Result<Value, Diagnostic> {
        let kind = ty.map(kind).transpose()?;
        let bad = || expression(expr.span(), "this expression is not supported for a Rexc constant");
        match expr {
            Expr::Reference(r) if r.mutability.is_none() && matches!(kind, Some(Kind::List(_))) => {
                self.eval_typed(&r.expr, ty, types, scope)
            }
            Expr::Paren(p) => self.eval_typed(&p.expr, ty, types, scope),
            Expr::Group(p) => self.eval_typed(&p.expr, ty, types, scope),
            Expr::Path(path) if path.qself.is_none() => {
                if matches!(kind, Some(Kind::Optional(_))) && option_variant(&path.path, "None") {
                    Ok(Value::Optional(None))
                } else if let Some(case) = self.case(kind.as_ref(), &path.path, types) {
                    if !matches!(case.variant.fields, syn::Fields::Unit) {
                        return Err(expression(path.span(), "this case has fields: write their values"));
                    }
                    Ok(case.value(Vec::new()))
                } else if let Some((krate, entry)) = self.resolve(&path.path, scope) {
                    if kind.is_some() && kind != Some(self::kind(&entry.item.ty)?) {
                        return Err(expression(path.span(), "the referenced constant has a different Rust type"));
                    }
                    self.evaluate(krate, entry).map_err(|mut error| {
                        error.span = path.span();
                        error.message =
                            format!("cannot evaluate referenced constant {}: {}", key(entry), error.message);
                        error
                    })
                } else if let Some((numeric, number)) = integer_limit(&path.path) {
                    if kind.is_some() && kind != Some(Kind::Numeric(numeric)) {
                        return Err(expression(path.span(), "numeric types differ; write an explicit cast"));
                    }
                    Ok(Value::Number(numeric, number))
                } else {
                    Err(expression(path.span(), "this reference does not name a constant that Rexc can read"))
                }
            }
            Expr::Call(call) if matches!(kind, Some(Kind::Optional(_))) => {
                let Expr::Path(path) = &*call.func else { return Err(bad()) };
                if path.qself.is_some() || !option_variant(&path.path, "Some") || call.args.len() != 1 {
                    return Err(bad());
                }
                let inner = rexc_decl::option_inner(ungroup(ty.unwrap())).expect("option type");
                let value = self.eval_as(&call.args[0], inner, types, scope)?;
                Ok(Value::Optional(Some(Box::new(value))))
            }
            Expr::Call(call) => {
                let Expr::Path(path) = &*call.func else { return Err(bad()) };
                let case = self.case(kind.as_ref(), &path.path, types).ok_or_else(bad)?;
                let (syn::Fields::Unnamed(fields), 1) = (&case.variant.fields, call.args.len()) else {
                    return Err(bad());
                };
                let module = &case.ty.module;
                let value =
                    self.eval_as(&call.args[0], &fields.unnamed[0].ty, Scope { krate: case.krate, module }, scope)?;
                match value {
                    Value::Record(fields) if fields.iter().all(|(name, _)| *name != case.ty.tag) => {
                        Ok(case.value(fields))
                    }
                    Value::Record(_) => {
                        Err(expression(call.span(), "a field of this record has the name of the enum's tag"))
                    }
                    _ => Err(expression(call.span(), "a case's unnamed value must be a record; name the field")),
                }
            }
            Expr::Index(index) => {
                let element = self.element(index, scope).ok_or_else(bad)?;
                if kind.is_some_and(|kind| kind != element) {
                    return Err(expression(index.span(), "the list's items have a different Rust type"));
                }
                let position = self.array_len(&index.index, scope)?;
                let Value::List(_, items) = self.eval(&index.expr, None, scope)? else { return Err(bad()) };
                items
                    .into_iter()
                    .nth(position)
                    .ok_or_else(|| expression(index.index.span(), "the index is past the end of the list"))
            }
            Expr::Tuple(tuple) => {
                let Some(Type::Tuple(ty)) = ty.map(ungroup) else { return Err(bad()) };
                if tuple.elems.len() != ty.elems.len() {
                    return Err(expression(tuple.span(), "the tuple length differs from its Rust type"));
                }
                let items = tuple
                    .elems
                    .iter()
                    .zip(&ty.elems)
                    .map(|(expr, ty)| self.eval_as(expr, ty, types, scope))
                    .collect::<Result<_, _>>()?;
                Ok(Value::Tuple(items))
            }
            Expr::Lit(literal) => match (&literal.lit, &kind) {
                (Lit::Bool(value), Some(Kind::Bool)) => Ok(Value::Bool(value.value)),
                (Lit::Str(value), Some(Kind::Text)) => Ok(Value::Text(value.value())),
                (Lit::Int(_) | Lit::Float(_), _) => self.numeric(expr, requested_number(kind, expr)?, scope),
                _ => Err(bad()),
            },
            Expr::Array(array) => {
                let Some(Kind::List(element)) = kind else { return Err(bad()) };
                let element_ty = list_element(ty.unwrap()).expect("list type");
                if let Some(array_ty) = array_type(ty.unwrap()) {
                    if self.array_len(&array_ty.len, types)? != array.elems.len() {
                        return Err(expression(array.span(), "the array length differs from its Rust type"));
                    }
                }
                let items = array
                    .elems
                    .iter()
                    .map(|expr| self.eval_as(expr, element_ty, types, scope))
                    .collect::<Result<_, _>>()?;
                Ok(Value::List(Box::new(self.declared(*element, types)), items))
            }
            Expr::Struct(record) => {
                if let Some(case) = self.case(kind.as_ref(), &record.path, types) {
                    if record.rest.is_some() {
                        return Err(expression(record.span(), "write all fields of an enum's case"));
                    }
                    let fields = self.fields(case.ty, &case.variant.fields, record, None, case.krate, scope)?;
                    return Ok(case.value(fields));
                }
                let Some(Kind::Record(name)) = kind else { return Err(bad()) };
                if record.path.segments.last().is_none_or(|part| part.ident != name) {
                    return Err(expression(record.span(), "this is not a value of the declared type"));
                }
                let (krate, declared) = self.type_named(&name, types).ok_or_else(|| {
                    expression(record.span(), format!("{name} must derive rexc::Constant or rexc::Record"))
                })?;
                let syn::Data::Struct(data) = &declared.item.data else { return Err(bad()) };
                let base = match &record.rest {
                    Some(rest) => match self.eval_typed(rest, ty, types, scope)? {
                        Value::Record(fields) => Some(fields),
                        _ => return Err(bad()),
                    },
                    None => None,
                };
                Ok(Value::Record(self.fields(declared, &data.fields, record, base, krate, scope)?))
            }
            Expr::Unary(_) | Expr::Binary(_) | Expr::Cast(_) => {
                self.numeric(expr, requested_number(kind, expr)?, scope)
            }
            _ => Err(bad()),
        }
    }

    fn array_len(&mut self, expr: &Expr, scope: Scope<'_>) -> Result<usize, Diagnostic> {
        self.number(expr, Some(Numeric::Unsigned(usize::BITS)), scope)?
            .as_u128()
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| expression(expr.span(), "the array length must fit usize"))
    }

    fn numeric(&mut self, expr: &Expr, expected: Option<Numeric>, scope: Scope<'_>) -> Result<Value, Diagnostic> {
        let hint = self.hint(expr, scope);
        if hint.zip(expected).is_some_and(|(hint, expected)| hint != expected) {
            return Err(expression(expr.span(), "numeric types differ; write an explicit cast"));
        }
        let ty = expected.or(hint).unwrap_or_else(|| {
            if contains_float(expr) {
                Numeric::Float(64)
            } else {
                Numeric::Signed(32)
            }
        });
        let overflow = || {
            Diagnostic::new(
                codes::CONSTANT_OVERFLOW,
                expr.span(),
                "the value overflows its Rust type, is non-finite, or uses invalid arithmetic",
            )
            .help("use a wider type, a finite value or a valid divisor or shift count")
        };
        let number = match expr {
            Expr::Paren(p) => return self.numeric(&p.expr, Some(ty), scope),
            Expr::Group(p) => return self.numeric(&p.expr, Some(ty), scope),
            Expr::Path(_) | Expr::Index(_) => {
                let Value::Number(actual, value) = self.eval(expr, None, scope)? else {
                    return Err(expression(expr.span(), "this constant is not numeric"));
                };
                if ty != actual {
                    return Err(expression(expr.span(), "numeric types differ; write an explicit cast"));
                }
                value
            }
            Expr::Lit(lit) => ty.literal(&lit.lit, false).ok_or_else(overflow)?,
            Expr::Unary(unary) if matches!(unary.op, UnOp::Neg(_)) => {
                if let Expr::Lit(lit) = &*unary.expr {
                    ty.literal(&lit.lit, true).ok_or_else(overflow)?
                } else {
                    ty.negate(self.number(&unary.expr, Some(ty), scope)?).ok_or_else(overflow)?
                }
            }
            Expr::Binary(binary)
                if matches!(
                    binary.op,
                    BinOp::Add(_)
                        | BinOp::Sub(_)
                        | BinOp::Mul(_)
                        | BinOp::Div(_)
                        | BinOp::Rem(_)
                        | BinOp::Shl(_)
                        | BinOp::Shr(_)
                ) =>
            {
                let left = self.number(&binary.left, Some(ty), scope)?;
                let right_type = (!matches!(binary.op, BinOp::Shl(_) | BinOp::Shr(_))).then_some(ty);
                let right = self.number(&binary.right, right_type, scope)?;
                ty.binary(&binary.op, left, right).ok_or_else(overflow)?
            }
            Expr::Cast(cast) => {
                let Kind::Numeric(target) = kind(&cast.ty)? else {
                    return Err(expression(cast.span(), "casts are allowed only between numeric types"));
                };
                target.cast(self.number(&cast.expr, None, scope)?).ok_or_else(overflow)?
            }
            _ => return Err(expression(expr.span(), "this numeric expression is not supported")),
        };
        Ok(Value::Number(ty, number))
    }

    fn number(&mut self, expr: &Expr, expected: Option<Numeric>, scope: Scope<'_>) -> Result<Number, Diagnostic> {
        let Value::Number(_, number) = self.numeric(expr, expected, scope)? else { unreachable!() };
        Ok(number)
    }
}

/// A case of a declared enum.
struct Case<'a> {
    krate: usize,
    ty: &'a ConstantType,
    variant: &'a syn::Variant,
    /// Whether a case of the enum has fields.
    has_fields: bool,
}

impl Case<'_> {
    fn value(&self, fields: Vec<(String, Value)>) -> Value {
        let (name, case) = (self.ty.item.ident.to_string(), self.variant.ident.unraw().to_string());
        if !self.has_fields {
            return Value::Case(name, case);
        }
        let tag = Value::Text(crate::rust_types::lower_camel_ident(&case));
        Value::Tagged(std::iter::once((self.ty.tag.clone(), tag)).chain(fields).collect())
    }
}

pub(super) fn has_fields(data: &syn::DataEnum) -> bool {
    data.variants.iter().any(|variant| !matches!(variant.fields, syn::Fields::Unit))
}

fn by_name(declarations: &Declarations) -> BTreeMap<String, &Constant> {
    declarations.constants.iter().map(|item| (key(item), item)).collect()
}

/// An array's length: a literal, or an expression of the constants that code in `module` of `project` can name.
pub(crate) fn length(project: &Project, expr: &Expr, module: &str) -> Result<usize, Diagnostic> {
    let usize = syn::parse_quote!(usize);
    match Evaluator::new(&project.declarations, Some(project)).eval(expr, Some(&usize), Scope { krate: 0, module })? {
        Value::Number(_, Number::Unsigned(count)) => usize::try_from(count).ok(),
        _ => None,
    }
    .ok_or_else(|| expression(expr.span(), "an array's length is a usize"))
}

pub(super) fn key(entry: &Constant) -> String {
    format!("{}{}", entry.module, entry.item.ident)
}

fn requested_number(kind: Option<Kind>, expr: &Expr) -> Result<Option<Numeric>, Diagnostic> {
    match kind {
        Some(Kind::Numeric(number)) => Ok(Some(number)),
        None => Ok(None),
        _ => Err(expression(expr.span(), "expected a non-numeric Rust value")),
    }
}

fn contains_float(expr: &Expr) -> bool {
    match expr {
        Expr::Lit(lit) => matches!(lit.lit, Lit::Float(_)),
        Expr::Paren(paren) => contains_float(&paren.expr),
        Expr::Group(group) => contains_float(&group.expr),
        Expr::Unary(unary) => contains_float(&unary.expr),
        Expr::Binary(binary) => contains_float(&binary.left) || contains_float(&binary.right),
        _ => false,
    }
}

pub(super) fn kind(ty: &Type) -> Result<Kind, Diagnostic> {
    let ty = ungroup(ty);
    if let Some(inner) = rexc_decl::option_inner(ty) {
        return Ok(Kind::Optional(Box::new(kind(inner)?)));
    }
    match ty {
        Type::Tuple(tuple) => {
            return Ok(Kind::Tuple(tuple.elems.iter().map(kind).collect::<Result<_, _>>()?));
        }
        Type::Path(path) if path.qself.is_none() => {
            let last = path.path.segments.last().unwrap();
            if last.arguments.is_empty() {
                let name = last.ident.to_string();
                if let Some(number) = Numeric::named(&name) {
                    return Ok(Kind::Numeric(number));
                }
                return Ok(if name == "bool" { Kind::Bool } else { Kind::Record(name) });
            }
        }
        Type::Reference(reference) if reference.mutability.is_none() => {
            if matches!(&*reference.elem, Type::Path(path) if path.path.is_ident("str")) {
                return Ok(Kind::Text);
            }
        }
        _ => {}
    }
    if let Some(element) = list_element(ty) {
        return Ok(Kind::List(Box::new(kind(element)?)));
    }
    Err(expression(ty.span(), "this type cannot be exported as a Rexc constant"))
}

fn list_element(ty: &Type) -> Option<&Type> {
    match ungroup(ty) {
        Type::Array(array) => Some(&array.elem),
        Type::Slice(slice) => Some(&slice.elem),
        Type::Reference(reference) if reference.mutability.is_none() => list_element(&reference.elem),
        _ => None,
    }
}

fn array_type(ty: &Type) -> Option<&syn::TypeArray> {
    match ungroup(ty) {
        Type::Array(array) => Some(array),
        Type::Reference(reference) if reference.mutability.is_none() => array_type(&reference.elem),
        _ => None,
    }
}

fn ungroup(ty: &Type) -> &Type {
    match ty {
        Type::Paren(ty) => ungroup(&ty.elem),
        Type::Group(ty) => ungroup(&ty.elem),
        _ => ty,
    }
}

fn option_variant(path: &syn::Path, variant: &str) -> bool {
    let names: Vec<_> = path.segments.iter().map(|segment| segment.ident.to_string()).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    match names.as_slice() {
        [name] | ["Option", name] | ["core" | "std", "option", "Option", name] | ["core" | "std", "option", name] => {
            *name == variant
        }
        _ => false,
    }
}

fn integer_limit(path: &syn::Path) -> Option<(Numeric, Number)> {
    let names: Vec<_> = path.segments.iter().map(|segment| segment.ident.to_string()).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let (ty, bound) = match names.as_slice() {
        [ty, bound] | ["core" | "std", "primitive", ty, bound] => (ty, bound),
        _ => return None,
    };
    let numeric = Numeric::named(ty)?;
    Some((numeric, numeric.limit(bound)?))
}

fn expression(span: proc_macro2::Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(codes::CONSTANT_EXPRESSION, span, message)
        .help("use literals, arrays, tuples, Some, None, structs and enum cases that derive rexc::Constant (or rexc::Record, rexc::Enum), ..BASE, LIST[index], + - * / %, shifts, parentheses, unary minus, numeric casts, or constants of this crate or of a Rexc crate it depends on")
}
