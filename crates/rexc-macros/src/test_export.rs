use proc_macro::TokenStream;
use quote::{format_ident, quote};
use rexc_decl::Passed;

/// `#[rexc::test_export]`: the function as written, what calls it with JSON, and a `#[test]` that serves its module.
pub(crate) fn test_export(args: TokenStream, item: TokenStream) -> TokenStream {
    let expand = || -> syn::Result<proc_macro2::TokenStream> {
        syn::parse::<syn::parse::Nothing>(args)?;
        let mut item: syn::ItemFn = syn::parse(item)?;
        let (command, passed) = rexc_decl::read_test_export(&item).map_err(|error| error.to_syn())?;
        let (function, name) = (&item.sig.ident, &command.js_name);
        let entry = format_ident!("{}", rexc_decl::test_entry(function), span = function.span());
        let test = crate::test_entry::test(&entry);
        let locals: Vec<_> = (0..passed.len()).map(|index| format_ident!("arg{index}")).collect();
        let types = command.parameters.iter().map(|parameter| &parameter.ty);
        let names = command.parameters.iter().map(|parameter| &parameter.js_name);
        let given = locals.iter().zip(&passed).map(|(local, passed)| match passed {
            Passed::Owned => quote!(#local),
            Passed::Borrowed => quote!(&#local),
            Passed::OptionBorrowed => quote!(#local.as_ref()),
            Passed::OptionDereferenced => quote!(#local.as_deref()),
        });
        let wait = command.is_async.then(|| quote!(.await));
        let run = quote!(#function(#(#given),*)#wait);
        let answer = if command.fallible {
            quote! {
                match #run {
                    ::core::result::Result::Ok(answer) => ::rexc::commands::value(#name, answer),
                    ::core::result::Result::Err(error) => {
                        ::core::result::Result::Err(::rexc::commands::value(#name, error)?)
                    }
                }
            }
        } else {
            quote!(::rexc::commands::value(#name, #run))
        };
        let read = if locals.is_empty() { quote!(let _) } else { quote!(let mut arguments) };
        let added = quote! {
            const _: () = {
                fn call(arguments: ::rexc::commands::Value) -> ::rexc::testing::Answer {
                    ::std::boxed::Box::pin(async move {
                        #read = ::rexc::commands::Arguments::new(#name, arguments)?;
                        #(let #locals: #types = arguments.take(#names)?;)*
                        #answer
                    })
                }
                ::rexc::testing::submit! {
                    ::rexc::testing::Export { module: ::core::module_path!(), name: #name, call }
                }
            };

            #test

            #[cfg(all(test, not(target_arch = "wasm32")))]
            ::rexc::testing::submit! {
                ::rexc::testing::Entry {
                    path: ::core::concat!(::core::module_path!(), "::", ::core::stringify!(#entry)),
                    run: || ::rexc::testing::serve(::core::module_path!()),
                }
            }
        };
        item.attrs.retain(|attr| !attr.path().is_ident("rexc"));
        Ok(quote!(#item #added))
    };
    expand().unwrap_or_else(|error| error.to_compile_error()).into()
}
