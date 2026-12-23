//! Modules declared in Rust: a `#[rexc::module]` trait whose methods are the module's members (REXC.md, section 5).
//!
//! [`read_module`] reads the trait and the attribute's arguments into [`ModuleDecl`] and runs every check that needs
//! the declaration alone, so `#[rexc::module]` reports them as the trait is typed. Checks that need the whole crate
//! (a named type nothing declares, a union JavaScript cannot tell apart) are rexc-codegen's.

use crate::codes;
use crate::diagnostic::{Diagnostic, Result};
use crate::names::{lower_camel, upper_camel, KOTLIN_KEYWORDS, SWIFT_KEYWORDS};
use crate::types::{doc_text, quote_type, scalar_name};
use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::{FnArg, GenericArgument, ItemTrait, Pat, PathArguments, ReturnType, TraitItem, Type};

/// The most parameters a member takes, and arguments a closure takes: Expo's limit (`Trampoline.MAX_ARGUMENTS`).
pub const MAX_ARGUMENTS: usize = 8;

/// A module as its trait and attribute declare it.
#[derive(Debug, Clone)]
pub struct ModuleDecl {
    /// The trait's name: the Rust struct's, and `<name>Spec` on both platforms.
    pub name: String,
    /// JavaScript's and the registry's name (`name = "..."`, else the trait's).
    pub js_name: String,
    /// The Kotlin implementing class, fully qualified; its package is the Spec's.
    pub kotlin: Option<String>,
    /// The Swift implementing class.
    pub swift: Option<String>,
    /// The TypeScript web platform implementation (a class or module object) for wasm.
    pub web: Option<String>,
    /// Who may use the module (`rs` / `js` on `#[rexc::module(...)]`, else both).
    pub audience: Audience,
    pub doc: Option<String>,
    pub members: Vec<Member>,
    pub span: Span,
}

impl ModuleDecl {
    /// The Kotlin package of the Spec: the implementing class's.
    pub fn kotlin_package(&self) -> Option<&str> {
        self.kotlin.as_deref().map(|class| class.rsplit_once('.').map_or("", |(package, _)| package))
    }

    pub fn functions(&self) -> impl Iterator<Item = &Member> {
        self.members.iter().filter(|m| m.kind == MemberKind::Function)
    }

    pub fn properties(&self) -> impl Iterator<Item = &Member> {
        self.members.iter().filter(|m| matches!(m.kind, MemberKind::Property { .. }))
    }

    pub fn events(&self) -> impl Iterator<Item = &Member> {
        self.members.iter().filter(|m| matches!(m.kind, MemberKind::Event { .. }))
    }

    pub fn installed(&self) -> impl Iterator<Item = &Member> {
        self.members.iter().filter(|m| m.kind == MemberKind::Installed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberKind {
    /// `fn name(&self, ...) -> T;` or `async fn`.
    Function,
    /// `#[rexc(get)]` or `#[rexc(get, set)]`: `fn name(&self) -> T;`.
    Property { settable: bool },
    /// `#[rexc(event)]`: `fn name(payload: T);`, with listener hooks when `observed`.
    Event { observed: bool },
    /// `#[rexc(installed)]`: `fn name(a: rexc::Closure<...>, ...);`, stored by the Spec and installed by Rust.
    Installed,
}

/// Which platform a member exists on (`#[rexc(android)]`, `#[rexc(apple)]`); both when neither is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Only {
    Android,
    Apple,
}

/// Who may call or hear a module or member: JavaScript and Rust (default), Rust only (`#[rexc(rs)]`), or JavaScript only (`#[rexc(js)]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Audience {
    #[default]
    Both,
    Rs,
    Js,
}

impl Audience {
    pub fn parse_flag(name: &str) -> Option<Self> {
        match name {
            "rs" => Some(Self::Rs),
            "js" => Some(Self::Js),
            _ => None,
        }
    }
}

/// One method of the trait: a function, a property or an event.
#[derive(Clone)]
pub struct Member {
    /// The Rust name, `snake_case`.
    pub name: String,
    /// The name in Kotlin, Swift and JavaScript: `#[rexc(name = "...")]`, else the Rust name in `camelCase`.
    pub js_name: String,
    pub kind: MemberKind,
    pub doc: Option<String>,
    pub is_async: bool,
    /// The parameters; an event's payload is its one parameter.
    pub parameters: Vec<Parameter>,
    /// The declared result, `rexc::Result<T>` unwrapped to `T`; `Unit` when the method declares none.
    pub returns: TypeRef,
    /// The result as written (unwrapped), for the macro; `None` for `()`.
    pub returns_syntax: Option<Type>,
    /// The error enum used to generate native exception declarations.
    pub throws: Option<syn::TypePath>,
    /// When set, overrides the module's [`Audience`].
    pub audience: Option<Audience>,
    pub only: Option<Only>,
    pub main_actor: bool,
    /// The classes a `SharedRef` result carries (`#[rexc(kotlin = "...", swift = "...")]` on the member).
    pub classes: Classes,
    pub span: Span,
}

impl Member {
    /// The event's payload type: `Unit` for an event without one.
    pub fn payload(&self) -> &TypeRef {
        self.parameters.first().map_or(&TypeRef::Unit, |p| &p.ty)
    }

    /// Kotlin's property name of an event: `onChanged`.
    pub fn kotlin_event(&self) -> String {
        format!("on{}", upper_camel(&self.js_name))
    }

    /// The bound platform member name: `install<Name>` for an installed closure group, else `js_name`.
    pub fn wire_name(&self) -> String {
        match self.kind {
            MemberKind::Installed => format!("install{}", upper_camel(&self.js_name)),
            _ => self.js_name.clone(),
        }
    }

    pub fn on_android(&self) -> bool {
        self.only != Some(Only::Apple)
    }

    pub fn on_apple(&self) -> bool {
        self.only != Some(Only::Android)
    }

    pub fn on_web(&self) -> bool {
        self.only != Some(Only::Android) && self.only != Some(Only::Apple)
    }

