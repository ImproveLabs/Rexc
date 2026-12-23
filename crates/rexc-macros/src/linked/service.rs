use proc_macro::TokenStream;
use quote::quote;

use crate::written_out::written_out;

/// `#[rexc::service]`: the trait as written, and what makes `dyn Trait` a service: its slot (`rexc::Service`), whether
/// `rexc::service` may call it (`rexc::services::Required`), and the conversion of any implementing type
/// (`rexc::services::Coerce`).
pub(crate) fn service(args: TokenStream, item: TokenStream) -> TokenStream {
    let expand = || -> syn::Result<proc_macro2::TokenStream> {
        let item: syn::ItemTrait = syn::parse(item)?;
        let ident = &item.ident;
        written_out(
            ident,
            [(ident.span().source_text(), ident.to_string()), (item.trait_token.span.source_text(), "trait".into())],
        )
        .map_err(|e| e.to_syn())?;
        let args = rexc_decl::read_args(args.into()).map_err(|e| e.to_syn())?;
        let decl = rexc_decl::linked::read_service(&item, &args).map_err(|e| e.to_syn())?;
        let name = ident.to_string();
        let is_required = !decl.optional;
        let required = is_required.then(|| quote! { impl ::rexc::services::Required for dyn #ident {} });
        Ok(super::gate::on(
            decl.platforms,
            quote! {
                #item

                impl ::rexc::Service for dyn #ident {
                    const NAME: &'static str = ::core::concat!(::core::module_path!(), "::", #name);
                    const REQUIRED: bool = #is_required;

                    fn slot() -> &'static ::rexc::services::Slot<Self> {
                        static SLOT: ::rexc::services::Slot<dyn #ident> = ::rexc::services::Slot::new();
                        &SLOT
                    }
                }

                #required

                impl<P: #ident + 'static> ::rexc::services::Coerce<P> for dyn #ident {
                    fn coerce(provider: ::std::boxed::Box<P>) -> ::std::boxed::Box<Self> {
                        provider
                    }
                }
            },
        ))
    };
    expand().unwrap_or_else(|e| e.to_compile_error()).into()
}
