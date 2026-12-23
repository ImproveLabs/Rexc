//! `#[rexc::module]`: the trait becomes a struct with the module's typed caller API (REXC.md 6.1), bound to Kotlin through
//! Rexc's host on Android, to Swift through the module's vtable on Apple platforms (Appendix B), and to a mock where the
//! platform has no implementation or the `mock` feature of `rexc` is on.
//!
//! The API is written once per platform, each inside `rexc::on_android!` or `rexc::on_apple!`, so a member that exists on
//! one platform only (`#[rexc(android)]`) is simply absent from the other. Within a platform the native half and the mock
//! half sit in `rexc`'s gate macros, which `rexc`'s own features decide.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use rexc_decl::{transport, Audience, Member, MemberKind, ModuleDecl, TypeRef};
use syn::{Ident, Type};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Platform {
    Android,
    Apple,
    Web,
}

impl Platform {
    /// Target `#[cfg(...)]` attribute for this platform, or `None` when statically disabled by `rexc`'s features.
    fn cfg(self) -> Option<TokenStream> {
        match self {
            Platform::Android => Some(if cfg!(feature = "jvm") {
                quote! { #[cfg(not(target_arch = "wasm32"))] }
            } else {
                quote! { #[cfg(all(not(target_arch = "wasm32"), not(target_vendor = "apple")))] }
            }),
            Platform::Apple => {
                if cfg!(feature = "jvm") {
                    None
                } else {
                    Some(quote! { #[cfg(target_vendor = "apple")] })
                }
            }
            Platform::Web => Some(quote! { #[cfg(target_arch = "wasm32")] }),
        }
    }
}

pub fn expand(item: &syn::ItemTrait, decl: &ModuleDecl) -> TokenStream {
    let vis = &item.vis;
    let name = &item.ident;
    let js_name = &decl.js_name;
    let doc = doc(decl.doc.as_deref());
    if decl.audience == Audience::Js {
        return quote! {
            #doc
            #vis struct #name;
            impl #name {
                pub const NAME: &'static str = #js_name;
            }
        };
    }
    let inner = format_ident!("{}Inner", decl.name);
    let android = api(decl, vis, Platform::Android);
    let apple = api(decl, vis, Platform::Apple);
    let web = api(decl, vis, Platform::Web);
    quote! {
        #doc
        #vis struct #name {
            inner: #inner,
        }

        impl #name {
            pub const NAME: &'static str = #js_name;

            /// The module, bound on first use. Panics when it is not the module this code was compiled from, or
            /// (Android) while no `RexcHost` is started; `try_get` returns the error instead.
            #[inline]
            pub fn get() -> rexc::Bound<#name> {
                match Self::try_get() {
                    Ok(module) => module,
                    Err(error) => panic!("{error}"),
                }
            }
        }

        #android
        #apple
        #web
    }
}

fn doc(doc: Option<&str>) -> TokenStream {
    let lines = doc.into_iter().flat_map(str::lines).map(|line| format!(" {line}"));
    quote! { #(#[doc = #lines])* }
}

fn ident(name: &str) -> Ident {
    syn::parse_str::<Ident>(name).unwrap_or_else(|_| Ident::new_raw(name, Span::call_site()))
}

/// How a platform's half is gated: native and mock inside `rexc`'s gates, or only a mock where the platform has no
/// implementation.
struct Gate {
    platform: Platform,
    native: bool,
}

impl Gate {
    fn use_native(&self) -> bool {
        self.native && !cfg!(feature = "mock")
    }

    fn both(&self, native: TokenStream, mock: TokenStream) -> TokenStream {
        if self.use_native() {
            native
        } else {
            mock
        }
    }
}

/// One platform's API: the module's binding, its mock, and its members.
fn api(decl: &ModuleDecl, vis: &syn::Visibility, platform: Platform) -> TokenStream {
    let Some(cfg) = platform.cfg() else {
        return TokenStream::new();
    };
    let members: Vec<&Member> = decl
        .members
        .iter()
        .filter(|m| m.callable_from_rust(decl))
        .filter(|m| match platform {
            Platform::Android => m.on_android(),
            Platform::Apple => m.on_apple(),
            Platform::Web => m.on_web(),
        })
        .collect();
    let gate = Gate {
        platform,
        native: match platform {
            Platform::Android => decl.kotlin.is_some(),
            Platform::Apple => decl.swift.is_some(),
            Platform::Web => decl.web.is_some(),
        },
    };
    let name = ident(&decl.name);
    let binding = if gate.use_native() {
        match platform {
            Platform::Android => android_binding(decl, &members, &cfg),
            Platform::Apple => apple_binding(decl, &members, &cfg),
            Platform::Web => web_binding(decl, &members, &cfg),
        }
    } else {
        mock_binding(decl, vis, &members, platform, &cfg)
    };
    let methods: Vec<TokenStream> = members.iter().map(|m| method(m, &gate)).collect();
    let events = events_trait(decl, vis, &members, &cfg);
    let signatures = signatures(decl, &members);
    quote! {
        #binding
        #events

        #cfg
        #[allow(clippy::type_complexity)]
        impl #name {
            /// Every member as this code was compiled from its declaration: what binding checks.
            pub fn signatures() -> Vec<rexc::wire::Signature> {
                vec![#(#signatures),*]
            }

            #(#methods)*
        }
    }
}

// MARK: - Types and texts

fn wire(ty: &Type) -> TokenStream {
    quote! { <#ty as rexc::Wire>::write as rexc::wire::Part }
}

fn result(member: &Member) -> TokenStream {
    match &member.returns_syntax {
        Some(ty) => quote! { #ty },
        None => quote! { () },
    }
}

fn payload(member: &Member) -> TokenStream {
    match member.parameters.first() {
        Some(p) => {
            let ty = &p.syntax;
            quote! { #ty }
        }
        None => quote! { () },
    }
}

/// An expression of the member's canonical text (the setter's with `setter`).
fn text(member: &Member, setter: bool) -> TokenStream {
    let result = result(member);
    match member.kind {
        MemberKind::Function | MemberKind::Installed => {
            let parameters = member.parameters.iter().map(|p| wire(&p.syntax));
            let is_async = member.is_async;
            quote! { rexc::wire::function(#is_async, &[#(#parameters),*], <#result as rexc::Wire>::write) }
        }
        MemberKind::Property { .. } if setter => {
            quote! { rexc::wire::function(false, &[<#result as rexc::Wire>::write as rexc::wire::Part], <() as rexc::Wire>::write) }
        }
        MemberKind::Property { .. } => quote! { rexc::wire::function(false, &[], <#result as rexc::Wire>::write) },
        MemberKind::Event { .. } => {
            let payload = payload(member);
            quote! { rexc::wire::Text::of::<#payload>() }
        }
    }
}

/// What a setter takes: the property's type borrowed as a parameter would be.
fn borrowed(ty: &Type) -> TokenStream {
    let Type::Path(path) = ty else { return quote! { &#ty } };
    let Some(last) = path.path.segments.last() else { return quote! { &#ty } };
    let inner = match &last.arguments {
        syn::PathArguments::AngleBracketed(args) => args.args.iter().find_map(|a| match a {
            syn::GenericArgument::Type(t) => Some(t),
            _ => None,
        }),
        _ => None,
    };
    match (last.ident.to_string().as_str(), inner) {
        ("String", _) => quote! { &str },
        ("Vec", Some(inner)) => quote! { &[#inner] },
        ("Option", Some(inner)) => {
            let inner = borrowed(inner);
            quote! { Option<#inner> }
        }
        ("bool" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "f32" | "f64" | "ActivityId", _) => {
            quote! { #ty }
        }
        _ => quote! { &#ty },
    }
}

fn method_name(member: &Member) -> Ident {
    ident(&member.name)
}

fn parameters(member: &Member) -> Vec<TokenStream> {
    member
        .parameters
        .iter()
        .map(|p| {
            let name = ident(&p.name);
            let ty = &p.syntax;
            quote! { #name: #ty }
        })
        .collect()
}

fn arguments(member: &Member) -> Vec<Ident> {
    member.parameters.iter().map(|p| ident(&p.name)).collect()
}

fn field(member: &Member, prefix: &str) -> Ident {
    format_ident!("{prefix}_{}", member.name.trim_start_matches("r#"))
}

fn is_shared_ref(ty: &TypeRef) -> Option<bool> {
    match ty {
        TypeRef::SharedRef => Some(false),
        TypeRef::Optional(inner) if **inner == TypeRef::SharedRef => Some(true),
        _ => None,
    }
}

// MARK: - Signatures

fn signatures(decl: &ModuleDecl, members: &[&Member]) -> Vec<TokenStream> {
    let mut out = Vec::new();
    let android = decl.kotlin.is_some();
    let shape = |s: Option<String>| match s {
        Some(s) if android => quote! { Some(#s) },
        _ => quote! { None },
    };
    for member in members {
        let name = member.wire_name();
        let text = text(member, false);
        let kind = match member.kind {
            MemberKind::Function | MemberKind::Installed => quote! { Function },
            MemberKind::Property { .. } => quote! { Getter },
            MemberKind::Event { .. } => quote! { Event },
        };
        let member_shape = shape(transport::member(member));
        out.push(quote! {
            rexc::wire::Signature { kind: rexc::wire::Kind::#kind, name: #name, text: #text, shape: #member_shape }
        });
        if member.kind == (MemberKind::Property { settable: true }) {
            let text = text_setter(member);
            let setter_shape = shape(Some(transport::setter(member)));
            out.push(quote! {
                rexc::wire::Signature { kind: rexc::wire::Kind::Setter, name: #name, text: #text, shape: #setter_shape }
            });
        }
    }
    out
}

fn text_setter(member: &Member) -> TokenStream {
    text(member, true)
}

// MARK: - Bindings

fn android_binding(decl: &ModuleDecl, members: &[&Member], cfg: &TokenStream) -> TokenStream {
    let name = ident(&decl.name);
    let inner = format_ident!("{}Inner", decl.name);
    let mut fields = Vec::new();
    let mut binds = Vec::new();
    for member in members {
        let js = &member.js_name;
        match member.kind {
            MemberKind::Function => {
                let field = field(member, "f");
                let shape = transport::member(member).unwrap_or_default();
                let text = text(member, false);
                fields.push(quote! { #field: rexc::android::Function, });
                binds.push(quote! {
                    #field: module.bind(rexc::android::Kind::Function, #js, &rexc::wire::android_binding(#shape, &#text))?,
                });
            }
            MemberKind::Property { settable } => {
                let get = field(member, "get");
                let shape = transport::member(member).unwrap_or_default();
                let text = text(member, false);
                fields.push(quote! { #get: rexc::android::Function, });
                binds.push(quote! {
                    #get: module.bind(rexc::android::Kind::Getter, #js, &rexc::wire::android_binding(#shape, &#text))?,
                });
                if settable {
                    let set = field(member, "set");
                    let shape = transport::setter(member);
                    let text = text_setter(member);
                    fields.push(quote! { #set: rexc::android::Function, });
                    binds.push(quote! {
                        #set: module.bind(rexc::android::Kind::Setter, #js, &rexc::wire::android_binding(#shape, &#text))?,
                    });
                }
            }
            MemberKind::Event { .. } => {}
            MemberKind::Installed => {
                let wire_name = member.wire_name();
                let field = field(member, "install");
                let shape = transport::member(member).unwrap_or_default();
                let text = text(member, false);
                fields.push(quote! { #field: rexc::android::Function, });
                binds.push(quote! {
                    #field: module.bind(rexc::android::Kind::Function, #wire_name, &rexc::wire::android_binding(#shape, &#text))?,
                });
            }
        }
    }
    quote! {
        #cfg
        #[doc(hidden)]
        struct #inner {
            module: rexc::android::Module,
            #(#fields)*
        }

        #cfg
        impl #name {
            /// The module bound to the process's current host (`rexc::android::host`), bound again when the host
            /// changes. Fails while no `RexcHost` is started.
            #[inline]
            pub fn try_get() -> rexc::Result<rexc::Bound<#name>> {
                static MODULE: rexc::android::HostCache<#name> = rexc::android::HostCache::new();
                MODULE.get(Self::bind).map(rexc::Bound::from)
            }

            pub fn bind(host: &rexc::android::Host) -> rexc::Result<Self> {
                Self::bind_as(host, Self::NAME)
            }

            /// Binds every member once; a module that drifted from this declaration fails here, naming the member.
            pub fn bind_as(host: &rexc::android::Host, name: &str) -> rexc::Result<Self> {
                let module = host.module(name)?;
                Ok(#name { inner: #inner { #(#binds)* module } })
            }

            /// The bound Kotlin module, for the runtime's generic calls.
            pub fn raw(&self) -> &rexc::android::Module {
                &self.inner.module
            }
        }
    }
}

fn web_closure_arg_indices(member: &Member) -> TokenStream {
    let indices: Vec<u8> = member
        .parameters
        .iter()
        .enumerate()
        .filter(|(_, p)| matches!(p.ty, TypeRef::Closure { .. }))
        .map(|(index, _)| index as u8)
        .collect();
    let literals = indices.iter().map(|index| quote! { #index });
    quote! { &[#(#literals),*] }
}

fn web_binding(decl: &ModuleDecl, members: &[&Member], cfg: &TokenStream) -> TokenStream {
    let name = ident(&decl.name);
    let inner = format_ident!("{}Inner", decl.name);
    let mut fields = Vec::new();
    let mut binds = Vec::new();
    for member in members {
        let js = &member.js_name;
        let text = text(member, false);
        match member.kind {
            MemberKind::Function => {
                let field = field(member, "f");
                let closure_args = web_closure_arg_indices(member);
                fields.push(quote! { #field: rexc::web::Function, });
                binds.push(quote! {
                    #field: binding.bind(rexc::web::Kind::Function, #js, &#text, None, #closure_args)?,
                });
            }
            MemberKind::Property { settable } => {
                let get = field(member, "get");
                let empty = quote! { &[] as &[u8] };
                fields.push(quote! { #get: rexc::web::Function, });
                binds.push(quote! { #get: binding.bind(rexc::web::Kind::Getter, #js, &#text, None, #empty)?, });
                if settable {
                    let set = field(member, "set");
                    let set_text = text_setter(member);
                    fields.push(quote! { #set: rexc::web::Function, });
                    binds.push(quote! {
                        #set: binding.bind(rexc::web::Kind::Setter, #js, &#set_text, None, #empty)?,
                    });
                }
            }
            MemberKind::Event { .. } | MemberKind::Installed => {}
        }
    }
    quote! {
        #cfg
        #[doc(hidden)]
        struct #inner {
            module: rexc::web::Module,
            #(#fields)*
        }

        #cfg
        impl #name {
            pub fn try_get() -> rexc::Result<rexc::Bound<#name>> {
                static MODULE: rexc::web::HostCache<#name> = rexc::web::HostCache::new();
                MODULE.get(|host| {
                    let module = host.module(Self::NAME)?;
                    let binding = module.clone();
                    Ok(#name { inner: #inner {
                        module,
                        #(#binds)*
                    } })
                }).map(rexc::Bound::from)
            }
        }
    }
}

fn web_js_arguments(member: &Member) -> TokenStream {
    web_js_values(member.parameters.iter().map(|p| (ident(&p.name), &p.ty)))
}

/// The JavaScript array of a call's values.
fn web_js_values<'a>(values: impl Iterator<Item = (Ident, &'a TypeRef)>) -> TokenStream {
    let pushes = values.map(|(name, ty)| {
        // Method lookup dereferences borrowed records without requiring JsArg for &T.
        if matches!(ty, TypeRef::Optional(_)) {
            quote! {
                arr.push(&match &#name {
                    Some(value) => value.into_js_arg(),
                    None => ::rexc::web::js_wire::JsValue::NULL,
                });
            }
        } else {
            quote! { arr.push(&#name.into_js_arg()); }
        }
    });
    quote! {
        {
            use ::rexc::web::js_wire::IntoJsArg as _;
            let arr = ::rexc::web::js_wire::Array::new();
            #(#pushes)*
            arr.into()
        }
    }
}

fn web_call(member: &Member, prefix: &str) -> TokenStream {
    let field = field(member, prefix);
    let args = web_js_arguments(member);
    let result = result(member);
    if member.is_async {
        if member.returns == TypeRef::Unit {
            return quote! {
                let js_args = #args;
                let call = self.inner.#field.clone();
                return rexc::AsyncCall::spawn(async move {
                    call.invoke_js_async(js_args).await?;
                    Ok(())
                });
            };
        }
        return quote! {
            let js_args = #args;
            let call = self.inner.#field.clone();
            return rexc::AsyncCall::spawn(async move {
                let value = call.invoke_js_async(js_args).await?;
                <#result as ::rexc::web::JsArg>::from_js(&value)
            });
        };
    }
    if member.returns == TypeRef::Unit {
        quote! {
            let js_args = #args;
            return self.inner.#field.invoke_js(js_args).map(|_| ());
        }
    } else {
        quote! {
            let js_args = #args;
            let value = self.inner.#field.invoke_js(js_args)?;
            <#result as ::rexc::web::JsArg>::from_js(&value)
        }
    }
}

fn web_getter(member: &Member) -> TokenStream {
    web_call(member, "get")
}

fn web_setter(member: &Member) -> TokenStream {
    let field = field(member, "set");
    let args = web_js_values(std::iter::once((ident("value"), &member.returns)));
    quote! {
        return self.inner.#field.invoke_js(#args).map(|_| ());
    }
}

/// Whether a type crosses as a single C register in `REXC_ABI_DIRECT`: scalars, `Date` (`f64`),
/// `RexcBuffer` (`u64`), and `SharedRef` / `Option<SharedRef>` (`*mut c_void`).
fn is_direct_type(ty: &TypeRef) -> bool {
    match ty {
        TypeRef::Scalar(_) | TypeRef::Date | TypeRef::Buffer | TypeRef::SharedRef => true,
        TypeRef::Optional(inner) => matches!(inner.as_ref(), TypeRef::SharedRef),
        _ => false,
    }
}

/// Whether a member is called with C values (`direct`): synchronous (including sync `@MainActor`) and every value
/// direct-eligible.
fn is_direct(parameters: &[&TypeRef], result: &TypeRef, member: &Member) -> bool {
    !member.is_async
        && parameters.iter().all(|t| is_direct_type(t))
        && (is_direct_type(result) || *result == TypeRef::Unit)
}

fn apple_abi(member: &Member, setter: bool) -> TokenStream {
    let (parameters, result): (Vec<&TypeRef>, &TypeRef) = match member.kind {
        MemberKind::Function | MemberKind::Installed => (member.parameters.iter().map(|p| &p.ty).collect(), &member.returns),
        MemberKind::Property { .. } if setter => (vec![&member.returns], &TypeRef::Unit),
        _ => (vec![], &member.returns),
    };
    let abi = if member.is_async {
        quote! { Async }
    } else if is_direct(&parameters, result, member) {
        quote! { Direct }
    } else {
        quote! { Buffer }
    };
    let main_actor = member.main_actor;
    quote! { Some((rexc::apple::Abi::#abi, #main_actor)) }
}

fn apple_binding(decl: &ModuleDecl, members: &[&Member], cfg: &TokenStream) -> TokenStream {
    let name = ident(&decl.name);
    let inner = format_ident!("{}Inner", decl.name);
    let class = decl.swift.as_deref().unwrap_or_default();
    let symbol = format_ident!("rexc_apple_{class}_vtable");
    let mut fields = Vec::new();
    let mut binds = Vec::new();
    let mut checks = Vec::new();
    for member in members {
        let js = &member.js_name;
        match member.kind {
            MemberKind::Function => {
                let field = field(member, "f");
                let text = text(member, false);
                let abi = apple_abi(member, false);
                fields.push(quote! { #field: rexc::apple::Entry, });
                binds.push(quote! { #field: module.member(#js, rexc::apple::Kind::Function, &#text, #abi)?, });
            }
            MemberKind::Property { settable } => {
                let get = field(member, "get");
                let text = text(member, false);
                let abi = apple_abi(member, false);
                fields.push(quote! { #get: rexc::apple::Entry, });
                binds.push(quote! { #get: module.member(#js, rexc::apple::Kind::Getter, &#text, #abi)?, });
                if settable {
                    let set = field(member, "set");
                    let set_name = format!("set:{js}");
                    let text = text_setter(member);
                    let abi = apple_abi(member, true);
                    fields.push(quote! { #set: rexc::apple::Entry, });
                    binds.push(quote! { #set: module.member(#set_name, rexc::apple::Kind::Setter, &#text, #abi)?, });
                }
            }
            MemberKind::Event { .. } => {
                let text = text(member, false);
                checks.push(quote! { module.member(#js, rexc::apple::Kind::Event, &#text, None)?; });
            }
            MemberKind::Installed => {
                let wire_name = member.wire_name();
                let field = field(member, "install");
                let text = text(member, false);
                let abi = apple_abi(member, false);
                fields.push(quote! { #field: rexc::apple::Entry, });
                binds.push(quote! { #field: module.member(#wire_name, rexc::apple::Kind::Function, &#text, #abi)?, });
            }
        }
    }
    quote! {
        #cfg
        unsafe extern "C" {
            fn #symbol() -> *const rexc::apple::VTable;
        }

        #cfg
        #[doc(hidden)]
        struct #inner {
            module: rexc::apple::Module,
            #(#fields)*
        }

        #cfg
        impl #name {
            /// The module, bound once: every member is found by name and its fingerprint checked against this
            /// declaration, so a Swift side built from another revision fails here, naming the member.
            #[inline]
            pub fn try_get() -> rexc::Result<rexc::Bound<#name>> {
                static MODULE: std::sync::OnceLock<rexc::Result<#name>> = std::sync::OnceLock::new();
                MODULE
                    .get_or_init(|| {
                        let module = unsafe { rexc::apple::Module::bind(#symbol(), Self::NAME)? };
                        #(#checks)*
                        Ok(#name { inner: #inner { #(#binds)* module } })
                    })
                    .as_ref()
                    .map(rexc::Bound::from)
                    .map_err(Clone::clone)
            }

            /// The bound Swift module, for the runtime's generic calls.
            pub fn raw(&self) -> &rexc::apple::Module {
                &self.inner.module
            }
        }
    }
}

// MARK: - Mocks

fn mock_binding(
    decl: &ModuleDecl,
    vis: &syn::Visibility,
    members: &[&Member],
    platform: Platform,
    cfg: &TokenStream,
) -> TokenStream {
    let name = ident(&decl.name);
    let inner = format_ident!("{}Inner", decl.name);
    let mock = format_ident!("{}Mock", decl.name);
    let mut methods = Vec::new();
    let mut fields = Vec::new();
    let mut listeners = Vec::new();
    let mut scoped = Vec::new();
    let mut emitters = Vec::new();
    let language = match platform {
        Platform::Android => "Kotlin",
        Platform::Apple => "Swift",
        Platform::Web => "Web",
    };
    for member in members {
        let js = &member.js_name;
        let method = method_name(member);
        let not_mocked = quote! { rexc::mock::not_mocked(#name::NAME, #js) };
        let doc = doc(member.doc.as_deref());
        match member.kind {
            MemberKind::Function => {
                let parameters = parameters(member);
                let result = result(member);
                if member.is_async {
                    methods.push(quote! {
                        #doc
                        fn #method(&self, #(#parameters),*) -> rexc::AsyncCall<#result> {
                            rexc::AsyncCall::ready(Err(#not_mocked))
                        }
                    });
                } else {
                    methods.push(quote! {
                        #doc
                        fn #method(&self, #(#parameters),*) -> rexc::Result<#result> {
                            Err(#not_mocked)
                        }
                    });
                }
            }
            MemberKind::Property { settable } => {
                let result = result(member);
                methods.push(quote! {
                    #doc
                    fn #method(&self) -> rexc::Result<#result> {
                        Err(#not_mocked)
                    }
                });
                if settable {
                    let set = format_ident!("set_{}", member.name.trim_start_matches("r#"));
                    let value = borrowed(member.returns_syntax.as_ref().expect("a property has a type"));
                    methods.push(quote! {
                        fn #set(&self, value: #value) -> rexc::Result<()> {
                            Err(#not_mocked)
                        }
                    });
                }
            }
            MemberKind::Event { .. } => {
                let field = field(member, "event");
                let payload = payload(member);
                let emit = format_ident!("emit_{}", member.name.trim_start_matches("r#"));
                let text =
                    format!(" Sends `{js}` to its Rust listeners on this thread, as the {language} module would.");
                fields.push(quote! { #field: rexc::mock::Listeners<#payload>, });
                listeners.push(quote! { #field: rexc::mock::Listeners::new(), });
                scoped.push(quote! { &module.inner.#field });
                emitters.push(if member.parameters.is_empty() {
                    quote! {
                        #[doc = #text]
                        pub fn #emit(&self) {
                            self.inner.#field.emit(());
                            #[cfg(target_arch = "wasm32")]
                            rexc::web::emit::<()>(Self::NAME, #js, ());
                        }
                    }
                } else {
                    quote! {
                        #[doc = #text]
                        pub fn #emit(&self, payload: #payload) {
                            #[cfg(target_arch = "wasm32")]
                            {
                                self.inner.#field.emit(payload.clone());
                                rexc::web::emit(Self::NAME, #js, payload);
                            }
                            #[cfg(not(target_arch = "wasm32"))]
                            self.inner.#field.emit(payload);
                        }
                    }
                });
            }
            MemberKind::Installed => {
                let install = format_ident!("install_{}", member.name.trim_start_matches("r#"));
                let wire_name = member.wire_name();
                let borrowed_params: Vec<TokenStream> = member
                    .parameters
                    .iter()
                    .map(|p| {
                        let name = ident(&p.name);
                        let ty = &p.syntax;
                        quote! { #name: &#ty }
                    })
                    .collect();
                let not_mocked = quote! { rexc::mock::not_mocked(#name::NAME, #wire_name) };
                methods.push(quote! {
                    #doc
                    fn #install(&self, #(#borrowed_params),*) -> rexc::Result<()> {
                        Err(#not_mocked)
                    }
                });
            }
        }
    }
    let mock_doc = format!(
        " `{}` as a test implements it (`{}::mock`): a member it leaves out fails with `ERR_REXC_NOT_MOCKED`.",
        decl.name, decl.name
    );
    quote! {
        #cfg
        #[doc = #mock_doc]
        #[allow(unused_variables)]
        #[allow(clippy::type_complexity)]
        #vis trait #mock: Send + Sync + 'static {
            #(#methods)*
        }

        #cfg
        #[doc(hidden)]
        struct #inner {
            mock: rexc::mock::Slot<dyn #mock>,
            #(#fields)*
        }

        #cfg
        impl #name {
            /// The module, which answers with the mock a test installed (`mock`).
            #[inline]
            pub fn try_get() -> rexc::Result<rexc::Bound<#name>> {
                static MODULE: rexc::mock::Instance<#name> = rexc::mock::Instance::new();
                Ok(MODULE.get(|| #name { inner: #inner { mock: rexc::mock::Slot::new(), #(#listeners)* } }))
            }

            /// Makes `mock` answer every call until the returned guard drops, which puts back the mock before and
            /// removes the listeners subscribed since. Keep it for the whole test: `let _mock = Module::mock(...);`.
            /// Tests that install mocks run one at a time ([`rexc::mock::Mocked`]).
            pub fn mock(mock: impl #mock) -> rexc::mock::Mocked {
                let module = Self::get();
                rexc::mock::Mocked::install(&module.inner.mock, std::sync::Arc::new(mock), &[#(#scoped),*])
            }

            #(#emitters)*
        }
    }
}

// MARK: - Methods

fn method(member: &Member, gate: &Gate) -> TokenStream {
    let doc = doc(member.doc.as_deref());
    let method = method_name(member);
    let js = &member.js_name;
    let parameters = parameters(member);
    let arguments = arguments(member);
    let result = result(member);
    match member.kind {
        MemberKind::Function if member.main_actor && !member.is_async => {
            let now = format_ident!("{}_now", member.name.trim_start_matches("r#"));
            let mock_now = quote! {
                let mock = self.inner.mock.get(Self::NAME, #js)?;
                return mock.#method(#(#arguments),*);
            };
            let now_body = match gate.platform {
                Platform::Android => gate.both(android_call(member, &quote! { f }), mock_now),
                Platform::Apple => gate.both(apple_call(member, false), mock_now),
                Platform::Web => gate.both(web_call(member, "f"), mock_now),
            };
            let later_native = match gate.platform {
                Platform::Android => quote! { return rexc::AsyncCall::ready(self.#now(#(#arguments),*)); },
                Platform::Apple => apple_call(member, true),
                Platform::Web => quote! {
                    return rexc::AsyncCall::failed(rexc::Error::new(
                        "ERR_REXC_UNSUPPORTED_PLATFORM",
                        "main-actor platform members are not supported on web",
                    ));
                },
            };
            let later_body =
                gate.both(later_native, quote! { return rexc::AsyncCall::ready(self.#now(#(#arguments),*)); });
            let note = format!(
                " `{js}` is isolated to the main actor on Apple platforms: this runs it on the main queue and resolves \
                 when it has run, so it completes only while the main thread's run loop runs."
            );
            let now_doc = format!(
                " `{js}` in place, on this thread: on Apple platforms only on the main thread, else \
                 `ERR_REXC_NOT_MAIN_THREAD`."
            );
            quote! {
                #doc
                #[doc = ""]
                #[doc = #note]
                pub fn #method(&self, #(#parameters),*) -> rexc::AsyncCall<#result> {
                    #later_body
                }

                #[doc = #now_doc]
                #[inline]
                pub fn #now(&self, #(#parameters),*) -> rexc::Result<#result> {
                    #now_body
                }
            }
        }
        MemberKind::Function => {
            let mock = if member.is_async {
                quote! {
                    return match self.inner.mock.get(Self::NAME, #js) {
                        Ok(mock) => mock.#method(#(#arguments),*),
                        Err(error) => rexc::AsyncCall::ready(Err(error)),
                    };
                }
            } else {
                quote! {
                    let mock = self.inner.mock.get(Self::NAME, #js)?;
                    return mock.#method(#(#arguments),*);
                }
            };
            let native = match gate.platform {
                Platform::Android => android_call(member, &quote! { f }),
                Platform::Apple => apple_call(member, false),
                Platform::Web => web_call(member, "f"),
            };
            let body = gate.both(native, mock);
            let returns = if member.is_async {
                quote! { rexc::AsyncCall<#result> }
            } else {
                quote! { rexc::Result<#result> }
            };
            quote! {
                #doc
                #[inline]
                pub fn #method(&self, #(#parameters),*) -> #returns {
                    #body
                }
            }
        }
        MemberKind::Property { settable } => {
            let mock = quote! { return self.inner.mock.get(Self::NAME, #js)?.#method(); };
            let native = match gate.platform {
                Platform::Android => android_getter(member),
                Platform::Apple => apple_getter(member),
                Platform::Web => web_getter(member),
            };
            let body = gate.both(native, mock);
            let setter = settable.then(|| {
                let set = format_ident!("set_{}", member.name.trim_start_matches("r#"));
                let value = borrowed(member.returns_syntax.as_ref().expect("a property has a type"));
                let mock = quote! { return self.inner.mock.get(Self::NAME, #js)?.#set(value); };
                let native = match gate.platform {
                    Platform::Android => android_setter(member),
                    Platform::Apple => apple_setter(member),
                    Platform::Web => web_setter(member),
                };
                let body = gate.both(native, mock);
                let set_doc = format!(" Sets `{js}`.");
                quote! {
                    #[doc = #set_doc]
                    #[inline]
                    pub fn #set(&self, value: #value) -> rexc::Result<()> {
                        #body
                    }
                }
            });
            quote! {
                #doc
                #[inline]
                pub fn #method(&self) -> rexc::Result<#result> {
                    #body
                }

                #setter
            }
        }
        MemberKind::Event { .. } => {
            let on = format_ident!("on_{}", member.name.trim_start_matches("r#"));
            let payload = payload(member);
            let field = field(member, "event");
            let text = text(member, false);
            let native = match gate.platform {
                Platform::Android => quote! {
                    let fingerprint = format!("{:016x}", rexc::wire::fingerprint(&#text));
                    return self.inner.module.subscribe::<#payload, F>(#js, &fingerprint, handler);
                },
                Platform::Apple => quote! {
                    return Ok(self.inner.module.subscribe::<#payload, F>(#js, handler));
                },
                Platform::Web => quote! {
                    return self.inner.module.subscribe::<#payload, F>(#js, handler);
                },
            };
            let mock = quote! { return Ok(self.inner.#field.subscribe(handler)); };
            let body = gate.both(native, mock);
            let on_doc = format!(
                " Event `{js}`: the handler runs on the thread that sends it, with the payload or the error of decoding \
                 it. Dropping the subscription removes the handler; no call starts after that."
            );
            quote! {
                #doc
                #[doc = ""]
                #[doc = #on_doc]
                pub fn #on<F: Fn(rexc::Result<#payload>) + Send + Sync + 'static>(
                    &self,
                    handler: F,
                ) -> rexc::Result<rexc::Subscription> {
                    #body
                }
            }
        }
        MemberKind::Installed => {
            let install = format_ident!("install_{}", member.name.trim_start_matches("r#"));
            let wire_name = member.wire_name();
            let field = field(member, "install");
            let native = match gate.platform {
                Platform::Android => quote! {
                    rexc::android::Call::new(&self.inner.#field) #(.closure(&#arguments))* .invoke()?.unit();
                    #(#arguments.detach();)*
                    return Ok(());
                },
                Platform::Apple => quote! {
                    rexc::Writer::with_tls_scratch(|arguments| {
                        arguments.lend_handles();
                        #(rexc::Encode::encode(&#arguments, arguments);)*
                        self.inner.module.call::<()>(self.inner.#field, arguments)
                    })?;
                    #(#arguments.detach();)*
                    return Ok(());
                },
                Platform::Web => quote! {
                    #(let _ = #arguments;)*
                    return Err(rexc::Error::new(
                        "ERR_REXC_UNSUPPORTED_PLATFORM",
                        "installed closures are not supported on web",
                    ));
                },
            };
            let mock = quote! {
                let mock = self.inner.mock.get(Self::NAME, #wire_name)?;
                mock.#install(#(&#arguments),*)?;
                #(#arguments.detach();)*
                return Ok(());
            };
            let body = gate.both(native, mock);
            let install_doc = format!(
                " Installs the closures of `{js}` into the platform Spec and keeps them alive without calling `detach()`."
            );
            quote! {
                #doc
                #[doc = ""]
                #[doc = #install_doc]
                pub fn #install(&self, #(#parameters),*) -> rexc::Result<()> {
                    #body
                }
            }
        }
    }
}

// MARK: - Android calls

/// One argument added to an Android call, by its shape code.
fn android_argument(name: &TokenStream, ty: &TypeRef) -> TokenStream {
    let code = transport::argument(ty);
    let width = |native: &str| matches!(ty, TypeRef::Scalar(s) if *s != native);
    match code {
        'Z' => quote! { .bool(#name) },
        'I' if width("i32") => quote! { .int(#name as i32) },
        'I' => quote! { .int(#name) },
        'J' if width("i64") => quote! { .long(#name as i64) },
        'J' => quote! { .long(#name) },
        'F' => quote! { .float(#name) },
        'D' => quote! { .double(#name) },
        'f' => quote! { .closure(#name) },
        'S' if matches!(ty, TypeRef::Optional(_)) => quote! { .opt_string(#name) },
        'S' => quote! { .string(#name) },
        'B' if matches!(ty, TypeRef::Optional(_)) => quote! { .opt_bytes(#name) },
        'B' => quote! { .bytes(#name) },
        'N' | 'G' | 'R' | 'U' | 'O' => quote! { .array(#name) },
        'X' => quote! { .buffer(#name) },
        'P' => quote! { .shared_ref(#name) },
        _ => quote! { .arg(&#name) },
    }
}

/// The statement that returns a synchronous Android call's result, by the result's shape code.
fn android_result(call: TokenStream, ty: &TypeRef) -> TokenStream {
    let cast = |native: &str| match ty {
        TypeRef::Scalar(s) if *s != native => {
            let target = format_ident!("{s}");
            Some(quote! { as #target })
        }
        _ => None,
    };
    match transport::result(ty) {
        'V' => quote! { return #call.invoke().map(|outcome| outcome.unit()); },
        'Z' => quote! { return #call.invoke().map(|outcome| outcome.bool()); },
        'I' => {
            let cast = cast("i32");
            quote! { return #call.invoke().map(|outcome| outcome.int() #cast); }
        }
        'J' => {
            let cast = cast("i64");
            quote! { return #call.invoke().map(|outcome| outcome.long() #cast); }
        }
        'F' => quote! { return #call.invoke().map(|outcome| outcome.float()); },
        'D' => quote! { return #call.invoke().map(|outcome| outcome.double()); },
        'S' if matches!(ty, TypeRef::Optional(_)) => quote! { return #call.invoke()?.opt_string(); },
        'S' => quote! { return #call.invoke()?.string(); },
        'B' if matches!(ty, TypeRef::Optional(_)) => quote! { return #call.invoke()?.opt_byte_array(); },
        'B' => quote! { return #call.invoke()?.byte_array(); },
        'X' => quote! { return #call.invoke()?.buffer(); },
        'P' if matches!(ty, TypeRef::Optional(_)) => {
            quote! { return #call.invoke().map(|outcome| outcome.opt_shared_ref()); }
        }
        'P' => quote! { return #call.invoke()?.shared_ref(); },
        _ => quote! { return #call.invoke()?.decode(); },
    }
}

fn android_call(member: &Member, prefix: &TokenStream) -> TokenStream {
    let field = field(member, &prefix.to_string());
    let arguments = member.parameters.iter().map(|p| {
        let name = ident(&p.name);
        android_argument(&quote! { #name }, &p.ty)
    });
    let call = quote! { rexc::android::Call::new(&self.inner.#field) #(#arguments)* };
    if member.is_async {
        let result = result(member);
        quote! { return #call.start::<#result>(); }
    } else {
        android_result(call, &member.returns)
    }
}

fn android_getter(member: &Member) -> TokenStream {
    let field = field(member, "get");
    android_result(quote! { rexc::android::Call::new(&self.inner.#field) }, &member.returns)
}

fn android_setter(member: &Member) -> TokenStream {
    let field = field(member, "set");
    let argument = android_argument(&quote! { value }, &member.returns);
    quote! { return rexc::android::Call::new(&self.inner.#field) #argument .invoke().map(|outcome| outcome.unit()); }
}

// MARK: - Apple calls

/// The statements that encode arguments into `arguments`: each value in Expo's binary format, and each platform object
/// lent, since the call borrows it. So are the buffers and closures inside the values; with `keep`, for a call that runs
/// later, `arguments` keeps a reference to each.
fn apple_arguments<'a>(values: impl Iterator<Item = (TokenStream, &'a TypeRef)>, keep: bool) -> TokenStream {
    let handles = if keep {
        quote! { keep_handles }
    } else {
        quote! { lend_handles }
    };
    let statements = values.map(|(name, ty)| {
        if is_shared_ref(ty).is_some() {
            quote! { rexc::apple::lend(#name, arguments); }
        } else {
            quote! { rexc::Encode::encode(&#name, arguments); }
        }
    });
    quote! {
        arguments.#handles();
        #(#statements)*
    }
}

fn c_type(ty: &TypeRef) -> TokenStream {
    match ty {
        TypeRef::Scalar(s) => {
            let s = format_ident!("{s}");
            quote! { #s }
        }
        TypeRef::Date => quote! { f64 },
        TypeRef::Buffer => quote! { u64 },
        TypeRef::SharedRef => quote! { *mut std::ffi::c_void },
        TypeRef::Optional(inner) if matches!(inner.as_ref(), TypeRef::SharedRef) => quote! { *mut std::ffi::c_void },
        _ => quote! { () },
    }
}

fn direct_arg_expr(name: &TokenStream, ty: &TypeRef) -> TokenStream {
    match ty {
        TypeRef::Scalar(_) => quote! { #name },
        TypeRef::Date => quote! { #name.0 },
        TypeRef::Buffer => quote! { #name.lend_raw() },
        TypeRef::SharedRef => quote! { rexc::apple::SharedRefArg::raw_object(#name) },
        TypeRef::Optional(inner) if matches!(inner.as_ref(), TypeRef::SharedRef) => {
            quote! { rexc::apple::SharedRefArg::raw_object(#name) }
        }
        _ => quote! { #name },
    }
}

fn direct_result_expr(result: &TypeRef) -> TokenStream {
    match result {
        TypeRef::Date => quote! { rexc::apple::Module::direct(value, error).map(rexc::Date) },
        TypeRef::Buffer => quote! { rexc::apple::Module::direct(value, error).and_then(rexc::RexcBuffer::adopt_raw) },
        TypeRef::SharedRef => {
            quote! { rexc::apple::Module::direct(value, error).and_then(|raw| unsafe { rexc::SharedRef::from_retained(raw) }) }
        }
        TypeRef::Optional(inner) if matches!(inner.as_ref(), TypeRef::SharedRef) => quote! {
            rexc::apple::Module::direct(value, error).and_then(|raw| {
                if raw.is_null() {
                    Ok(None)
                } else {
                    unsafe { rexc::SharedRef::from_retained(raw) }.map(Some)
                }
            })
        },
        _ => quote! { rexc::apple::Module::direct(value, error) },
    }
}

/// A direct call: the thunk with C values and the error out-parameter.
fn apple_direct(field: &Ident, values: &[(TokenStream, &TypeRef)], result: &TypeRef) -> TokenStream {
    let c_parameters = values.iter().map(|(_, t)| c_type(t));
    let args = values.iter().map(|(n, t)| direct_arg_expr(n, t));
    let c_result = c_type(result);
    let convert_result = direct_result_expr(result);
    quote! {
        let thunk: extern "C" fn(*const std::ffi::c_void, #(#c_parameters,)* *mut rexc::apple::RexcBuf) -> #c_result =
            unsafe { std::mem::transmute(self.inner.#field.get()) };
        let mut error = rexc::apple::RexcBuf::empty();
        let value = thunk(self.inner.module.instance(), #(#args,)* &mut error);
        return #convert_result;
    }
}

/// Async form of a sync `@MainActor` direct-ABI member: dispatches the direct thunk onto `_dispatch_main_q` without
/// encoding or decoding a buffer.
fn apple_direct_on_main(field: &Ident, values: &[(TokenStream, &TypeRef)], result: &TypeRef) -> TokenStream {
    let c_parameters = values.iter().map(|(_, t)| c_type(t));
    let c_result = c_type(result);
    let convert_result = direct_result_expr(result);
    let mut prepares = Vec::new();
    let mut call_args = Vec::new();
    let mut drops = Vec::new();
    for (index, (name, ty)) in values.iter().enumerate() {
        let raw = format_ident!("_rexc_arg_{index}");
        match ty {
            TypeRef::SharedRef => {
                let kept = format_ident!("_rexc_kept_{index}");
                prepares.push(quote! {
                    let #kept = rexc::apple::SharedRefArg::kept(#name);
                    let #raw = rexc::apple::SharedRefArg::raw_object(#name) as usize;
                });
                call_args.push(quote! { #raw as *mut std::ffi::c_void });
                drops.push(quote! { drop(#kept); });
            }
            TypeRef::Optional(inner) if matches!(inner.as_ref(), TypeRef::SharedRef) => {
                let kept = format_ident!("_rexc_kept_{index}");
                prepares.push(quote! {
                    let #kept = rexc::apple::SharedRefArg::kept(#name);
                    let #raw = rexc::apple::SharedRefArg::raw_object(#name) as usize;
                });
                call_args.push(quote! { #raw as *mut std::ffi::c_void });
                drops.push(quote! { drop(#kept); });
            }
            TypeRef::Buffer => {
                let kept = format_ident!("_rexc_kept_{index}");
                prepares.push(quote! { let #kept = #name.clone(); });
                call_args.push(quote! { #kept.lend_raw() });
                drops.push(quote! { drop(#kept); });
            }
            _ => {
                let expr = direct_arg_expr(name, ty);
                prepares.push(quote! { let #raw = #expr; });
                call_args.push(quote! { #raw });
            }
        }
    }
    quote! {
        let thunk: extern "C" fn(*const std::ffi::c_void, #(#c_parameters,)* *mut rexc::apple::RexcBuf) -> #c_result =
            unsafe { std::mem::transmute(self.inner.#field.get()) };
        #(#prepares)*
        return self.inner.module.run_on_main_direct(move |instance| {
            let mut error = rexc::apple::RexcBuf::empty();
            let value = thunk(instance, #(#call_args,)* &mut error);
            #(#drops)*
            #convert_result
        });
    }
}

/// The Apple body of a function: direct, buffer or async; `on_main` for the main-queue form of a sync main-actor one.
fn apple_call(member: &Member, on_main: bool) -> TokenStream {
    let field = field(member, "f");
    let values: Vec<(TokenStream, &TypeRef)> = member
        .parameters
        .iter()
        .map(|p| {
            let name = ident(&p.name);
            (quote! { #name }, &p.ty)
        })
        .collect();
    let types: Vec<&TypeRef> = member.parameters.iter().map(|p| &p.ty).collect();
    if is_direct(&types, &member.returns, member) {
        if on_main {
            return apple_direct_on_main(&field, &values, &member.returns);
        }
        return apple_direct(&field, &values, &member.returns);
    }
    let encode = apple_arguments(values.iter().cloned(), on_main);
    let shared = is_shared_ref(&member.returns);
    if on_main {
        let kept = member.parameters.iter().filter(|p| is_shared_ref(&p.ty).is_some()).map(|p| {
            let name = ident(&p.name);
            quote! { rexc::apple::SharedRefArg::kept(#name) }
        });
        let call = match shared {
            None => quote! { call_on_main_keeping },
            Some(false) => quote! { call_on_main_shared_ref },
            Some(true) => quote! { call_on_main_opt_shared_ref },
        };
        return quote! {
            return rexc::Writer::with_tls_scratch(|arguments| {
                #encode
                self.inner.module.#call(self.inner.#field, arguments, vec![#(#kept),*])
            });
        };
    }
    let call = match (shared, member.is_async) {
        (None, false) => quote! { call },
        (None, true) => quote! { call_async },
        (Some(false), false) => quote! { call_shared_ref },
        (Some(true), false) => quote! { call_opt_shared_ref },
        (Some(false), true) => quote! { call_async_shared_ref },
        (Some(true), true) => quote! { call_async_opt_shared_ref },
    };
    quote! {
        return rexc::Writer::with_tls_scratch(|arguments| {
            #encode
            self.inner.module.#call(self.inner.#field, arguments)
        });
    }
}

fn apple_getter(member: &Member) -> TokenStream {
    let field = field(member, "get");
    if is_direct(&[], &member.returns, member) {
        return apple_direct(&field, &[], &member.returns);
    }
    let call = match is_shared_ref(&member.returns) {
        None => quote! { call },
        Some(false) => quote! { call_shared_ref },
        Some(true) => quote! { call_opt_shared_ref },
    };
    quote! { return self.inner.module.#call(self.inner.#field, &rexc::Writer::new()); }
}

fn apple_setter(member: &Member) -> TokenStream {
    let field = field(member, "set");
    let values = [(quote! { value }, &member.returns)];
    if is_direct(&[&member.returns], &TypeRef::Unit, member) {
        return apple_direct(&field, &values, &TypeRef::Unit);
    }
    let encode = apple_arguments(values.iter().cloned(), false);
    quote! {
        return rexc::Writer::with_tls_scratch(|arguments| {
            #encode
            self.inner.module.call::<()>(self.inner.#field, arguments)
        });
    }
}

// MARK: - Events

/// `<Module>Events`, one method per event that does nothing until implemented, and `subscribe_all`.
fn events_trait(decl: &ModuleDecl, vis: &syn::Visibility, members: &[&Member], cfg: &TokenStream) -> TokenStream {
    let events: Vec<&&Member> = members.iter().filter(|m| matches!(m.kind, MemberKind::Event { .. })).collect();
    if events.is_empty() {
        return TokenStream::new();
    }
    let name = ident(&decl.name);
    let trait_name = format_ident!("{}Events", decl.name);
    let failed =
        if events.iter().any(|e| e.name == "failed") { format_ident!("event_failed") } else { format_ident!("failed") };
    let mut methods = Vec::new();
    let mut subscriptions = Vec::new();
    for event in &events {
        let method = method_name(event);
        let on = format_ident!("on_{}", event.name.trim_start_matches("r#"));
        let js = &event.js_name;
        let doc = format!(" Event `{js}`.");
        if event.parameters.is_empty() {
            methods.push(quote! { #[doc = #doc] fn #method(&self) {} });
            subscriptions.push(quote! {
                {
                    let events = events.clone();
                    self.#on(move |payload| match payload {
                        Ok(()) => events.#method(),
                        Err(error) => events.#failed(#js, error),
                    })?
                }
            });
        } else {
            let payload = payload(event);
            methods.push(quote! { #[doc = #doc] fn #method(&self, payload: #payload) { let _ = payload; } });
            subscriptions.push(quote! {
                {
                    let events = events.clone();
                    self.#on(move |payload| match payload {
                        Ok(payload) => events.#method(payload),
                        Err(error) => events.#failed(#js, error),
                    })?
                }
            });
        }
    }
    let doc = format!(
        " Every event of [`{}`], one method each, which does nothing until implemented. Subscribe an implementation to \
         all of them with `subscribe_all`: each method runs on the thread that sends its event.",
        decl.name
    );
    quote! {
        #cfg
        #[doc = #doc]
        #vis trait #trait_name: Send + Sync + 'static {
            #(#methods)*
            /// An event whose payload failed to decode, named by its JavaScript name.
            fn #failed(&self, event: &'static str, error: rexc::Error) {
                let _ = (event, error);
            }
        }

        #cfg
        impl #name {
            /// Subscribes `events` to every event of the module. Dropping the one subscription it returns removes
            /// them all.
            pub fn subscribe_all(&self, events: impl #trait_name) -> rexc::Result<rexc::Subscription> {
                let events = std::sync::Arc::new(events);
                let subscriptions = vec![#(#subscriptions),*];
                Ok(rexc::Subscription::from_fn(move || drop(subscriptions)))
            }
        }
    }
}