    pub fn audience_in(&self, module: &ModuleDecl) -> Audience {
        if self.kind == MemberKind::Installed {
            return Audience::Rs;
        }
        self.audience.unwrap_or(module.audience)
    }

    /// Rust's generated caller API and mocks include the member.
    pub fn callable_from_rust(&self, module: &ModuleDecl) -> bool {
        module.audience != Audience::Js && self.audience_in(module) != Audience::Js
    }

    /// Kotlin, Swift and TypeScript expose the member to JavaScript.
    pub fn exported_to_javascript(&self, module: &ModuleDecl) -> bool {
        module.audience != Audience::Rs && self.audience_in(module) != Audience::Rs
    }
}

#[derive(Clone)]
pub struct Parameter {
    /// The Rust name, `snake_case`.
    pub name: String,
    /// Kotlin's, Swift's and JavaScript's: `camelCase`.
    pub js_name: String,
    pub ty: TypeRef,
    /// The type for the macro, as written but for what a closure borrows: `&[u8]` and `&str` among its parameters are
    /// `rexc::Borrowed<[u8]>` and `rexc::Borrowed<str>`.
    pub syntax: Type,
    /// The classes a `SharedRef` parameter carries (`#[rexc(kotlin = "...", swift = "...")]`).
    pub classes: Classes,
    pub span: Span,
}

impl std::fmt::Debug for Member {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Member")
            .field("name", &self.name)
            .field("js_name", &self.js_name)
            .field("kind", &self.kind)
            .field("doc", &self.doc)
            .field("is_async", &self.is_async)
            .field("parameters", &self.parameters)
            .field("returns", &self.returns)
            .field("audience", &self.audience)
            .field("only", &self.only)
            .field("main_actor", &self.main_actor)
            .field("classes", &self.classes)
            .field("span", &self.span)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Parameter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parameter")
            .field("name", &self.name)
            .field("js_name", &self.js_name)
            .field("ty", &self.ty)
            .field("classes", &self.classes)
            .field("span", &self.span)
            .finish_non_exhaustive()
    }
}

/// The class each platform sees behind a `rexc::SharedRef` (REXC.md 5.6).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Classes {
    pub kotlin: Option<String>,
    pub swift: Option<String>,
}

