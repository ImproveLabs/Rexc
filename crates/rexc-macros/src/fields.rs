use syn::{Data, DeriveInput, Field, Ident};

pub fn fields(input: &DeriveInput) -> Vec<(Option<&Ident>, &Field)> {
    match &input.data {
        Data::Struct(s) => s.fields.iter().map(|f| (None, f)).collect(),
        Data::Enum(e) => e.variants.iter().flat_map(|v| v.fields.iter().map(|f| (Some(&v.ident), f))).collect(),
        _ => unreachable!("checked by read_type"),
    }
}

/// The types that cross in both directions on every backend and in JavaScript, whatever they hold.
const SCALARS: &[&str] = &["bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64", "String"];

/// Whether `ty` crosses everywhere by its name alone: a scalar, or a list, option or map of them. The derives write no
/// bound for such a field, which could never fail. Most fields are of these types, and each bound is a trait, an
/// implementation and a predicate on every impl, all kept in the compiler's memory.
pub fn always_crosses(ty: &syn::Type) -> bool {
    let syn::Type::Path(syn::TypePath { qself: None, path, .. }) = ty else { return false };
    if let Some(ident) = path.get_ident() {
        return SCALARS.iter().any(|name| ident == name);
    }
    if path.segments.len() > 1 && path.segments[0].ident != "std" {
        return false;
    }
    let segment = path.segments.last().unwrap();
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else { return false };
    let types: Vec<_> = args.args.iter().collect();
    let crosses = |arg: &syn::GenericArgument| matches!(arg, syn::GenericArgument::Type(ty) if always_crosses(ty));
    match types[..] {
        [item] => (segment.ident == "Vec" || segment.ident == "Option") && crosses(item),
        [syn::GenericArgument::Type(syn::Type::Path(key)), item] => {
            segment.ident == "HashMap" && key.path.is_ident("String") && crosses(item)
        }
        _ => false,
    }
}

/// Each type once, by how it is written.
pub fn distinct<'a>(types: impl Iterator<Item = &'a syn::Type>) -> Vec<&'a syn::Type> {
    let mut seen = std::collections::HashSet::new();
    types.filter(|ty| seen.insert(quote::quote!(#ty).to_string())).collect()
}

// A recursive field relies on the impl being derived. Requiring that
// impl as a precondition of itself would make trait resolution loop.
pub fn recursive(ty: &syn::Type, name: &syn::Ident) -> bool {
    let syn::Type::Path(path) = ty else { return false };
    let segment = path.path.segments.last().unwrap();
    if segment.ident == *name || segment.ident == "Self" {
        return true;
    }
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else { return false };
    args.args.iter().any(|a| matches!(a, syn::GenericArgument::Type(t) if recursive(t, name)))
}
