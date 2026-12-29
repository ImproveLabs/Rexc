use crate::derive;
use crate::module;
use crate::written_out::written_out;
use proc_macro::TokenStream;

pub(super) fn constant(args: TokenStream, item: TokenStream) -> TokenStream {
    let expand = || -> syn::Result<_> {
        let declaration = syn::parse(item)?;
        let args = rexc_decl::read_args(args.into()).map_err(|error| error.to_syn())?;
        crate::constant::expand(declaration, &args)
    };
    expand().unwrap_or_else(|error| error.to_compile_error()).into()
}

pub(super) fn attribute(args: TokenStream, item: TokenStream) -> TokenStream {
    if let Err(error) = crate::location::enforce(&item) {
        return error;
    }
    match expand(args.into(), item.into(), false) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

fn expand(
    args: proc_macro2::TokenStream,
    item: proc_macro2::TokenStream,
    object: bool,
) -> syn::Result<proc_macro2::TokenStream> {
    let block = if object {
        Some(syn::parse2::<syn::ItemImpl>(item.clone())?)
    } else {
        syn::parse2::<syn::ItemImpl>(item.clone()).ok()
    };
    if let Some(mut block) = block {
        let args = rexc_decl::read_args(args).map_err(|d| d.to_syn())?;
        let decl = (if object { rexc_decl::read_rust_object } else { rexc_decl::read_rust_module })(&block, &args)
            .map_err(|d| d.to_syn())?;
        if let syn::Type::Path(path) = &decl.self_ty {
            let ident = &path.path.segments.last().unwrap().ident;
            written_out(
                ident,
                [(ident.span().source_text(), ident.to_string()), (block.impl_token.span.source_text(), "impl".into())],
            )
            .map_err(|d| d.to_syn())?;
        }
        #[cfg(feature = "js")]
        let exports = crate::js::descriptor(&block, &decl, object);
        #[cfg(not(feature = "js"))]
        let exports = proc_macro2::TokenStream::new();
        if object {
            for member in &mut block.items {
                if let syn::ImplItem::Fn(method) = member {
                    method.attrs.retain(|a| !a.path().is_ident("rexc"));
                }
            }
        }
        return Ok(quote::quote! {#block #exports});
    }
    let item: syn::ItemTrait = syn::parse2(item)?;
    let texts = [
        (item.ident.span().source_text(), item.ident.to_string()),
        (item.trait_token.span.source_text(), "trait".into()),
    ];
    written_out(&item.ident, texts).map_err(|d| d.to_syn())?;
    let args = rexc_decl::read_args(args).map_err(|d| d.to_syn())?;
    let decl = rexc_decl::read_module(&item, &args).map_err(|d| d.to_syn())?;
    Ok(module::expand(&item, &decl))
}

/// `REXC0106` for a type that another macro produced.
fn type_written_out(input: &syn::DeriveInput) -> Result<(), rexc_decl::Diagnostic> {
    let keyword = match &input.data {
        syn::Data::Struct(data) => (data.struct_token.span, "struct"),
        syn::Data::Enum(data) => (data.enum_token.span, "enum"),
        syn::Data::Union(data) => (data.union_token.span, "union"),
    };
    let texts =
        [(input.ident.span().source_text(), input.ident.to_string()), (keyword.0.source_text(), keyword.1.into())];
    written_out(&input.ident, texts)
}

pub(super) fn json(input: TokenStream) -> TokenStream {
    let check = || -> syn::Result<()> {
        let input: syn::DeriveInput = syn::parse(input)?;
        type_written_out(&input).and_then(|()| rexc_decl::check_json(&input)).map_err(|error| error.to_syn())?;
        rexc_decl::json_attribute(&input.attrs).map(|_| ()).map_err(|e| e.within(input.ident.to_string()).to_syn())
    };
    check().map_or_else(|error| error.to_compile_error().into(), |()| TokenStream::new())
}

pub(super) fn derive(input: TokenStream, kind: rexc_decl::Derive) -> TokenStream {
    let input: syn::DeriveInput = match syn::parse(input) {
        Ok(input) => input,
        Err(error) => return error.to_compile_error().into(),
    };
    if let Err(error) = type_written_out(&input) {
        return error.to_syn().to_compile_error().into();
    }
    match derive::expand(&input, kind).and_then(|codec| {
        let web = crate::web_derive::expand(&input, kind)?;
        let codec = quote::quote! { #codec #web };
        #[cfg(feature = "js")]
        {
            let js = crate::js::conversions(&input, kind)?;
            Ok(quote::quote! {#codec #js})
        }
        #[cfg(not(feature = "js"))]
        Ok(codec)
    }) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

pub(super) fn error_codes(input: TokenStream) -> TokenStream {
    syn::parse(input).and_then(crate::error_codes::expand).unwrap_or_else(|e| e.to_compile_error()).into()
}

pub(super) fn object(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args.into(), item.into(), true).unwrap_or_else(|e| e.to_compile_error()).into()
}
pub(super) fn listener(args: TokenStream, item: TokenStream) -> TokenStream {
    let expand = || -> syn::Result<_> {
        syn::parse::<syn::parse::Nothing>(args)?;
        let declaration = syn::parse::<syn::ItemTrait>(item)?;
        let ident = &declaration.ident;
        written_out(
            ident,
            [
                (ident.span().source_text(), ident.to_string()),
                (declaration.trait_token.span.source_text(), "trait".into()),
            ],
        )
        .map_err(|e| e.to_syn())?;
        let _decl = rexc_decl::read_rust_listener(&declaration).map_err(|e| e.to_syn())?;
        #[cfg(feature = "js")]
        let generated = crate::js::listener(&declaration, &_decl);
        #[cfg(not(feature = "js"))]
        let generated = proc_macro2::TokenStream::new();
        Ok(quote::quote!(#declaration #generated))
    };
    expand().unwrap_or_else(|e| e.to_compile_error()).into()
}