/// A member's type, before declared names are resolved to records, enums or unions.
#[derive(Debug, Clone, PartialEq)]
pub enum TypeRef {
    Scalar(&'static str),
    String,
    Bytes,
    Url,
    Date,
    Unit,
    Optional(Box<TypeRef>),
    List(Box<TypeRef>),
    Map(Box<TypeRef>),
    JsOption(Box<TypeRef>),
    OrderedMap(Box<TypeRef>),
    JsonValue,
    /// A record, enum or union some Rexc derive declares.
    Named(String),
    Buffer,
    SharedRef,
    Activity,
    Closure {
        parameters: Vec<TypeRef>,
        result: Box<TypeRef>,
        is_async: bool,
    },
}

impl TypeRef {
    /// Whether `ty` or anything inside it is `pred`.
    pub fn any(&self, pred: &dyn Fn(&TypeRef) -> bool) -> bool {
        pred(self)
            || match self {
                TypeRef::Optional(inner)
                | TypeRef::List(inner)
                | TypeRef::Map(inner)
                | TypeRef::JsOption(inner)
                | TypeRef::OrderedMap(inner) => inner.any(pred),
                TypeRef::Closure { parameters, result, .. } => {
                    parameters.iter().any(|p| p.any(pred)) || result.any(pred)
                }
                _ => false,
            }
    }
}

/// The names the generated Rust API uses itself, which no member may take.
const RESERVED: &[&str] = &["get", "try_get", "bind", "bind_as", "raw", "mock", "subscribe_all", "signatures"];

/// Reads a module trait and its attribute's arguments (`kotlin = "...", swift = "...", name = "...", `rs` / `js`).
/// An error names the module, and the member when it is about one.
pub fn read_module(item: &ItemTrait, args: &[Arg]) -> Result<ModuleDecl> {
    read_module_in(item, args).map_err(|d| d.within(item.ident.to_string()))
}

fn read_module_in(item: &ItemTrait, args: &[Arg]) -> Result<ModuleDecl> {
    let mut module = ModuleDecl {
        name: item.ident.to_string(),
        js_name: item.ident.to_string(),
        kotlin: None,
        swift: None,
        web: None,
        audience: Audience::Both,
        doc: doc_text(&item.attrs),
        members: Vec::new(),
        span: item.ident.span(),
    };
    let mut module_rs = false;
    let mut module_js = false;
    for arg in args {
        match (arg.name.as_str(), &arg.value) {
            ("name", Some(value)) => module.js_name = value.clone(),
            ("kotlin", Some(value)) => {
                if !value.contains('.') {
                    return Err(Diagnostic::new(
                        codes::ATTRIBUTE,
                        arg.span,
                        "`kotlin` names the class with its package",
                    )
                    .help(format!("kotlin = \"com.example.{value}\"")));
                }
                module.kotlin = Some(value.clone())
            }
            ("swift", Some(value)) => module.swift = Some(value.clone()),
            ("web", Some(value)) => module.web = Some(value.clone()),
            ("rs", None) => module_rs = true,
            ("js", None) => module_js = true,
            ("rust_only", None) => {
                return Err(Diagnostic::new(codes::ATTRIBUTE, arg.span, "use `rs` instead of `rust_only`")
                    .help("write `rs` on `#[rexc::module(...)]` or `#[rexc(rs)]` on a member"));
            }
            _ => {
                return Err(unknown_argument(
                    arg,
                    "the module attribute takes `name`, `kotlin`, `swift`, `web`, `rs` and `js`",
                ))
            }
        }
    }
    if module_rs && module_js {
        return Err(Diagnostic::new(
            codes::AUDIENCE_CONFLICT,
            module.span,
            "a module cannot be both `rs` and `js`",
        )
        .help("pick one audience for the whole module, or leave both off for JavaScript and Rust"));
    }
    module.audience = match (module_rs, module_js) {
        (true, false) => Audience::Rs,
        (false, true) => Audience::Js,
        _ => Audience::Both,
    };
    if !item.generics.params.is_empty() || item.generics.where_clause.is_some() {
        return Err(Diagnostic::new(
            codes::MODULE_SHAPE,
            item.generics.span(),
            "a module trait is not generic: a module has one shape",
        )
        .help("remove the type parameters, and declare one module for each shape"));
    }
    if let Some(bound) = item.supertraits.first() {
        return Err(Diagnostic::new(
            codes::MODULE_SHAPE,
            bound.span(),
            "a module trait has no supertraits: Kotlin and Swift see only the members it declares",
        )
        .help("remove the supertrait, and declare its members in the module"));
    }
    if let Some(attr) = crate::conditional_attribute(&item.attrs) {
        return Err(crate::conditional(attr));
    }
    for trait_item in &item.items {
        let TraitItem::Fn(method) = trait_item else {
            return Err(Diagnostic::new(
                codes::MODULE_SHAPE,
                trait_item.span(),
                "a module trait declares methods only: an associated type or constant has no Kotlin or Swift form",
            )
            .help("remove it; a member that returns the value can take a constant's place"));
        };
        let member = syn::ext::IdentExt::unraw(&method.sig.ident).to_string();
        module.members.push(read_member(method, &module).map_err(|d| d.within(format!("{}::{member}", module.name)))?);
    }
    check_names(&module)?;
    Ok(module)
}

/// An argument of an attribute: `name` or `name = "value"`.
#[derive(Debug, Clone)]
pub struct Arg {
    pub name: String,
    pub value: Option<String>,
    pub span: Span,
}

fn unknown_argument(arg: &Arg, takes: &str) -> Diagnostic {
    Diagnostic::new(codes::ATTRIBUTE, arg.span, format!("unknown argument `{}`", arg.name)).help(takes)
}

/// The `#[rexc(...)]` arguments among `attrs`; doc comments pass, and any other attribute is an error.
fn rexc_args(attrs: &[syn::Attribute]) -> Result<Vec<Arg>> {
    if let Some(attr) = crate::conditional_attribute(attrs) {
        return Err(crate::conditional(attr));
    }
    let mut out = Vec::new();
    for attr in attrs {
        if attr.path().is_ident("doc") || attr.path().is_ident("cfg_attr") {
            continue;
        }
        if !attr.path().is_ident("rexc") {
            return Err(Diagnostic::new(
                codes::ATTRIBUTE,
                attr.span(),
                "a declaration takes doc comments and `#[rexc(...)]` only: it is not compiled as Rust",
            )
            .help("remove the attribute; document the declaration with `///`"));
        }
        out.extend(read_args(match &attr.meta {
            syn::Meta::List(list) => list.tokens.clone(),
            _ => {
                return Err(Diagnostic::new(
                    codes::ATTRIBUTE,
                    attr.span(),
                    "`#[rexc]` takes its arguments in parentheses",
                )
                .help("write `#[rexc(...)]`, such as `#[rexc(name = \"...\")]`"))
            }
        })?);
    }
    Ok(out)
}

fn read_member(method: &syn::TraitItemFn, module: &ModuleDecl) -> Result<Member> {
    let signature = &method.sig;
    let name = syn::ext::IdentExt::unraw(&signature.ident).to_string();
    let mut member = Member {
        js_name: lower_camel(&name),
        name: name.clone(),
        kind: MemberKind::Function,
        doc: doc_text(&method.attrs),
        is_async: signature.asyncness.is_some(),
        parameters: Vec::new(),
        returns: TypeRef::Unit,
        returns_syntax: None,
        throws: None,
        audience: None,
        only: None,
        main_actor: false,
        classes: Classes::default(),
        span: signature.ident.span(),
    };
    let (mut get, mut set, mut event, mut observed, mut installed) = (false, false, false, false, false);
    let mut member_rs = false;
    let mut member_js = false;
    for arg in rexc_args(&method.attrs)? {
        match (arg.name.as_str(), &arg.value) {
            ("throws", Some(value)) if member.throws.is_none() => {
                member.throws = Some(syn::parse_str(value)?);
            }
            ("event", None) => event = true,
            ("observed", None) => observed = true,
            ("installed", None) => installed = true,
            ("get", None) => get = true,
            ("set", None) => set = true,
            ("rs", None) => member_rs = true,
            ("js", None) => member_js = true,
            ("rust_only", None) => {
                return Err(Diagnostic::new(codes::ATTRIBUTE, arg.span, "use `rs` instead of `rust_only`")
                    .help("write `#[rexc(rs)]` for Rust-only members, or `#[rexc(js)]` for JavaScript-only"));
            }
            ("android", None) => member.only = Some(Only::Android),
            ("apple", None) => member.only = Some(Only::Apple),
            ("main_actor", None) => member.main_actor = true,
            ("name", Some(value)) => member.js_name = value.clone(),
            ("kotlin", Some(value)) => member.classes.kotlin = Some(value.clone()),
            ("swift", Some(value)) => member.classes.swift = Some(value.clone()),
            _ => {
                return Err(unknown_argument(
                    &arg,
                    "a member takes `event`, `observed`, `installed`, `get`, `set`, `rs`, `js`, `android`, `apple`, `main_actor`, \
                     `name`, `throws(Error)`, and `kotlin` and `swift` for a `SharedRef` result",
                ))
            }
        }
    }
    if installed && member_js {
        return Err(Diagnostic::new(
            codes::AUDIENCE_CONFLICT,
            signature.ident.span(),
            "an installed closure is Rust-only and cannot be `js`",
        )
        .help("remove `js`: Rust installs the closures into the platform Spec"));
    }
    if installed && module.audience == Audience::Js {
        return Err(Diagnostic::new(
            codes::AUDIENCE_CONFLICT,
            signature.ident.span(),
            "a JavaScript-only module cannot declare installed closures",
        )
        .help("remove `#[rexc(installed)]` or declare the member in a module without `js`"));
    }
    if member_rs && member_js {
        return Err(Diagnostic::new(
            codes::AUDIENCE_CONFLICT,
            signature.ident.span(),
            "a member cannot be both `rs` and `js`",
        )
        .help("pick `#[rexc(rs)]` or `#[rexc(js)]`, or leave both off for JavaScript and Rust"));
    }
    member.audience = match (member_rs, member_js) {
        (true, false) => Some(Audience::Rs),
        (false, true) => Some(Audience::Js),
        _ => None,
    };
    let effective = member.audience_in(module);
    if module.audience == Audience::Js && effective == Audience::Rs {
        return Err(Diagnostic::new(
            codes::AUDIENCE_CONFLICT,
            signature.ident.span(),
            "a JavaScript-only module cannot declare Rust-only members",
        )
        .help("remove `#[rexc(rs)]` or declare the member in a module without `js`"));
    }
    if module.audience == Audience::Rs && effective == Audience::Js {
        return Err(Diagnostic::new(
            codes::AUDIENCE_CONFLICT,
            signature.ident.span(),
            "a Rust-only module cannot declare JavaScript-only members",
        )
        .help("remove `#[rexc(js)]` or declare the member in a module without `rs`"));
    }
    let shape = |message: String| Diagnostic::new(codes::MEMBER_SHAPE, signature.ident.span(), message);
    if let Some(body) = &method.default {
        return Err(Diagnostic::new(
            codes::MEMBER_SHAPE,
            body.span(),
            "a member has no body: it is declared here and implemented in Kotlin or Swift",
        )
        .help(format!("end the declaration with `;`: `fn {name}(&self);`")));
    }
    if !signature.generics.params.is_empty() || signature.generics.where_clause.is_some() {
        return Err(shape("a member is not generic: it has one signature on every platform".into())
            .help("name the types, and declare one member for each"));
    }
    if let syn::Safety::Unsafe(token) = &signature.safety {
        return Err(Diagnostic::new(codes::MEMBER_SHAPE, token.span(), "a member is not `unsafe`: it is safe to call")
            .help("remove `unsafe`"));
    }
    if let Some(variadic) = &signature.variadic {
        return Err(Diagnostic::new(codes::MEMBER_SHAPE, variadic.span(), "a member is not variadic")
            .help("take a list: `values: &[T]`"));
    }
    if signature.constness.is_some() || signature.abi.is_some() {
        return Err(shape("a member is a plain `fn` or `async fn`".into()).help("remove `const` and `extern`"));
    }
    let mut inputs = signature.inputs.iter().peekable();
    let has_receiver = matches!(inputs.peek(), Some(FnArg::Receiver(_)));
    if installed {
        if event || observed || get || set || member.is_async || member.main_actor || member.throws.is_some() {
            return Err(Diagnostic::new(
                codes::INSTALLED_SHAPE,
                member.span,
                "an installed closure is `installed` only: not an event, property, `async`, `main_actor` or `throws`",
            )
            .help("remove `event`, `observed`, `get`, `set`, `main_actor`, `throws` and `async`"));
        }
        if has_receiver {
            return Err(Diagnostic::new(
                codes::INSTALLED_SHAPE,
                signature.inputs.first().unwrap().span(),
                "an installed closure has no receiver: the Spec stores the closures",
            )
            .help(format!("fn {name}(f: rexc::Closure<(A,), R>);")));
        }
        if !matches!(signature.output, ReturnType::Default) {
            return Err(Diagnostic::new(
                codes::INSTALLED_SHAPE,
                signature.output.span(),
                "an installed closure returns nothing",
            )
            .help(format!("remove the result: `fn {name}(f: rexc::Closure<(A,), R>);`")));
        }
        member.kind = MemberKind::Installed;
        member.audience = Some(Audience::Rs);
    } else if event {
        if has_receiver {
            return Err(Diagnostic::new(
                codes::EVENT_SHAPE,
                signature.inputs.first().unwrap().span(),
                "an event has no receiver: the module sends it",
            )
            .help(format!("fn {name}(payload: T);")));
        }
        if get || set || member.is_async || member.main_actor {
            return Err(Diagnostic::new(
                codes::EVENT_SHAPE,
                member.span,
                "an event is an event only: not a property, `async` or `main_actor`",
            )
            .help("remove `get`, `set`, `main_actor` and `async`"));
        }
        if !matches!(signature.output, ReturnType::Default) {
            return Err(Diagnostic::new(codes::EVENT_SHAPE, signature.output.span(), "an event returns nothing")
                .help(format!("remove the result: `fn {name}(payload: T);`")));
        }
        member.kind = MemberKind::Event { observed };
    } else {
        if observed {
            return Err(Diagnostic::new(codes::ATTRIBUTE, member.span, "`observed` is an event's")
                .help("write `#[rexc(event, observed)]`, or remove `observed`"));
        }
        match inputs.next() {
            Some(FnArg::Receiver(receiver)) if matches!(receiver.kind, syn::ReceiverKind::Reference(_, _, None)) => {}
            Some(other) => {
                return Err(Diagnostic::new(
                    codes::MEMBER_SHAPE,
                    other.span(),
                    "a member takes `&self`: a module is shared, so a member never takes it by value or `&mut`",
                )
                .help("write `&self`"))
            }
            None => {
                return Err(shape("a member takes `&self` first: it belongs to the module's one instance".into())
                    .help(format!("write `fn {name}(&self, ...)`, or `#[rexc(event)]` for an event")))
            }
        }
        if set && !get {
            return Err(Diagnostic::new(
                codes::PROPERTY_SHAPE,
                member.span,
                "a settable property is `#[rexc(get, set)]`",
            )
            .help("write `#[rexc(get, set)]`"));
        }
        if get {
            member.kind = MemberKind::Property { settable: set };
        }
    }
    for input in inputs {
        let FnArg::Typed(typed) = input else { unreachable!("only the first input can be a receiver") };
        let Pat::Ident(ident) = &*typed.pat else {
            return Err(Diagnostic::new(
                codes::MEMBER_SHAPE,
                typed.pat.span(),
                "a parameter has a name: Kotlin and Swift take it by this name",
            )
            .help("write `name: T`"));
        };
        let mut classes = Classes::default();
        for arg in rexc_args(&typed.attrs)? {
            match (arg.name.as_str(), &arg.value) {
                ("kotlin", Some(value)) => classes.kotlin = Some(value.clone()),
                ("swift", Some(value)) => classes.swift = Some(value.clone()),
                _ => return Err(unknown_argument(&arg, "a parameter takes `kotlin` and `swift`, for a `SharedRef`")),
            }
        }
        let position = if event {
            Position::Nested
        } else if installed {
            Position::Installed
        } else {
            Position::Parameter
        };
        let parameter_name = syn::ext::IdentExt::unraw(&ident.ident).to_string();
        member.parameters.push(Parameter {
            js_name: lower_camel(&parameter_name),
            name: parameter_name,
            ty: type_ref(&typed.ty, position)?,
            syntax: with_borrowed_arguments(&typed.ty),
            classes,
            span: typed.span(),
        });
    }
    if let ReturnType::Type(_, ty) = &signature.output {
        let ty = unwrap_result(ty);
        member.returns = type_ref(ty, Position::Result)?;
        if member.returns != TypeRef::Unit {
            member.returns_syntax = Some(ty.clone());
        }
    }
    match member.kind {
        MemberKind::Event { .. } if member.parameters.len() > 1 => {
            return Err(Diagnostic::new(codes::EVENT_SHAPE, member.parameters[1].span, "an event carries one payload")
                .help("declare a record that carries the values"))
        }
        MemberKind::Property { .. }
            if !member.parameters.is_empty() || member.is_async || member.returns == TypeRef::Unit =>
        {
            return Err(Diagnostic::new(
                codes::PROPERTY_SHAPE,
                member.span,
                "a property takes no parameters, is not async, and returns its value",
            )
            .help(format!("write `fn {name}(&self) -> T;`")))
        }
        MemberKind::Installed if member.parameters.is_empty() => {
            return Err(Diagnostic::new(
                codes::INSTALLED_SHAPE,
                member.span,
                "an installed closure declaration takes at least one closure",
            )
            .help(format!("write `fn {name}(f: rexc::Closure<(A,), R>);`")))
        }
        MemberKind::Installed => {
            let mut seen = Vec::new();
            for parameter in &member.parameters {
                if seen.contains(&parameter.js_name) {
                    return Err(Diagnostic::new(
                        codes::DUPLICATE_MEMBER,
                        parameter.span,
                        format!("two installed closures share the name `{}` in Kotlin and Swift", parameter.js_name),
                    )
                    .help("give each closure parameter a distinct name"));
                }
                seen.push(parameter.js_name.clone());
            }
        }
        _ => {}
    }
    if member.parameters.len() > MAX_ARGUMENTS {
        return Err(Diagnostic::new(
            codes::ARITY,
            member.parameters[MAX_ARGUMENTS].span,
            format!("a member takes at most {MAX_ARGUMENTS} parameters, not {}", member.parameters.len()),
        )
        .help("declare a record that carries them"));
    }
    if module.kotlin.is_some() && member.on_android() {
        check_kotlin(&member)?;
    }
    check_shared_refs(&member)?;
    Ok(member)
}

/// What a Kotlin implementation cannot take: widths with no slot, `Url` and `Date`, an optional buffer, a buffer that a
/// closure returns.
fn check_kotlin(member: &Member) -> Result<()> {
    let types = member.parameters.iter().map(|p| (&p.ty, p.span, true)).chain([(&member.returns, member.span, false)]);
    for (ty, span, parameter) in types {
        if ty.any(&|t| matches!(t, TypeRef::Scalar("i8" | "i16" | "u64"))) {
            return Err(Diagnostic::new(codes::NO_KOTLIN_WIDTH, span, "an integer with no Kotlin slot Rust can fill")
                .help("use `i32` or `i64`, or mark the member `#[rexc(apple)]`"));
        }
        if ty.any(&|t| matches!(t, TypeRef::Url | TypeRef::Date)) {
            return Err(Diagnostic::new(codes::NO_KOTLIN_TYPE, span, "`rexc::Url` and `rexc::Date` have no Kotlin form")
                .help("pass a string or milliseconds, or mark the member `#[rexc(apple)]`"));
        }
        if ty.any(&|t| matches!(t, TypeRef::Optional(inner) if **inner == TypeRef::Buffer)) {
            let help = if parameter {
                "take `&rexc::RexcBuffer` and pass an empty buffer for absence, or declare a separate member without the buffer parameter"
            } else {
                "return `rexc::RexcBuffer` and return an empty buffer for absence, or store a presence flag in the buffer if an empty payload has meaning"
            };
            return Err(Diagnostic::new(
                codes::NO_KOTLIN_SLOT,
                span,
                "a nullable `rexc::RexcBuffer` has no Kotlin slot that carries buffer ownership",
            )
            .help(help));
        }
        if ty.any(&|t| matches!(t, TypeRef::Closure { result, .. } if result.any(&|r| *r == TypeRef::Buffer))) {
            return Err(Diagnostic::new(
                codes::NO_KOTLIN_SLOT,
                span,
                "Kotlin cannot take the `rexc::RexcBuffer` that a Rust closure returns",
            )
            .help("have Kotlin pass the closure a `rexc::RexcBuffer` to fill, give the member a `&rexc::RexcBuffer` parameter, or mark it `#[rexc(apple)]`"));
        }
    }
    Ok(())
}

/// A `SharedRef` is a member's parameter or result, or an optional one, never inside a list, map or closure
/// (DESIGN.md, "Platform objects").
fn check_shared_refs(member: &Member) -> Result<()> {
    let top = |ty: &TypeRef| match ty {
        TypeRef::SharedRef => true,
        TypeRef::Optional(inner) => **inner == TypeRef::SharedRef,
        _ => false,
    };
    // A synchronous closure may take one as an argument; an async closure, a list, a map or an option of one may not.
    let nested = |ty: &TypeRef| match ty {
        TypeRef::Closure { parameters, result, is_async } => {
            (*is_async && parameters.iter().any(|p| p.any(&|t| *t == TypeRef::SharedRef)))
                || parameters.iter().any(|p| !top(p) && p.any(&|t| *t == TypeRef::SharedRef))
                || (*is_async && result.any(&|t| *t == TypeRef::SharedRef))
                || (!top(result) && result.any(&|t| *t == TypeRef::SharedRef))
        }
        _ => !top(ty) && ty.any(&|t| *t == TypeRef::SharedRef),
    };
    let types = member.parameters.iter().map(|p| (&p.ty, p.span)).chain([(&member.returns, member.span)]);
    for (ty, span) in types {
        if nested(ty) {
            return Err(Diagnostic::new(
                codes::SHARED_REF_POSITION,
                span,
                "a `rexc::SharedRef` is a member's parameter or result (or an optional one), never inside another type, and only a synchronous closure takes or returns one",
            )
            .help("pass the object itself, or declare a member for each object"));
        }
    }
    Ok(())
}

/// No two members share a generated name, and none takes a name the generated API or a platform keeps.
fn check_names(module: &ModuleDecl) -> Result<()> {
    for member in &module.members {
        check_member_names(module, member).map_err(|d| d.within(format!("{}::{}", module.name, member.name)))?;
    }
    Ok(())
}

/// The Rust names a member generates.
fn rust_names(member: &Member) -> Vec<String> {
    match member.kind {
        MemberKind::Function => vec![member.name.clone()],
        MemberKind::Property { settable: false } => vec![member.name.clone()],
        MemberKind::Property { settable: true } => vec![member.name.clone(), format!("set_{}", member.name)],
        MemberKind::Event { .. } => vec![format!("on_{}", member.name), format!("emit_{}", member.name)],
        MemberKind::Installed => vec![format!("install_{}", member.name)],
    }
}

/// The Kotlin and Swift member names a member generates.
fn platform_names(member: &Member) -> Vec<String> {
    match member.kind {
        MemberKind::Installed => {
            vec![member.js_name.clone(), format!("{}OrNull", member.js_name), member.wire_name()]
        }
        _ => vec![member.js_name.clone()],
    }
}

/// `member`'s names against the reserved ones, the keywords, and those of the members before it.
fn check_member_names(module: &ModuleDecl, member: &Member) -> Result<()> {
    let earlier = module.members.iter().take_while(|m| !std::ptr::eq(*m, member));
    for name in rust_names(member) {
        if RESERVED.contains(&name.as_str()) {
            return Err(Diagnostic::new(
                codes::RESERVED_NAME,
                member.span,
                format!("`{name}` is a name the generated API uses itself"),
            )
            .help("rename the member; `#[rexc(name = \"...\")]` keeps its name in Kotlin, Swift and JavaScript"));
        }
        if let Some(first) = earlier.clone().find(|m| rust_names(m).contains(&name)) {
            return Err(Diagnostic::new(
                codes::DUPLICATE_MEMBER,
                member.span,
                format!("`{}` is `{name}` in Rust too", first.name),
            )
            .help("rename one of them"));
        }
    }
    for name in platform_names(member) {
        if let Some(first) = earlier.clone().find(|m| platform_names(m).contains(&name)) {
            return Err(Diagnostic::new(
                codes::DUPLICATE_MEMBER,
                member.span,
                format!("`{}` is `{name}` in Kotlin, Swift and JavaScript too", first.name),
            )
            .help("give one of them another name with `#[rexc(name = \"...\")]`"));
        }
    }
    if let Some(language) = keyword_in(module, &member.js_name) {
        return Err(Diagnostic::new(
            codes::RESERVED_NAME,
            member.span,
            format!("`{}` is a {language} keyword", member.js_name),
        )
        .help(format!("#[rexc(name = \"{}Value\")]", member.js_name)));
    }
    for parameter in &member.parameters {
        if let Some(language) = keyword_in(module, &parameter.js_name) {
            return Err(Diagnostic::new(
                codes::RESERVED_NAME,
                parameter.span,
                format!("the parameter `{}` is a {language} keyword", parameter.js_name),
            )
            .help(format!("rename it, such as `{}_value`", parameter.name)));
        }
    }
    Ok(())
}

/// The language among those implementing `module` in which `name` is a hard keyword, one no identifier may be without
/// backticks. A module with no implementation yet is held to both languages.
fn keyword_in(module: &ModuleDecl, name: &str) -> Option<&'static str> {
    let unimplemented = module.kotlin.is_none() && module.swift.is_none();
    if (module.kotlin.is_some() || unimplemented) && KOTLIN_KEYWORDS.contains(&name) {
        return Some("Kotlin");
    }
    if (module.swift.is_some() || unimplemented) && SWIFT_KEYWORDS.contains(&name) {
        return Some("Swift");
    }
    None
}

