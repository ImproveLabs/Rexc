use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::{ext::IdentExt, Field, Ident};

// A higher-ranked predicate defers each concrete field bound until the JS impl
// is used. Give each field a private trait so rustc can name the exact field,
// including cases where the exported type comes from another crate.
pub fn bounds(name: &Ident, fields: &[(Option<&Ident>, &Field)]) -> (TokenStream, TokenStream) {
    field_bounds(name, fields, quote!(::rexc::js::FromJs + ::rexc::js::ToJs + ::rexc::js::Visit + ::rexc::js::Snapshot))
}

pub fn error_bounds(name: &Ident, fields: &[(Option<&Ident>, &Field)]) -> (TokenStream, TokenStream) {
    field_bounds(name, fields, quote!(::rexc::js::ToJs + ::rexc::js::Visit))
}

fn field_bounds(name: &Ident, fields: &[(Option<&Ident>, &Field)], traits: TokenStream) -> (TokenStream, TokenStream) {
    let mut checks = TokenStream::new();
    let mut predicates = Vec::new();
    for &(variant, f) in fields {
        let ty = &f.ty;
        if crate::fields::recursive(ty, name) || crate::fields::always_crosses(ty) {
            continue;
        }
        let mut path = name.unraw().to_string();
        if let Some(owner) = variant {
            path.push_str(&format!("::{}", owner.unraw()));
        }
        if let Some(id) = &f.ident {
            path.push_str(&format!(".{}", id.unraw()));
        }
        let diag =
            format!("`{path}` cannot cross the JavaScript bridge because `{{Self}}` has no JavaScript representation");
        let check = format_ident!("__RexcField{}", predicates.len());
        checks.extend(quote! {
            #[diagnostic::on_unimplemented(
                message = #diag,
                label = "this export requires a JavaScript representation for `{Self}`",
                note = "use a JavaScript-compatible value in the exported signature or keep this type on the platform side"
            )]
            trait #check: #traits {}
            #[diagnostic::do_not_recommend]
            impl<T: #traits> #check for T {}
        });
        let span = f.ident.as_ref().or(variant).unwrap_or(name).span();
        predicates.push(quote_spanned!(span=>for<'__rexc> #ty: #check));
    }
    (checks, quote!(where #(#predicates,)*))
}
