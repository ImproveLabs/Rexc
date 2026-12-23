//! Which value rides which slot on Android (REXC.md 10.2, Appendix A), decided by the declared types alone: the
//! `shape` a Kotlin Spec pins on each member, which the macro binds with and the plugin checks.

use crate::module::{Member, MemberKind, TypeRef};

fn scalar(ty: &TypeRef) -> Option<char> {
    Some(match ty {
        TypeRef::Scalar("bool") => 'Z',
        TypeRef::Scalar("i32" | "u8" | "u16") => 'I',
        TypeRef::Scalar("i64" | "u32") => 'J',
        TypeRef::Scalar("f32") => 'F',
        TypeRef::Scalar("f64") => 'D',
        _ => return None,
    })
}

fn shared_ref(ty: &TypeRef) -> bool {
    match ty {
        TypeRef::SharedRef => true,
        TypeRef::Optional(inner) => **inner == TypeRef::SharedRef,
        _ => false,
    }
}

/// `Vec<u8>`/`&[u8]` or an optional one: a `ByteArray` (or null) in its own JNI slot. The other optional lists are Kotlin
/// `List<T>?`s, which cross on the buffer.
fn bytes(ty: &TypeRef) -> bool {
    match ty {
        TypeRef::Bytes => true,
        TypeRef::Optional(inner) => **inner == TypeRef::Bytes,
        _ => false,
    }
}

/// An argument's code.
pub fn argument(ty: &TypeRef) -> char {
    if let Some(code) = scalar(ty) {
        return code;
    }
    match ty {
        TypeRef::String => 'S',
        TypeRef::Optional(inner) if **inner == TypeRef::String => 'S',
        t if bytes(t) => 'B',
        TypeRef::List(inner) => match **inner {
            TypeRef::Scalar("i32") => 'N',
            TypeRef::Scalar("i64") => 'G',
            TypeRef::Scalar("f32") => 'R',
            TypeRef::Scalar("f64") => 'U',
            TypeRef::Scalar("bool") => 'O',
            _ => 'b',
        },
        TypeRef::Buffer => 'X',
        TypeRef::Closure { .. } => 'f',
        t if shared_ref(t) => 'P',
        _ => 'b',
    }
}

/// A synchronous result's code.
pub fn result(ty: &TypeRef) -> char {
    if let Some(code) = scalar(ty) {
        return code;
    }
    match ty {
        TypeRef::Unit => 'V',
        TypeRef::String => 'S',
        TypeRef::Optional(inner) if **inner == TypeRef::String => 'S',
        t if bytes(t) => 'B',
        TypeRef::Buffer => 'X',
        t if shared_ref(t) => 'P',
        _ => 'b',
    }
}

/// A function's shape: `(II)I`, `a(J)b`.
pub fn function(parameters: &[&TypeRef], returns: &TypeRef, is_async: bool) -> String {
    let mut shape = String::from(if is_async { "a(" } else { "(" });
    shape.extend(parameters.iter().map(|p| argument(p)));
    shape.push(')');
    shape.push(match (is_async, returns) {
        (true, TypeRef::Unit) => 'V',
        (true, _) => 'b',
        (false, ty) => result(ty),
    });
    shape
}

/// A member's shape: a function's, a property getter's (`()T`); `None` for an event, which has none.
pub fn member(member: &Member) -> Option<String> {
    match member.kind {
        MemberKind::Event { .. } => None,
        MemberKind::Property { .. } => Some(function(&[], &member.returns, false)),
        MemberKind::Function | MemberKind::Installed => {
            let parameters: Vec<&TypeRef> = member.parameters.iter().map(|p| &p.ty).collect();
            Some(function(&parameters, &member.returns, member.is_async))
        }
    }
}

/// A settable property's setter shape: `(T)V`.
pub fn setter(member: &Member) -> String {
    function(&[&member.returns], &TypeRef::Unit, false)
}
