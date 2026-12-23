use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{ItemTrait, TraitItem, Type};

pub fn listener(item: &ItemTrait, decl: &rexc_decl::ListenerDecl) -> TokenStream {
    let name = &item.ident;
    let label = &decl.name;
    let hash = rexc_decl::rust_module::rust_listener_fingerprint(decl);
    let deps = super::dependencies::functions(&decl.functions);
    let names = decl.functions.iter().map(|f| &f.js_name);
    let methods = item.items.iter().zip(&decl.functions).enumerate().map(|(i, (method, f))| {
        let TraitItem::Fn(method) = method else { unreachable!() };
        let id = &method.sig.ident;
        let i = i as u32;
        let mut parameters = Vec::new();
        let mut captures = Vec::new();
        let mut values = Vec::new();
        for (index, p) in f.parameters.iter().enumerate() {
            let arg = format_ident!("arg_{index}");
            let ty = &p.rust_ty;
            parameters.push(quote!(#arg:#ty));
            if matches!(ty, Type::Reference(_)) {
                captures.push(quote!(let #arg=::rexc::js::Snapshot::snapshot(#arg);));
            } else if let Type::Path(t) = ty {
                if t.path.segments.last().unwrap().ident == "Option" && matches!(p.ty, rexc_decl::TypeRef::Optional(_)) {
                    if let syn::PathArguments::AngleBracketed(args) = &t.path.segments.last().unwrap().arguments {
                        if matches!(args.args.first(), Some(syn::GenericArgument::Type(Type::Reference(_)))) {
                            captures.push(quote!(let #arg=#arg.map(::rexc::js::Snapshot::snapshot);));
                        }
                    }
                }
            }
            values.push(quote!(::rexc::js::ToJs::to_js(#arg,call)?));
        }
        quote!(fn #id(&self,#(#parameters),*){
          #(#captures)*
          self.0.send(#i,move |call|call.notify([#(#values),*]));
        })
    });
    let web = web_listener(item, decl);
    quote! {
    #web
    impl ::rexc::js::Visit for dyn #name{
      fn visit(deps:&mut ::rexc::js::Dependencies){deps.add(#label,#hash);#deps}
    }
    impl ::rexc::js::FromJs for ::std::boxed::Box<dyn #name>{
      fn from_js(value: ::rexc::js::Value<'_>)->::rexc::Result<Self>{
        struct Adapter(::rexc::js::Listener);
        impl #name for Adapter{#(#methods)*}
        Ok(::std::boxed::Box::new(Adapter(::rexc::js::Listener::hold(value,#label,&[#(#names),*])?)))
      }
    }
    }
}

/// On the web TypeScript passes the listener as a retained dispatch function (`[method, args]`), and the adapter's
/// calls reach it after the current JavaScript task, as a native host delivers them.
fn web_listener(item: &ItemTrait, decl: &rexc_decl::ListenerDecl) -> TokenStream {
    let name = &item.ident;
    let label = &decl.name;
    let methods = item.items.iter().zip(&decl.functions).map(|(method, f)| {
        let TraitItem::Fn(method) = method else { unreachable!() };
        let id = &method.sig.ident;
        let js_name = &f.js_name;
        let mut parameters = Vec::new();
        let mut values = Vec::new();
        for (index, p) in f.parameters.iter().enumerate() {
            let arg = format_ident!("arg_{index}");
            let ty = &p.rust_ty;
            parameters.push(quote!(#arg:#ty));
            values.push(if matches!(ty, Type::Reference(_)) {
                quote!(::rexc::web::ListenerArg::listener_arg(#arg)?)
            } else if optional_reference(ty) {
                quote!(match #arg {
                    ::std::option::Option::Some(value) => ::rexc::web::ListenerArg::listener_arg(value)?,
                    ::std::option::Option::None => ::rexc::web::js_wire::JsValue::NULL,
                })
            } else {
                quote!(::rexc::web::ListenerArg::listener_arg(&#arg)?)
            });
        }
        quote!(fn #id(&self,#(#parameters),*){
          let args = (|| -> ::rexc::Result<::std::vec::Vec<::rexc::web::js_wire::JsValue>> {
            ::std::result::Result::Ok(::std::vec![#(#values),*])
          })();
          self.0.send(#js_name, args);
        })
    });
    quote! {
    #[cfg(target_arch = "wasm32")]
    impl ::rexc::web::JsArg for ::std::boxed::Box<dyn #name>{
      fn from_js(value:&::rexc::web::js_wire::JsValue)->::rexc::Result<Self>{
        struct WebAdapter(::rexc::web::WebListener);
        impl #name for WebAdapter{#(#methods)*}
        ::std::result::Result::Ok(::std::boxed::Box::new(WebAdapter(::rexc::web::WebListener::hold(value,#label)?)))
      }
      fn to_js_value(&self)->::rexc::web::js_wire::JsValue{
        // Rust never hands a listener back to TypeScript.
        ::rexc::web::js_wire::JsValue::UNDEFINED
      }
    }
    }
}

fn optional_reference(ty: &Type) -> bool {
    let Type::Path(t) = ty else { return false };
    let last = t.path.segments.last().unwrap();
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else { return false };
    last.ident == "Option" && matches!(args.args.first(), Some(syn::GenericArgument::Type(Type::Reference(_))))
}
