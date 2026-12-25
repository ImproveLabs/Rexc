use std::collections::{BTreeMap, BTreeSet};

use rexc_decl::{codes, Constant, Diagnostic};
use syn::{ext::IdentExt, spanned::Spanned, BinOp, Expr, Lit, Member, Type, UnOp};

use super::number::{Number, Numeric};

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
    Record(Vec<(String, Value)>),
    /// An enum and its case.
    Case(String, String),
}

pub(super) struct Evaluator<'a> {
    constants: BTreeMap<String, &'a Constant>,
    imports: BTreeMap<&'a str, &'a BTreeMap<String, String>>,
    records: &'a BTreeMap<String, Vec<syn::Field>>,
    enums: BTreeMap<&'a str, &'a [String]>,
    active: BTreeSet<String>,
    cache: BTreeMap<String, Value>,
}

impl<'a> Evaluator<'a> {
    pub(super) fn new(declarations: &'a rexc_decl::Declarations) -> Self {
        Self {
            constants: declarations.constants.iter().map(|item| (key(item), item)).collect(),
            imports: declarations.constants.iter().map(|item| (item.module.as_str(), &item.imports)).collect(),
            records: &declarations.record_fields,
            enums: enums(declarations),
            active: BTreeSet::new(),
            cache: BTreeMap::new(),
        }
    }

    pub(super) fn evaluate(&mut self, entry: &Constant) -> Result<Value, Diagnostic> {
        let name = key(entry);
        if let Some(value) = self.cache.get(&name) {
            return Ok(value.clone());
        }
        if !self.active.insert(name.clone()) {
            return Err(expression(entry.item.expr.span(), "a constant reference forms a cycle"));
        }
        let result = self.eval(&entry.item.expr, Some(&entry.item.ty), &entry.module);
        self.active.remove(&name);
        if let Ok(value) = &result {
            self.cache.insert(name, value.clone());
        }
        // The expression spans below belong to this declaration unless it is evaluating a reference.
        result
    }

