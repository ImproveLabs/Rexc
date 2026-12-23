//! `REXC_WEB`: JavaScript dispatch for pure-Rust modules on wasm.

use super::argument::argument;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use rexc_decl::{RustFunction, RustModuleDecl};
use syn::{ImplItem, ItemImpl, Visibility};

pub fn web_buffer(item: &ItemImpl, decl: &RustModuleDecl, object: bool) -> TokenStream {
    let ty = &decl.self_ty;
    let name = &decl.js_name;
    let methods = item.items.iter().filter_map(|i| match i {
        ImplItem::Fn(f) if matches!(f.vis, Visibility::Public(_)) => Some(&f.sig.ident),
        _ => None,
    });
    let members: Vec<TokenStream> = decl
        .functions
        .iter()
        .zip(methods)
        .map(|(function, method)| buffer_member(ty, function, method, object))
        .collect();
    quote! {
        #[cfg(target_arch = "wasm32")]
        impl #ty {
            pub const REXC_WEB: ::rexc::web::BufferModule = ::rexc::web::BufferModule::new(
                #name,
                &[#(#members),*],
            );
        }
    }
}

fn buffer_member(ty: &syn::Type, function: &RustFunction, method: &syn::Ident, object: bool) -> TokenStream {
    let js_name = &function.js_name;
    let mut args = Vec::new();
    let mut js_decodes = Vec::new();
    if object {
        js_decodes.push(quote! {
            let handle = <u32 as ::rexc::web::JsArg>::from_js(&arr.get(0))?;
            let receiver = ::rexc::web::objects::unwrap_arc::<#ty>(handle)?;
        });
    }
    for (index, p) in function.parameters.iter().enumerate() {
        let local = format_ident!("arg_{index}");
        let (owned, value) = argument(&p.rust_ty, &local);
        args.push(value);
        let slot = if object { index as u32 + 1 } else { index as u32 };
        js_decodes.push(quote! {
            let #local: #owned = <#owned as ::rexc::web::JsArg>::from_export(&arr.get(#slot))?;
        });
    }
    let invoke = if object { quote!(receiver.#method(#(#args),*)) } else { quote!(<#ty>::#method(#(#args),*)) };
    let value = |call: TokenStream| match &function.error {
        Some(error) => quote! { #call.map_err(<#error as ::rexc::ErrorCodes>::into_error)? },
        None => call,
    };
    let js_decode = quote! {
        let arr = ::rexc::web::js_wire::Array::from(&args);
        #(#js_decodes)*
    };
    if function.is_async {
        let result = value(quote!(#invoke.await));
        return quote! {
            ::rexc::web::BufferMember {
                name: #js_name,
                invoke_js: |_| Err(::rexc::Error::new("ERR_REXC_WEB_ASYNC_REQUIRED", #js_name)),
                invoke_js_async: Some(|args| ::std::boxed::Box::pin(async move {
                    #js_decode
                    ::rexc::web::js_wire::ExportResult::into_result(#result)
                })),
            }
        };
    }
    let result = value(invoke);
    quote! {
        {
            ::rexc::web::BufferMember {
                name: #js_name,
                invoke_js: |args| {
                    #js_decode
                    ::rexc::web::js_wire::ExportResult::into_result(#result)
                },
                invoke_js_async: None,
            }
        }
    }
}
