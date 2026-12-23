use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use rexc_decl::{
    names::{lower_camel, raw_value},
    Derive,
};
use syn::{ext::IdentExt, Data, DeriveInput, Fields};

/// A type's keys, each once, in one static that its conversions index.
#[derive(Default)]
struct Keys(Vec<String>);

impl Keys {
    fn key(&mut self, name: &str) -> TokenStream {
        let index = self.0.iter().position(|key| key == name).unwrap_or_else(|| {
            self.0.push(name.into());
            self.0.len() - 1
        });
        quote!(&__REXC_KEYS[#index])
    }

    fn field(&mut self, ident: &syn::Ident) -> TokenStream {
        self.key(&lower_camel(&ident.unraw().to_string()))
    }

    fn table(&self) -> Option<TokenStream> {
        let (count, names) = (self.0.len(), &self.0);
        (count > 0).then(|| {
            quote! {
                static __REXC_KEYS: [::rexc::js::Key; #count] = [#(::rexc::js::Key::new(#names)),*];
            }
        })
    }
}

fn literal(ident: &syn::Ident) -> String {
    raw_value(&ident.unraw().to_string())
}

pub fn conversions(input: &DeriveInput, kind: Derive) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let label = name.unraw().to_string();
    let mut keys = Keys::default();
    let (read, write) = match (&input.data, kind) {
        (Data::Struct(data), Derive::Record) => {
            let fields: Vec<_> = data.fields.iter().map(|f| f.ident.as_ref().unwrap()).collect();
            let field_names: Vec<String> = fields.iter().map(|id| lower_camel(&id.unraw().to_string())).collect();
            let read_keys: Vec<_> = fields.iter().map(|id| keys.field(id)).collect();
            let write = if fields.is_empty() {
                quote! { call.object() }
            } else {
                let vars: Vec<_> = (0..fields.len()).map(|i| format_ident!("__rexc_v_{i}")).collect();
                quote! {
                    static __REXC_FACTORY_SLOT: ::std::sync::atomic::AtomicUsize = ::std::sync::atomic::AtomicUsize::new(0);
                    static __REXC_NAMES: &[&str] = &[#(#field_names),*];
                    #(let #vars = ::rexc::js::ToJs::to_js(self.#fields, call)?._raw_handle();)*
                    let __rexc_values = [#(#vars),*];
                    ::rexc::js::Value::make_record(call, &__REXC_FACTORY_SLOT, __REXC_NAMES, &__rexc_values)
                }
            };
            (
                quote! {
                    let obj=value.record(#label)?;
                    Ok(Self{#(#fields:obj.field(#read_keys)?,)*})
                },
                write,
            )
        }
        (Data::Enum(data), Derive::Enum) => {
            let variants: Vec<_> = data.variants.iter().map(|v| &v.ident).collect();
            let raws: Vec<_> = variants.iter().map(|id| literal(id)).collect();
            let known = raws.join(", ");
            (
                quote! {
                    let raw=<::std::string::String as ::rexc::js::FromJs>::from_js(value)?;
                    match raw.as_str(){
                        #(#raws=>Ok(Self::#variants),)*
                        other=>Err(::rexc::Error::new("ERR_REXC_ARGUMENT",format!("expected {} ({}), got '{}'",#label,#known,other))),
                    }
                },
                quote! {::rexc::js::ToJs::to_js(self.raw_value(),call)},
            )
        }
        (Data::Enum(data), Derive::Union) => {
            let tag = rexc_decl::read_union_tag(input).map_err(|d| d.to_syn())?.name;
            let tag_key = keys.key(&tag);
            let mut read = Vec::new();
            let mut write = Vec::new();
            let mut known = Vec::new();
            for variant in &data.variants {
                let case = &variant.ident;
                let raw = literal(case);
                let (construct, pattern, object) = match &variant.fields {
                    Fields::Unit => (quote! {}, quote! {}, quote! {call.object()?}),
                    Fields::Unnamed(_) => (
                        quote! {(::rexc::js::FromJs::from_js(obj)?)},
                        quote! {(inner)},
                        quote! {::rexc::js::ToJs::to_js(inner,call)?.record(#label)?},
                    ),
                    Fields::Named(fields) => {
                        let ids: Vec<_> = fields.named.iter().map(|f| f.ident.as_ref().unwrap()).collect();
                        let vars: Vec<_> = (0..ids.len()).map(|i| format_ident!("field_{i}")).collect();
                        let keys: Vec<_> = ids.iter().map(|id| keys.field(id)).collect();
                        (
                            quote! {{#(#ids:obj.field(#keys)?,)*}},
                            quote! {{#(#ids:#vars,)*}},
                            quote! {{
                                let obj=call.object()?;
                                #(obj.set(#keys,#vars)?;)*
                                obj
                            }},
                        )
                    }
                };
                read.push(quote! {#raw=>Ok(Self::#case #construct),});
                write.push(quote! {Self::#case #pattern=>(#object,#raw)});
                known.push(raw);
            }
            let known = known.join(", ");
            (
                quote! {
                    let obj=value.record(#label)?;
                    let tag: ::std::string::String=obj.field(#tag_key)?;
                    match tag.as_str(){
                        #(#read)*
                        other=>Err(::rexc::Error::new("ERR_REXC_ARGUMENT",format!("expected {}.{} ({}), got '{}'",#label,#tag,#known,other))),
                    }
                },
                if write.is_empty() {
                    quote! {match self{}}
                } else {
                    quote! {
                        let (obj,case)=match self{#(#write),*};
                        obj.set(#tag_key,case)?;
                        Ok(obj)
                    }
                },
            )
        }
        _ => unreachable!("checked by read_type"),
    };
    let fields = crate::fields::fields(input);
    let (checks, bounds) = super::bounds::bounds(name, &fields);
    // The types that always cross name no object or listener, all that a visit collects.
    let types = fields.iter().map(|(_, f)| &f.ty).filter(|ty| !crate::fields::always_crosses(ty));
    let types = crate::fields::distinct(types);
    let deps = if types.is_empty() { quote!(_) } else { quote!(deps) };
    let visit = quote! {
        impl ::rexc::js::Visit for #name #bounds {
            fn visit(#deps:&mut ::rexc::js::Dependencies){#(deps.visit::<#types>();)*}
        }
    };
    let snapshot = super::snapshot::snapshot(input, &bounds);
    let keys = keys.table();
    Ok(quote! { const _: () = {
        #checks
        #keys
        #visit #snapshot
        impl ::rexc::js::FromJs for #name #bounds {
            fn from_js(value: ::rexc::js::Value<'_>)->::rexc::Result<Self>{#read}
        }
        impl ::rexc::js::ToJs for #name #bounds {
            fn to_js(self,call: ::rexc::js::Call<'_>)->::rexc::Result<::rexc::js::Value<'_>>{#write}
        }
    }; })
}
