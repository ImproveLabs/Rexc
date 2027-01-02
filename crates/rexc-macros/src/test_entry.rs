use proc_macro::TokenStream;
use quote::quote;

/// The `#[test]` that runs the entry `name` of this module. Without Rust's harness the compiler leaves it out, and a page has no use for it.
pub(crate) fn test(name: &syn::Ident) -> proc_macro2::TokenStream {
    quote! {
        #[cfg(not(target_arch = "wasm32"))]
        #[test]
        #[ignore = "a test in TypeScript starts it"]
        #[allow(non_snake_case)]
        fn #name() {
            ::rexc::testing::run(::core::concat!(::core::module_path!(), "::", ::core::stringify!(#name)));
        }
    }
}

/// `#[rexc::test_entry]`: the function, where `rexc::testing::main` and a `#[test]` of its name find it.
pub(crate) fn test_entry(args: TokenStream, item: TokenStream) -> TokenStream {
    let expand = || -> syn::Result<proc_macro2::TokenStream> {
        syn::parse::<syn::parse::Nothing>(args)?;
        let item: syn::ItemFn = syn::parse(item)?;
        let (signature, name) = (&item.sig, &item.sig.ident);
        let has_shape = signature.inputs.is_empty()
            && signature.asyncness.is_none()
            && signature.generics.params.is_empty()
            && matches!(signature.output, syn::ReturnType::Default);
        if !has_shape {
            let message =
                "an entry is a function that takes and returns nothing: `#[rexc::test_entry] fn serve() { ... }`";
            return Err(syn::Error::new_spanned(signature, message));
        }
        if let Some(mark) =
            item.attrs.iter().find(|attr| attr.path().is_ident("test") || attr.path().is_ident("ignore"))
        {
            return Err(syn::Error::new_spanned(mark, "`#[rexc::test_entry]` writes the ignored `#[test]` itself"));
        }
        let test = test(name);
        // The function is within a block, so that the test can have its name.
        Ok(quote! {
            #[cfg(not(target_arch = "wasm32"))]
            const _: () = {
                #item

                ::rexc::testing::submit! {
                    ::rexc::testing::Entry {
                        path: ::core::concat!(::core::module_path!(), "::", ::core::stringify!(#name)),
                        run: #name,
                    }
                }
            };

            #test
        })
    };
    expand().unwrap_or_else(|error| error.to_compile_error()).into()
}
