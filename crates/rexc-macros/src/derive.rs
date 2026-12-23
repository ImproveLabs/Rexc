//! The derives of declared types: `rexc::Encode`, `rexc::Decode` and `rexc::Wire` in Expo's binary format, which Kotlin
//! and Swift read and write for the generated types. A record is its fields in order; an enum its raw value, the
//! variant's name in camel case, as a string; a union an `i32` case index and then the case's values.

use crate::fields::{fields, recursive};
use proc_macro2::TokenStream;
use quote::quote;
use rexc_decl::names::raw_value;
use rexc_decl::Derive;
use syn::{Data, DeriveInput, Fields};

pub fn expand(input: &DeriveInput, kind: Derive) -> syn::Result<TokenStream> {
    rexc_decl::read_type(input, kind).map_err(|d| d.to_syn())?;
    let name = &input.ident;
    let codec = |ty: &syn::Type| {
        if recursive(ty, name) {
            quote!(<() as rexc::fields::Field<#ty>>)
        } else {
            quote!(<__RexcCodec as rexc::fields::Field<#ty>>)
        }
    };
    let all = fields(input).into_iter().map(|(_, field)| &field.ty).filter(|t| !recursive(t, name));
    let bounds = quote! {where Self:rexc::fields::Fields<Codec=__RexcCodec>,#(__RexcCodec:rexc::fields::Field<#all>,)*};

    let label = name.to_string();
    Ok(match (&input.data, kind) {
        (Data::Struct(data), Derive::Record) => {
            let fields: Vec<_> = data.fields.iter().map(|f| f.ident.clone().unwrap()).collect();
            let types: Vec<_> = data.fields.iter().map(|f| codec(&f.ty)).collect();
            let field_names: Vec<String> = fields.iter().map(|f| syn::ext::IdentExt::unraw(f).to_string()).collect();
            // What every record does the same way is a function in `rexc::fields`: a program has thousands of records, and
            // the compiler holds all the code written here in memory at once.
            quote! {
                impl<__RexcCodec> rexc::Encode for #name #bounds {
                    const WIRE_SIZE: Option<usize> = rexc::fields::wire_size(&[#(#types::WIRE_SIZE),*]);
                    const IS_CONTIGUOUS_LE_POD: bool = rexc::fields::contiguous(
                        ::core::mem::size_of::<Self>(),
                        &[#((::core::mem::offset_of!(Self, #fields), #types::WIRE_SIZE, #types::IS_CONTIGUOUS_LE_POD)),*],
                    );

                    #[inline]
                    fn encode(&self, out: &mut rexc::Writer) {
                        #(#types::encode(&self.#fields, out);)*
                    }

                    #[inline]
                    fn encode_slice(items: &[Self], out: &mut rexc::Writer)
                    where
                        Self: Sized,
                    {
                        rexc::fields::encode_slice(items, out)
                    }
                }
                impl<__RexcCodec> rexc::Decode for #name #bounds {
                    const WIRE_SIZE: Option<usize> = <Self as rexc::Encode>::WIRE_SIZE;
                    const IS_CONTIGUOUS_LE_POD: bool = <Self as rexc::Encode>::IS_CONTIGUOUS_LE_POD;

                    #[inline]
                    fn decode(input: &mut rexc::Reader<'_>) -> rexc::Result<Self> {
                        Ok(#name { #(#fields: #types::decode(input)?,)* })
                    }

                    #[inline]
                    fn decode_vec(input: &mut rexc::Reader<'_>) -> rexc::Result<Vec<Self>> {
                        rexc::fields::decode_vec(input)
                    }
                }
                impl<__RexcCodec> rexc::Wire for #name #bounds {
                    fn write(text: &mut rexc::wire::Text) {
                        text.record(#label, &[#((#field_names, #types::write)),*]);
                    }
                }
            }
        }
        (Data::Enum(data), Derive::Enum) => {
            let variants: Vec<_> = data.variants.iter().map(|v| &v.ident).collect();
            let raws: Vec<String> =
                variants.iter().map(|v| raw_value(&syn::ext::IdentExt::unraw(*v).to_string())).collect();
            let encoded_raws: Vec<_> = raws
                .iter()
                .map(|raw| {
                    if raw.is_ascii() {
                        let mut bytes = (raw.len() as i32).to_le_bytes().to_vec();
                        bytes.extend_from_slice(raw.as_bytes());
                        let lit = syn::LitByteStr::new(&bytes, proc_macro2::Span::call_site());
                        quote!(out.put_bytes(#lit))
                    } else {
                        quote!(rexc::Encode::encode(#raw, out))
                    }
                })
                .collect();
            let raw_bytes: Vec<_> = raws
                .iter()
                .map(|raw| syn::LitByteStr::new(raw.as_bytes(), proc_macro2::Span::call_site()))
                .collect();
            let unknown = format!("is not a {label}");
            quote! {
                impl #name {
                    /// The value the variant crosses as: its name in camel case.
                    #[inline]
                    pub fn raw_value(&self) -> &'static str {
                        match self { #(#name::#variants => #raws,)* }
                    }
                }
                impl rexc::Encode for #name {
                    #[inline]
                    fn encode(&self, out: &mut rexc::Writer) {
                        match self { #(#name::#variants => #encoded_raws,)* }
                    }
                }
                impl rexc::Decode for #name {
                    #[inline]
                    fn decode(input: &mut rexc::Reader<'_>) -> rexc::Result<Self> {
                        let prefix = input.i32()?;
                        if prefix >= 0 {
                            let bytes = input.bytes(prefix as usize)?;
                            match bytes {
                                #(#raw_bytes => Ok(#name::#variants),)*
                                _ => {
                                    let other = String::from_utf8_lossy(bytes);
                                    Err(rexc::Error::new("ERR_REXC_DECODE", format!("'{other}' {}", #unknown)))
                                }
                            }
                        } else {
                            let raw = input.string_utf16(prefix)?;
                            match raw.as_str() {
                                #(#raws => Ok(#name::#variants),)*
                                other => Err(rexc::Error::new("ERR_REXC_DECODE", format!("'{other}' {}", #unknown))),
                            }
                        }
                    }
                }
                impl rexc::Wire for #name {
                    fn write(text: &mut rexc::wire::Text) {
                        text.enumeration(#label, &[#(#raws),*]);
                    }
                }
            }
        }
        (Data::Enum(data), Derive::Union) => {
            let mut encode = Vec::new();
            let mut decode = Vec::new();
            let mut wire = Vec::new();
            for (index, variant) in data.variants.iter().enumerate() {
                let index = index as i32;
                let case = &variant.ident;
                let case_name = case.to_string();
                match &variant.fields {
                    Fields::Unit => {
                        encode.push(quote! { #name::#case => out.put_i32(#index), });
                        decode.push(quote! { #index => Ok(#name::#case), });
                        wire.push(quote! { (#case_name, None) });
                    }
                    Fields::Unnamed(fields) => {
                        let ty = codec(&fields.unnamed[0].ty);
                        encode.push(quote! { #name::#case(value) => { out.put_i32(#index); #ty::encode(value, out) } });
                        decode.push(quote! { #index => Ok(#name::#case(#ty::decode(input)?)), });
                        wire.push(quote! { (#case_name, Some(#ty::write as rexc::wire::Part)) });
                    }
                    Fields::Named(fields) => {
                        let names: Vec<_> = fields.named.iter().map(|f| f.ident.clone().unwrap()).collect();
                        let types: Vec<_> = fields.named.iter().map(|f| codec(&f.ty)).collect();
                        let labels: Vec<String> =
                            names.iter().map(|f| syn::ext::IdentExt::unraw(f).to_string()).collect();
                        encode.push(quote! {
                            #name::#case { #(#names),* } => { out.put_i32(#index); #(#types::encode(#names, out);)* }
                        });
                        decode.push(quote! { #index => Ok(#name::#case { #(#names: #types::decode(input)?),* }), });
                        // A case with one named value crosses as that value (REXC.md 5.4); with several, as a record named
                        // after the case.
                        wire.push(if types.len() == 1 {
                            let ty = &types[0];
                            quote! { (#case_name, Some(#ty::write as rexc::wire::Part)) }
                        } else {
                            quote! {
                                (#case_name, Some((|text: &mut rexc::wire::Text| {
                                    text.case_record(#case_name, &[#((#labels, #types::write)),*])
                                }) as rexc::wire::Part))
                            }
                        });
                    }
                }
            }
            let unknown = format!("is not a {label} case");
            quote! {
                impl<__RexcCodec> rexc::Encode for #name #bounds {
                    #[inline]
                    fn encode(&self, out: &mut rexc::Writer) {
                        match self { #(#encode)* }
                    }
                }
                impl<__RexcCodec> rexc::Decode for #name #bounds {
                    #[inline]
                    fn decode(input: &mut rexc::Reader<'_>) -> rexc::Result<Self> {
                        match input.i32()? {
                            #(#decode)*
                            other => Err(rexc::Error::new("ERR_REXC_DECODE", format!("{other} {}", #unknown))),
                        }
                    }
                }
                impl<__RexcCodec> rexc::Wire for #name #bounds {
                    fn write(text: &mut rexc::wire::Text) {
                        text.union(#label, &[#(#wire),*]);
                    }
                }
            }
        }
        _ => unreachable!("read_type accepted it"),
    })
}
