use super::argument::argument;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use rexc_decl::RustModuleDecl;
use syn::{ImplItem, ItemImpl, Visibility};

fn ffi_scalar_name(ty: &syn::Type) -> Option<&'static str> {
    match ty {
        syn::Type::Path(p) if p.qself.is_none() && p.path.segments.len() == 1 => {
            match p.path.segments[0].ident.to_string().as_str() {
                "bool" => Some("bool"),
                "i8" => Some("i8"),
                "i16" => Some("i16"),
                "i32" => Some("i32"),
                "i64" => Some("i64"),
                "u8" => Some("u8"),
                "u16" => Some("u16"),
                "u32" => Some("u32"),
                "u64" => Some("u64"),
                "f32" => Some("f32"),
                "f64" => Some("f64"),
                _ => None,
            }
        }
        syn::Type::Tuple(t) if t.elems.is_empty() => Some("void"),
        _ => None,
    }
}

pub fn descriptor(item: &ItemImpl, decl: &RustModuleDecl, object: bool) -> TokenStream {
    let ty = &decl.self_ty;
    let name = &decl.js_name;
    let fingerprint = rexc_decl::rust_module::rust_module_fingerprint(decl);
    let deps = super::dependencies::functions(&decl.functions);
    // Keep raw identifiers as written in the original impl.
    let methods: Vec<_> = item
        .items
        .iter()
        .filter_map(|i| match i {
            ImplItem::Fn(f) if matches!(f.vis, Visibility::Public(_)) => Some(&f.sig.ident),
            _ => None,
        })
        .collect();
    let mut direct_defs = Vec::new();
    let mut direct_regs = Vec::new();
    let members: Vec<_> = decl.functions.iter().zip(methods.iter()).enumerate().map(|(fidx, (function, method))| {
        let js_name = &function.js_name;
        let arity = function.parameters.len() as u32;
        if !object && !function.is_async && !function.is_getter && function.error.is_none() {
            let arg_scalars: Option<Vec<&'static str>> =
                function.parameters.iter().map(|p| ffi_scalar_name(&p.rust_ty)).collect();
            let ret_scalar = match &function.return_ty {
                None => Some("void"),
                Some(rt) => ffi_scalar_name(rt),
            };
            if let (Some(arg_names), Some(ret_name)) = (arg_scalars, ret_scalar) {
                let fn_ident = format_ident!("__rexc_direct_{fidx}");
                let param_idents: Vec<_> = (0..function.parameters.len()).map(|i| format_ident!("p_{i}")).collect();
                let param_tys: Vec<_> = function.parameters.iter().map(|p| &p.rust_ty).collect();
                let ret_tok = match &function.return_ty {
                    None => quote!(),
                    Some(rt) => quote!(-> #rt),
                };
                direct_defs.push(quote! {
                    #[cfg(not(target_arch = "wasm32"))]
                    extern "C" fn #fn_ident(#(#param_idents: #param_tys),*) #ret_tok {
                        <#ty>::#method(#(#param_idents),*)
                    }
                });
                direct_regs.push(quote! {
                    ::rexc::js::Value::_register_direct(
                        #name,
                        #js_name,
                        #fn_ident as *const (),
                        &[#(#arg_names),*],
                        #ret_name,
                    );
                });
            }
        }
        let mut locals = Vec::new();
        let mut args = Vec::new();
        for (index, p) in function.parameters.iter().enumerate() {
            let local = format_ident!("arg_{index}");
            let label = &p.js_name;
            let (owned, value) = argument(&p.rust_ty, &local);
            locals.push(quote! {let #local:#owned=call.argument(#index,#label)?;});
            args.push(value);
        }
        let (receiver, invoke) = if object {
            (quote!(let receiver=call.receiver::<#ty>()?;), quote!(receiver.#method(#(#args),*)))
        } else {
            (quote!(), quote!(<#ty>::#method(#(#args),*)))
        };
        let (body, flags) = if function.is_async {
            let spawn = if function.error.is_some() {
                quote!(call.spawn_fallible(async move { #invoke.await }))
            } else {
                quote!(call.spawn(async move { Ok(#invoke.await) }))
            };
            (spawn, quote!(.asynchronous()))
        } else {
            let flags = function.is_getter.then(|| quote!(.getter()));
            let result = if function.error.is_some() {
                quote!(match #invoke {
                    Ok(value) => ::rexc::js::ToJs::to_js(value, call),
                    Err(error) => ::rexc::js::JsError::raise(error, call),
                })
            } else {
                quote!(::rexc::js::ToJs::to_js(#invoke, call))
            };
            (result, quote!(#flags))
        };
        quote! {{
            unsafe extern "C" fn trampoline(api:*const ::rexc::js::Api, raw:*mut ::std::ffi::c_void)
                -> *const ::std::ffi::c_void {
                unsafe {
                    ::rexc::js::invoke(api,raw,|call|{
                        #receiver #(#locals)* #body
                    })
                }
            }
            unsafe { ::rexc::js::Member::new(#js_name, #arity, trampoline) } #flags
        }}
    }).collect();
    let register_directs = if direct_regs.is_empty() {
        quote!()
    } else {
        quote! {
            #[cfg(not(target_arch = "wasm32"))]
            {
                static REGISTER_DIRECT: ::std::sync::Once = ::std::sync::Once::new();
                REGISTER_DIRECT.call_once(|| { #(#direct_regs)* });
            }
        }
    };
    let module = quote! {{
     #(#direct_defs)*
     extern "C" fn fingerprint()->u64{
       #register_directs
       let mut dependencies=::rexc::js::Dependencies::default();
       let deps = &mut dependencies;
       #deps
       dependencies.finish(#fingerprint)
     }
     // wasm uses the name and fingerprint, but dispatches via REXC_WEB. Its futures
     // may hold JS values across await and must not go through the Send executor.
     ::rexc::js::Module::new(#name,fingerprint,&[ #(#[cfg(not(target_arch = "wasm32"))] #members),* ])
    }};
    let web = super::web_buffer::web_buffer(item, decl, object);
    if !object {
        return quote!(impl #ty{pub const REXC_JS: ::rexc::js::Module=#module;} #web);
    }
    let rust_name = &decl.name;
    quote! {
    unsafe impl ::rexc::js::Object for #ty{
     fn descriptor()->&'static ::rexc::js::Module{
        static DESCRIPTOR: ::rexc::js::Module=#module;
        &DESCRIPTOR
     }
    }
    impl ::rexc::js::Visit for #ty{
     fn visit(deps:&mut ::rexc::js::Dependencies){
     deps.add(#rust_name,#fingerprint); #deps
     }
    }
    #[cfg(target_arch = "wasm32")]
    impl ::rexc::web::js_wire::ExportResult for #ty {
        fn into_result(self) -> ::rexc::Result<::rexc::web::js_wire::JsValue> {
            Ok(::rexc::web::js_wire::write_u32(::rexc::web::objects::adopt(self)))
        }
    }
    impl ::rexc::js::Borrowed for #ty{type Owned=::std::sync::Arc<Self>;}
    impl ::rexc::js::ToJs for #ty{
     fn to_js(self,call: ::rexc::js::Call<'_>)->::rexc::Result<::rexc::js::Value<'_>>{
     ::rexc::js::ToJs::to_js(::std::sync::Arc::new(self),call)
     }
    }
    #web
    }
}
