//! Derive the plain JavaScript wire format alongside the binary codec.
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use rexc_decl::{
    names::{lower_camel, raw_value},
    Derive,
};
use syn::{ext::IdentExt, Data, DeriveInput, Fields};

pub fn expand(input: &DeriveInput, kind: Derive) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let mut exports = TokenStream::new();
    let (read, write) = match (&input.data, kind) {
        (Data::Struct(record), Derive::Record) => {
            let fields: Vec<_> = record.fields.iter().map(|f| f.ident.as_ref().unwrap()).collect();
            let keys: Vec<_> = fields.iter().map(|id| lower_camel(&id.unraw().to_string())).collect();
            exports = quote! {
                fn from_export(value: &wire::JsValue) -> ::rexc::Result<Self> {
                    let obj = wire::as_object(value)?;
                    Ok(Self { #(#fields: wire::export_field(&obj, #keys)?,)* })
                }
                fn to_export(&self) -> ::rexc::Result<wire::JsValue> {
                    let obj = wire::Object::new();
                    #(wire::set(&obj, #keys, wire::JsArg::to_export(&self.#fields)?);)*
                    Ok(obj.into())
                }
            };
            (
                quote! {
                    let obj = wire::as_object(value)?;
                    Ok(Self { #(#fields: wire::field(&obj, #keys)?,)* })
                },
                quote! {
                    let obj = wire::Object::new();
                    #(wire::set(&obj, #keys, wire::JsArg::to_js_value(&self.#fields));)*
                    obj.into()
                },
            )
        }
        (Data::Enum(data), Derive::Enum) => {
            let ids: Vec<_> = data.variants.iter().map(|v| &v.ident).collect();
            let raws: Vec<_> = ids.iter().map(|id| raw_value(&id.unraw().to_string())).collect();
            let known = raws.join(", ");
            (
                quote! {
                    match wire::read_string(value)?.as_str() {
                        #(#raws => Ok(Self::#ids),)*
                        other => Err(::rexc::Error::new("ERR_REXC_ARGUMENT",
                            format!("expected {} ({}), got '{}'", stringify!(#name), #known, other))),
                    }
                },
                quote! { wire::write_string(self.raw_value()) },
            )
        }
        (Data::Enum(data), Derive::Union) => {
            let tag = rexc_decl::read_union_tag(input).map_err(|e| e.to_syn())?.name;
            let mut read = Vec::new();
            let mut write = Vec::new();
            let mut known = Vec::new();
            let mut platform_read = Vec::new();
            let mut platform_write = Vec::new();
            for variant in &data.variants {
                let case = &variant.ident;
                let raw = raw_value(&case.unraw().to_string());
                // Platform cases are tried in declaration order, as validated by REXC0210.
                // Zero fields are literals, one is the value itself, and several form a record.
                let ids: Vec<_> = variant.fields.iter().filter_map(|f| f.ident.as_ref()).collect();
                let vars: Vec<_> = (0..ids.len()).map(|i| format_ident!("field_{i}")).collect();
                let keys: Vec<_> = ids.iter().map(|id| lower_camel(&id.unraw().to_string())).collect();
                let (parse, emit) = match variant.fields.len() {
                    0 => (
                        quote! {
                            if value.as_string().as_deref() == Some(#raw) { return Ok(Self::#case {}); }
                        },
                        quote!(wire::write_string(#raw)),
                    ),
                    1 => {
                        let (construct, binding) = match ids.first() {
                            Some(id) => (quote!({ #id: item }), &vars[0]),
                            None => (quote!((item)), &format_ident!("inner")),
                        };
                        (
                            quote! {
                                if let Ok(item) = wire::JsArg::from_js(value) {
                                    return Ok(Self::#case #construct);
                                }
                            },
                            quote!(wire::JsArg::to_js_value(#binding)),
                        )
                    }
                    _ => (
                        quote! {
                            if let Ok(item) = (|| -> ::rexc::Result<Self> {
                                let obj = wire::as_object(value)?;
                                Ok(Self::#case { #(#ids: wire::field(&obj, #keys)?,)* })
                            })() { return Ok(item); }
                        },
                        quote! {{
                            let obj = wire::Object::new();
                            #(wire::set(&obj, #keys, wire::JsArg::to_js_value(#vars));)*
                            obj.into()
                        }},
                    ),
                };
                let (construct, pattern, object) = match &variant.fields {
                    Fields::Unit => (quote! {}, quote! {}, quote!(wire::Object::new())),
                    Fields::Unnamed(_) => (
                        quote!((wire::JsArg::from_export(value)?)),
                        quote!((inner)),
                        quote!(wire::as_object(&wire::JsArg::to_export(inner)?)?),
                    ),
                    Fields::Named(_) => (
                        quote! {{ #(#ids: wire::export_field(&obj, #keys)?,)* }},
                        quote! {{ #(#ids: #vars,)* }},
                        quote! {{
                            let obj = wire::Object::new();
                            #(wire::set(&obj, #keys, wire::JsArg::to_export(#vars)?);)*
                            obj
                        }},
                    ),
                };
                platform_read.push(parse);
                platform_write.push(quote!(Self::#case #pattern => #emit));
                read.push(quote! { #raw => Ok(Self::#case #construct), });
                write.push(quote! { Self::#case #pattern => {
                    let obj = #object;
                    wire::set(&obj, #tag, wire::write_string(#raw));
                    Ok(obj.into())
                }});
                known.push(raw);
            }
            let known = known.join(", ");
            let arms = |cases: Vec<TokenStream>| {
                if cases.is_empty() {
                    quote!(match *self {})
                } else {
                    quote!(match self { #(#cases),* })
                }
            };
            let tagged = arms(write);
            exports = quote! {
                fn from_export(value: &wire::JsValue) -> ::rexc::Result<Self> {
                    let obj = wire::as_object(value)?;
                    let tag: ::std::string::String = wire::field(&obj, #tag)?;
                    match tag.as_str() {
                        #(#read)*
                        other => Err(::rexc::Error::new("ERR_REXC_ARGUMENT",
                            format!("expected {}.{} ({}), got '{}'", stringify!(#name), #tag, #known, other))),
                    }
                }
                fn to_export(&self) -> ::rexc::Result<wire::JsValue> { #tagged }
            };
            (
                quote! {
                    #(#platform_read)*
                    Err(::rexc::Error::new("ERR_REXC_ARGUMENT",
                        format!("expected {} ({})", stringify!(#name), #known)))
                },
                arms(platform_write),
            )
        }
        _ => unreachable!("checked by read_type"),
    };
    Ok(quote! {
        #[cfg(target_arch = "wasm32")]
        const _: () = {
            use ::rexc::web::js_wire as wire;
            impl wire::JsArg for #name {
                #exports
                fn from_js(value: &wire::JsValue) -> ::rexc::Result<Self> { #read }
                fn to_js_value(&self) -> wire::JsValue { #write }
            }
        };
    })
}