    fn resolve(&self, path: &syn::Path, namespace: &str) -> Option<&'a Constant> {
        if path.leading_colon.is_some() || path.segments.iter().any(|part| !part.arguments.is_empty()) {
            return None;
        }
        let names: Vec<_> = path.segments.iter().map(|part| part.ident.to_string()).collect();
        let mut segments: Vec<_> = names.iter().map(String::as_str).collect();
        if let Some(import) = self.imports.get(namespace).and_then(|imports| imports.get(segments[0])) {
            segments.splice(..1, import.split("::"));
        }
        let mut segments = segments.into_iter().peekable();
        let mut scope: Vec<&str> = namespace.split("::").filter(|part| !part.is_empty()).collect();
        match segments.peek().copied() {
            Some("crate") => {
                segments.next();
                scope.clear();
            }
            Some("self") => {
                segments.next();
            }
            _ => {
                while segments.peek().is_some_and(|part| *part == "super") {
                    segments.next();
                    scope.pop()?;
                }
            }
        }
        scope.extend(segments);
        self.constants.get(&scope.join("::")).copied()
    }

    /// `kind` with the names of declared enums told from records'.
    fn declared(&self, kind: Kind) -> Kind {
        match kind {
            Kind::Record(name) if self.enums.contains_key(name.as_str()) => Kind::Enum(name),
            Kind::List(element) => Kind::List(Box::new(self.declared(*element))),
            Kind::Optional(inner) => Kind::Optional(Box::new(self.declared(*inner))),
            Kind::Tuple(items) => Kind::Tuple(items.into_iter().map(|item| self.declared(item)).collect()),
            kind => kind,
        }
    }

    /// The case `path` (`Color::Red`, also behind a module path) names of the enum `kind`.
    fn case(&self, kind: Option<&Kind>, path: &syn::Path) -> Option<Value> {
        let Some(Kind::Record(name)) = kind else { return None };
        let cases = self.enums.get(name.as_str())?;
        let mut names = path.segments.iter().rev().map(|part| part.ident.unraw().to_string());
        let case = names.next()?;
        (names.next()? == *name && cases.contains(&case)).then(|| Value::Case(name.clone(), case))
    }

    fn hint(&self, expr: &Expr, scope: &str) -> Option<Numeric> {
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
                if let Some(entry) = self.resolve(&path.path, scope) {
                    match kind(&entry.item.ty).ok()? {
                        Kind::Numeric(n) => Some(n),
                        _ => None,
                    }
                } else {
                    integer_limit(&path.path).map(|(ty, _)| ty)
                }
            }
            Expr::Binary(binary) => self.hint(&binary.left, scope).or_else(|| {
                (!matches!(binary.op, BinOp::Shl(_) | BinOp::Shr(_))).then(|| self.hint(&binary.right, scope)).flatten()
            }),
            _ => None,
        }
    }

    fn eval(&mut self, expr: &Expr, ty: Option<&Type>, scope: &str) -> Result<Value, Diagnostic> {
        let kind = ty.map(kind).transpose()?;
        let bad = || expression(expr.span(), "this expression is not supported for a Rexc constant");
        match expr {
            Expr::Reference(r) if r.mutability.is_none() && matches!(kind, Some(Kind::List(_))) => {
                self.eval(&r.expr, ty, scope)
            }
            Expr::Paren(p) => self.eval(&p.expr, ty, scope),
            Expr::Group(p) => self.eval(&p.expr, ty, scope),
            Expr::Path(path) if path.qself.is_none() => {
                if let Some(entry) = self.resolve(&path.path, scope) {
                    if kind.is_some() && kind != Some(self::kind(&entry.item.ty)?) {
                        return Err(expression(path.span(), "the referenced constant has a different Rust type"));
                    }
                    self.evaluate(entry).map_err(|mut error| {
                        error.span = path.span();
                        error.message =
                            format!("cannot evaluate referenced constant {}: {}", key(entry), error.message);
                        error
                    })
                } else if matches!(kind, Some(Kind::Optional(_))) && option_variant(&path.path, "None") {
                    Ok(Value::Optional(None))
                } else if let Some(case) = self.case(kind.as_ref(), &path.path) {
                    Ok(case)
                } else if let Some((numeric, number)) = integer_limit(&path.path) {
                    if kind.is_some() && kind != Some(Kind::Numeric(numeric)) {
                        return Err(expression(path.span(), "numeric types differ; write an explicit cast"));
                    }
                    Ok(Value::Number(numeric, number))
                } else {
                    Err(expression(path.span(), "this reference does not name a constant in the crate"))
                }
            }
            Expr::Call(call) if matches!(kind, Some(Kind::Optional(_))) => {
                let Expr::Path(path) = &*call.func else { return Err(bad()) };
                if path.qself.is_some() || !option_variant(&path.path, "Some") || call.args.len() != 1 {
                    return Err(bad());
                }
                let inner = rexc_decl::option_inner(ungroup(ty.unwrap())).expect("option type");
                let value = self.eval(&call.args[0], Some(inner), scope)?;
                Ok(Value::Optional(Some(Box::new(value))))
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
                    .map(|(expr, ty)| self.eval(expr, Some(ty), scope))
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
                    if self.array_len(&array_ty.len, scope)? != array.elems.len() {
                        return Err(expression(array.span(), "the array length differs from its Rust type"));
                    }
                }
                let items = array
                    .elems
                    .iter()
                    .map(|expr| self.eval(expr, Some(element_ty), scope))
                    .collect::<Result<_, _>>()?;
                Ok(Value::List(Box::new(self.declared(*element)), items))
            }
            Expr::Struct(record) => {
                let Some(Kind::Record(name)) = kind else { return Err(bad()) };
                if record.rest.is_some() || record.path.segments.last().is_none_or(|part| part.ident != name) {
                    return Err(expression(record.span(), "write all fields of the declared record explicitly"));
                }
                let fields = self.records.get(&name).ok_or_else(|| {
                    expression(record.span(), "the constant's struct must derive rexc::Record in this crate")
                })?;
                if fields.len() != record.fields.len() {
                    return Err(expression(record.span(), "write all fields of the declared record exactly once"));
                }
                let mut values = Vec::new();
                for field in fields {
                    let id = field.ident.as_ref().expect("Rexc records have named fields");
                    let mut matches =
                        record.fields.iter().filter(|value| matches!(&value.member, Member::Named(m) if m == id));
                    let value = matches
                        .next()
                        .filter(|_| matches.next().is_none())
                        .ok_or_else(|| expression(record.span(), format!("expected one value for field {id}")))?;
                    let name = id.unraw().to_string();
                    values
                        .push((rexc_decl::names::lower_camel(&name), self.eval(&value.expr, Some(&field.ty), scope)?));
                }
                Ok(Value::Record(values))
            }
            Expr::Unary(_) | Expr::Binary(_) | Expr::Cast(_) => {
                self.numeric(expr, requested_number(kind, expr)?, scope)
            }
            _ => Err(bad()),
        }
    }

    fn array_len(&mut self, expr: &Expr, scope: &str) -> Result<usize, Diagnostic> {
        self.number(expr, Some(Numeric::Unsigned(usize::BITS)), scope)?
            .as_u128()
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| expression(expr.span(), "the array length must fit usize"))
    }

    fn numeric(&mut self, expr: &Expr, expected: Option<Numeric>, scope: &str) -> Result<Value, Diagnostic> {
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
            Expr::Path(_) => {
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

    fn number(&mut self, expr: &Expr, expected: Option<Numeric>, scope: &str) -> Result<Number, Diagnostic> {
        let Value::Number(_, number) = self.numeric(expr, expected, scope)? else { unreachable!() };
        Ok(number)
    }
}

/// Each declared enum's cases.
pub(super) fn enums(declarations: &rexc_decl::Declarations) -> BTreeMap<&str, &[String]> {
    declarations
        .types
        .iter()
        .filter_map(|ty| match ty {
            rexc_decl::RustType::Enum { name, cases } => Some((name.as_str(), cases.as_slice())),
            _ => None,
        })
        .collect()
}

/// An array's length: a literal, or an expression of the constants of `declarations`, as `module` names them.
pub(crate) fn length(declarations: &rexc_decl::Declarations, expr: &Expr, module: &str) -> Result<usize, Diagnostic> {
    let usize = syn::parse_quote!(usize);
    match Evaluator::new(declarations).eval(expr, Some(&usize), module)? {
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
        .help("use literals, arrays, tuples, Some, None, named Rexc record literals, Rexc enum cases (Enum::Case), + - * / %, shifts, parentheses, unary minus, crate constants or numeric casts")
}
