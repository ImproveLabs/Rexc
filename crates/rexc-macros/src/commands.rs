use crate::written_out::written_out;
use proc_macro::TokenStream;
use quote::quote;

/// `#[rexc::commands]`: the impl as written, and beside it `COMMANDS` and `call`, which reads a command's arguments,
/// runs it and writes its answer. With `test` also a `#[test]` that serves them to a test in TypeScript.
pub(crate) fn commands(args: TokenStream, item: TokenStream) -> TokenStream {
    let expand = || -> syn::Result<proc_macro2::TokenStream> {
        let served = rexc_decl::read_commands_args(args.into()).map_err(|error| error.to_syn())?;
        let mut item: syn::ItemImpl = syn::parse(item)?;
        let decl = rexc_decl::read_commands(&item).map_err(|error| error.to_syn())?;
        let ident = &decl.name;
        written_out(
            ident,
            [(ident.span().source_text(), ident.to_string()), (item.impl_token.span.source_text(), "impl".into())],
        )
        .map_err(|error| error.to_syn())?;
        let functions = item.items.iter().filter_map(|member| match member {
            syn::ImplItem::Fn(function) => Some(&function.sig.ident),
            _ => None,
        });
        let arms = decl.commands.iter().zip(functions).map(|(command, function)| {
            let name = &command.js_name;
            let locals: Vec<_> =
                (0..command.parameters.len()).map(|index| quote::format_ident!("arg{index}")).collect();
            let types = command.parameters.iter().map(|parameter| &parameter.ty);
            let names = command.parameters.iter().map(|parameter| &parameter.js_name);
            let wait = command.is_async.then(|| quote!(.await));
            let run = quote!(self.#function(#(#locals),*)#wait);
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
            quote! {
                #name => {
                    #read = ::rexc::commands::Arguments::new(#name, arguments)?;
                    #(let #locals: #types = arguments.take(#names)?;)*
                    #answer
                }
            }
        });
        let (ty, own) = (&item.self_ty, decl.name.to_string());
        let names = decl.commands.iter().map(|command| &command.js_name);
        let added = quote! {
            impl #ty {
                /// The commands, by the names TypeScript has for them.
                #[allow(dead_code)]
                pub const COMMANDS: &'static [&'static str] = &[#(#names),*];

                /// Runs `command` with `arguments`, an object that has each by its name: its answer, or what the
                /// caller's promise is rejected with.
                pub async fn call(
                    &self,
                    command: &str,
                    arguments: ::rexc::commands::Value,
                ) -> ::core::result::Result<::rexc::commands::Value, ::rexc::commands::Value> {
                    match command {
                        #(#arms)*
                        _ => ::core::result::Result::Err(::rexc::commands::unknown(#own, command)),
                    }
                }
            }
        };
        let serve = served.map(|served| {
            let value = match served {
                rexc_decl::Served::Value(value) => value,
                // `#[rexc::test_entry]` on that function writes what serves them.
                rexc_decl::Served::By(_) => return quote!(),
            };
            let entry = quote::format_ident!("{}", rexc_decl::commands_entry(ident), span = ident.span());
            let test = crate::test_entry::test(&entry);
            quote! {
                #test

                #[cfg(all(test, not(target_arch = "wasm32")))]
                ::rexc::testing::submit! {
                    ::rexc::testing::Entry {
                        path: ::core::concat!(::core::module_path!(), "::", ::core::stringify!(#entry)),
                        run: || {
                            let served: #ty = #value;
                            ::rexc::testing::serve_with(|command, arguments| {
                                ::rexc::block_on(served.call(command, arguments))
                            });
                        },
                    }
                }

                #[cfg(all(test, target_arch = "wasm32"))]
                ::rexc::testing::submit! {
                    ::rexc::testing::Served {
                        entry: ::core::concat!(::core::module_path!(), "::", ::core::stringify!(#entry)),
                        make: || {
                            let served: ::std::rc::Rc<#ty> = ::std::rc::Rc::new(#value);
                            ::std::boxed::Box::new(move |command, arguments| {
                                let served = ::std::rc::Rc::clone(&served);
                                ::std::boxed::Box::pin(async move { served.call(&command, arguments).await })
                            })
                        },
                    }
                }
            }
        });
        for member in &mut item.items {
            if let syn::ImplItem::Fn(function) = member {
                function.attrs.retain(|attr| !attr.path().is_ident("rexc"));
            }
        }
        Ok(quote!(#item #added #serve))
    };
    expand().unwrap_or_else(|error| error.to_compile_error()).into()
}