/// `rexc::Result<T>` as `T`; any other type as itself.
fn unwrap_result(ty: &Type) -> &Type {
    if let Type::Path(path) = ty {
        let segments: Vec<String> = path.path.segments.iter().map(|s| s.ident.to_string()).collect();
        if segments == ["rexc", "Result"] || segments == ["Result"] {
            if let PathArguments::AngleBracketed(arguments) = &path.path.segments.last().unwrap().arguments {
                if let Some(GenericArgument::Type(inner)) = arguments.args.first() {
                    return inner;
                }
            }
        }
    }
    ty
}

/// A parameter's type with each reference among a closure's parameters named by `rexc::Borrowed`: a reference in a type
/// would need a lifetime, and there is none that means "for each call".
fn with_borrowed_arguments(ty: &Type) -> Type {
    let mut ty = ty.clone();
    let closure = match &mut ty {
        Type::Reference(reference) => &mut *reference.elem,
        ty => ty,
    };
    let Type::Path(path) = closure else { return ty };
    let Some(last) = path.path.segments.last_mut().filter(|segment| segment.ident == "Closure") else { return ty };
    let PathArguments::AngleBracketed(arguments) = &mut last.arguments else { return ty };
    if let Some(GenericArgument::Type(Type::Tuple(parameters))) = arguments.args.first_mut() {
        for parameter in &mut parameters.elems {
            if let Type::Reference(reference) = parameter {
                let borrowed = &reference.elem;
                *parameter = syn::parse_quote_spanned!(reference.span()=> rexc::Borrowed<#borrowed>);
            }
        }
    }
    ty
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Position {
    /// A member's parameter: borrowed where the type has a borrowed form.
    Parameter,
    /// A Rust module's parameter may use an owned or borrowed value.
    RustParameter,
    /// Behind `&` as a member's parameter: `&Record`, `&rexc::Closure<..>`.
    Borrowed,
    /// Inside `Option` as a member's parameter: `Option<&str>`, `Option<&Record>`.
    OptionalParameter,
    Result,
    /// Inside another type, a closure's parameter or result, an event's payload, a field.
    Nested,
    /// A parameter of a `rexc::Closure`: owned, or `&str` or `&[u8]`, which the closure borrows for the call.
    ClosureParameter,
    /// A parameter of an `rexc::AsyncClosure`, whose future outlives the call: owned.
    AsyncClosureParameter,
    /// A parameter of `#[rexc(installed)]`: an owned `rexc::Closure` or `rexc::AsyncClosure`.
    Installed,
}

/// A member type: owned (`String`, `Vec<T>`, `Record`) where it is a result or inside another type, borrowed where it
/// is a parameter (`&str`, `&[T]`, `&Record`, `Option<&T>`, `&rexc::Closure<(A,), R>`).
pub(crate) fn type_ref(ty: &Type, position: Position) -> Result<TypeRef> {
    let at = |code: &'static str, message: String| Diagnostic::new(code, ty.span(), message);
    let written = quote_type(ty);
    match ty {
        Type::Reference(reference) => {
            if position == Position::Installed {
                return Err(at(
                    codes::BORROWING,
                    format!("`{written}`: an installed closure is taken by value so installing hands ownership over"),
                )
                .help("remove `&`: write `rexc::Closure<(A,), R>` or `rexc::AsyncClosure<(A,), R>`"));
            }
            if position == Position::ClosureParameter && reference.mutability.is_none() {
                match &*reference.elem {
                    Type::Path(path) if path.path.is_ident("str") => return Ok(TypeRef::String),
                    Type::Slice(slice) if matches!(&*slice.elem, Type::Path(path) if path.path.is_ident("u8")) => {
                        return Ok(TypeRef::Bytes)
                    }
                    _ => {}
                }
                return Err(at(codes::BORROWING, format!("`{written}`: a closure borrows only `&str` and `&[u8]`"))
                    .help("write the owned type: `Vec<T>`, `T`"));
            }
            if position == Position::AsyncClosureParameter {
                return Err(at(
                    codes::BORROWING,
                    format!("`{written}`: an async closure's arguments are owned, as its future outlives the call"),
                )
                .help("write the owned type: `String`, `Vec<T>`, `T`"));
            }
            if !matches!(position, Position::Parameter | Position::OptionalParameter | Position::RustParameter) {
                return Err(at(codes::BORROWING, format!("`{written}`: only a member's parameter is borrowed"))
                    .help("write the owned type: `String`, `Vec<T>`, `T`"));
            }
            if reference.mutability.is_some() {
                return Err(at(codes::BORROWING, format!("`{written}`: a parameter is never `&mut`"))
                    .help("remove `mut`: the platform gets a copy, and returns what it changes"));
            }
            return match &*reference.elem {
                Type::Path(path) if path.path.is_ident("str") => Ok(TypeRef::String),
                Type::Slice(slice) => Ok(match type_ref(&slice.elem, Position::Nested)? {
                    TypeRef::Scalar("u8") => TypeRef::Bytes,
                    element => TypeRef::List(Box::new(element)),
                }),
                inner => {
                    type_ref(inner, if position == Position::Parameter { Position::Borrowed } else { Position::Nested })
                }
            };
        }
        Type::Tuple(tuple) if tuple.elems.is_empty() => {
            if position == Position::Installed {
                return Err(at(
                    codes::INSTALLED_SHAPE,
                    format!("`{written}`: every parameter of `#[rexc(installed)]` must be a closure"),
                )
                .help("write `rexc::Closure<(A,), R>` or `rexc::AsyncClosure<(A,), R>`"));
            }
            return Ok(TypeRef::Unit);
        }
        Type::Path(_) => {}
        _ => {
            return Err(at(codes::NO_FORM, format!("the type `{written}` has no Kotlin, Swift or JavaScript form"))
                .help(
                "use a scalar, a string, bytes, a list, a map, an `Option`, a `rexc::` type or a type with a Rexc derive",
            ))
        }
    }
    let Type::Path(path) = ty else { unreachable!() };
    if path.qself.is_some() {
        return Err(at(codes::NO_FORM, format!("the type `{written}` has no Kotlin, Swift or JavaScript form")).help(
            "use a scalar, a string, bytes, a list, a map, an `Option`, a `rexc::` type or a type with a Rexc derive",
        ));
    }
    let segments: Vec<String> = path.path.segments.iter().map(|s| s.ident.to_string()).collect();
    let last = path.path.segments.last().unwrap();
    let arguments = || -> Result<Vec<&Type>> {
        let PathArguments::AngleBracketed(arguments) = &last.arguments else {
            return Err(at(codes::NO_FORM, format!("`{written}` needs its type arguments"))
                .help("write them, such as `Option<i32>`"));
        };
        Ok(arguments
            .args
            .iter()
            .filter_map(|a| match a {
                GenericArgument::Type(inner) => Some(inner),
                _ => None,
            })
            .collect())
    };
    let argument = |index: usize| -> Result<&Type> {
        arguments()?.get(index).copied().ok_or_else(|| {
            at(codes::NO_FORM, format!("`{written}` needs its type arguments"))
                .help("write them, such as `Option<i32>`")
        })
    };
    let name = last.ident.to_string();
    let rexc = segments.len() == 2 && segments[0] == "rexc";
    let bare = segments.len() == 1;
    if position == Position::Installed && !(rexc && matches!(name.as_str(), "Closure" | "AsyncClosure")) {
        return Err(at(
            codes::INSTALLED_SHAPE,
            format!("`{written}`: every parameter of `#[rexc(installed)]` must be a closure"),
        )
        .help("write `rexc::Closure<(A,), R>` or `rexc::AsyncClosure<(A,), R>`"));
    }
    // A type a parameter must borrow, written owned.
    let owned_parameter = |borrowed: &str| -> Result<()> {
        if position == Position::Parameter {
            return Err(at(codes::BORROWING, format!("a parameter takes `{written}` borrowed"))
                .help(format!("write `{borrowed}`")));
        }
        Ok(())
    };
    Ok(match name.as_str() {
        "bool" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "f32" | "f64" if bare => {
            TypeRef::Scalar(scalar_name(&name))
        }
        "usize" | "isize" | "char" | "i128" | "u128" if bare => {
            return Err(at(codes::NO_FORM, format!("`{name}` has no Kotlin, Swift or JavaScript form"))
                .help("use a fixed-width integer or a String"))
        }
        "String" if bare => {
            owned_parameter("&str")?;
            TypeRef::String
        }
        "Url" if rexc => TypeRef::Url,
        "Date" if rexc => TypeRef::Date,
        "RexcBuffer" if rexc => {
            owned_parameter("&rexc::RexcBuffer")?;
            TypeRef::Buffer
        }
        "SharedRef" if rexc => {
            owned_parameter("&rexc::SharedRef")?;
            TypeRef::SharedRef
        }
        "ActivityId" if rexc => TypeRef::Activity,
        "Option" if bare => {
            let inner = argument(0)?;
            let inner_position = match position {
                Position::RustParameter => Position::RustParameter,
                Position::Parameter => Position::OptionalParameter,
                _ => Position::Nested,
            };
            if let Type::Path(p) = inner {
                if p.path.segments.last().is_some_and(|s| s.ident == "Closure" || s.ident == "AsyncClosure") {
                    return Err(at(codes::CLOSURE_POSITION, "a closure is never optional".into())
                        .help("declare a second member without it, or pass a closure that does nothing"));
                }
            }
            TypeRef::Optional(Box::new(type_ref(inner, inner_position)?))
        }
        "JsOption" if bare || rexc => {
            TypeRef::JsOption(Box::new(type_ref(argument(0)?, Position::Nested)?))
        }
        "OrderedMap" if bare || rexc => {
            TypeRef::OrderedMap(Box::new(type_ref(argument(0)?, Position::Nested)?))
        }
        "JsonValue" if bare || rexc => TypeRef::JsonValue,
        "Vec" if bare => {
            owned_parameter("&[T]")?;
            match type_ref(argument(0)?, Position::Nested)? {
                TypeRef::Scalar("u8") => TypeRef::Bytes,
                element => TypeRef::List(Box::new(element)),
            }
        }
        "HashMap" if bare || segments.ends_with(&["collections".into(), "HashMap".into()]) => {
            owned_parameter("&HashMap<String, T>")?;
            if !matches!(argument(0)?, Type::Path(p) if p.path.is_ident("String")) {
                return Err(
                    at(codes::MAP_KEY, format!("`{written}`: a map's keys are strings")).help("key it by `String`")
                );
            }
            TypeRef::Map(Box::new(type_ref(argument(1)?, Position::Nested)?))
        }
        "Closure" | "AsyncClosure" if rexc => {
            if !matches!(position, Position::Borrowed | Position::Installed) {
                return Err(at(
                    codes::CLOSURE_POSITION,
                    format!("`{written}`: a closure is a member's parameter only, borrowed"),
                )
                .help(format!("take it as a parameter: `f: &rexc::{name}<(A,), R>`")));
            }
            let parameters = match argument(0)? {
                Type::Tuple(tuple) => {
                    let position = if name == "AsyncClosure" {
                        Position::AsyncClosureParameter
                    } else {
                        Position::ClosureParameter
                    };
                    tuple.elems.iter().map(|t| type_ref(t, position)).collect::<Result<Vec<_>>>()?
                }
                other => {
                    return Err(Diagnostic::new(
                        codes::CLOSURE_POSITION,
                        other.span(),
                        "a closure's parameters are a tuple",
                    )
                    .help("write `rexc::Closure<(i32,), bool>`, or `rexc::Closure<(), ()>` for none"))
                }
            };
            if parameters.len() > MAX_ARGUMENTS {
                return Err(at(codes::ARITY, format!("a closure takes at most {MAX_ARGUMENTS} arguments"))
                    .help("pass a record"));
            }
            TypeRef::Closure {
                parameters,
                result: Box::new(type_ref(argument(1)?, Position::Nested)?),
                is_async: name == "AsyncClosure",
            }
        }
        _ if bare && matches!(last.arguments, PathArguments::None) => TypeRef::Named(name),
        _ if !bare => {
            return Err(at(codes::UNKNOWN_TYPE, format!("`{written}`: a declaration names a type without its path"))
                .help("import it with `use` and write its name"))
        }
        _ => {
            return Err(at(
                codes::UNKNOWN_TYPE,
                format!("`{written}`: a generic type other than `Option`, `Vec` and `HashMap` has no form"),
            )
            .help("declare a record, enum or union with a Rexc derive, and name it"))
        }
    })
}

/// Reads the arguments of an attribute (`kotlin = "a.B", rs`).
pub fn read_args(args: proc_macro2::TokenStream) -> Result<Vec<Arg>> {
    use syn::parse::Parser;
    let mut out = Vec::new();
    let parser = syn::meta::parser(|meta| {
        let name = meta.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default();
        let span = meta.path.span();
        if name == "throws" && meta.input.peek(syn::token::Paren) {
            let contents;
            syn::parenthesized!(contents in meta.input);
            let path: syn::TypePath = contents.parse()?;
            if !contents.is_empty() || path.qself.is_some() {
                return Err(contents.error("expected one named error enum"));
            }
            out.push(Arg { name, value: Some(quote_type(&Type::Path(path))), span });
        } else if meta.input.peek(syn::Token![=]) {
            let value: syn::LitStr = meta.value()?.parse()?;
            out.push(Arg { name, value: Some(value.value()), span });
        } else {
            out.push(Arg { name, value: None, span });
        }
        Ok(())
    });
    parser.parse2(args)?;
    Ok(out)
}
