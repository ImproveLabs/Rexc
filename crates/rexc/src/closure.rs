//! What the closures Rust passes to a module have in common on both backends: their arguments arrive as one tuple,
//! decoded in order, and a closure is any Rust function of that many arguments.
//!
//! A generated method takes `&rexc::Closure<(A, B), R>` for a Swift parameter `(A, B) throws -> R` or a Kotlin
//! parameter `(A, B) -> R`, and `&rexc::AsyncClosure<(A, B), R>` for an `async` Swift closure or a Kotlin `suspend`
//! lambda (or one returning `Promise<R>`). `Closure::new(|a, b| ...)` builds one from a function that can't fail;
//! `Closure::try_new(|a, b| -> rexc::Result<R> ...)` from one that can.
//!
//! A closure takes at most eight arguments ([`MAX_CLOSURE_ARGUMENTS`]), as many as a Kotlin lambda parameter may declare
//! (Expo's `Trampoline.MAX_ARGUMENTS`). The Swift macro, the Kotlin compiler plugin and rexc-codegen refuse a wider
//! one, each saying to pass a record instead.

use crate::codec::{Decode, Reader};
use crate::Result;
use std::future::Future;
use std::pin::Pin;

/// The most arguments a closure takes: wider ones carry a record instead.
pub const MAX_CLOSURE_ARGUMENTS: usize = 8;

/// The arguments of a closure, decoded in order from what the module wrote.
pub trait Args: Sized + Send + 'static {
    fn decode_args(input: &mut Reader<'_>) -> Result<Self>;

    /// The arguments from 64-bit slots, one per argument ([`crate::codec::Decode::from_slot`]): the
    /// primitive closure path, on Android and Apple. `None` when an argument is not a primitive.
    fn from_slots(slots: &[i64; MAX_CLOSURE_ARGUMENTS]) -> Option<Self>;
}

/// A future an [`crate::AsyncClosure`] returns. `Err` with [`crate::Error::cancelled`] cancels the module's side.
#[cfg(target_arch = "wasm32")]
pub type BoxFuture<R> = Pin<Box<dyn Future<Output = Result<R>> + 'static>>;
#[cfg(not(target_arch = "wasm32"))]
pub type BoxFuture<R> = Pin<Box<dyn Future<Output = Result<R>> + Send + 'static>>;

/// A Rust function that can stand for a closure taking `A` (a tuple) and returning `R`.
pub trait Callable<A, R>: Send + Sync + 'static {
    fn call_with(&self, args: A) -> R;
}

/// A Rust async function that can stand for an async closure taking `A` (a tuple) and returning `R`.
pub trait AsyncCallable<A, R>: Send + Sync + 'static {
    type Future: Future<Output = Result<R>> + Send + 'static;
    fn call_async(&self, args: A) -> Self::Future;

    fn start_with(&self, args: A) -> BoxFuture<R> {
        Box::pin(self.call_async(args))
    }
}

macro_rules! arity {
    ($($name:ident),*) => {
        impl<$($name: Decode + Send + 'static),*> Args for ($($name,)*) {
            #[allow(unused_variables)]
            #[inline]
            fn decode_args(input: &mut Reader<'_>) -> Result<Self> {
                Ok(($($name::decode(input)?,)*))
            }
            #[allow(unused_variables, unused_mut, unused_assignments)]
            #[inline]
            fn from_slots(slots: &[i64; MAX_CLOSURE_ARGUMENTS]) -> Option<Self> {
                let mut index = 0;
                Some(($({ let value = $name::from_slot(slots[index])?; index += 1; value },)*))
            }
        }
        impl<F, R, $($name),*> Callable<($($name,)*), R> for F
        where
            F: Fn($($name),*) -> R + Send + Sync + 'static,
        {
            #[allow(non_snake_case)]
            #[inline]
            fn call_with(&self, ($($name,)*): ($($name,)*)) -> R {
                self($($name),*)
            }
        }
        impl<F, Fut, R, $($name),*> AsyncCallable<($($name,)*), R> for F
        where
            F: Fn($($name),*) -> Fut + Send + Sync + 'static,
            Fut: Future<Output = Result<R>> + Send + 'static,
        {
            type Future = Fut;

            #[allow(non_snake_case)]
            #[inline]
            fn call_async(&self, ($($name,)*): ($($name,)*)) -> Fut {
                self($($name),*)
            }
        }
    };
}

arity!();
arity!(A1);
arity!(A1, A2);
arity!(A1, A2, A3);
arity!(A1, A2, A3, A4);
arity!(A1, A2, A3, A4, A5);
arity!(A1, A2, A3, A4, A5, A6);
arity!(A1, A2, A3, A4, A5, A6, A7);
arity!(A1, A2, A3, A4, A5, A6, A7, A8);

/// Encodes closure arguments on wasm web (Expo binary).
#[cfg(target_arch = "wasm32")]
pub trait EncodeArgs: Args {
    fn encode_args(&self, writer: &mut crate::codec::Writer);
}

/// Encodes closure arguments for plain JavaScript values.
#[cfg(target_arch = "wasm32")]
pub trait EncodeArgsJs {
    fn push_js(&self, out: &js_sys::Array) -> crate::Result<()>;
}

/// Decodes closure arguments from plain JavaScript values.
#[cfg(target_arch = "wasm32")]
pub trait DecodeArgsJs: Sized {
    fn pull_js(input: &js_sys::Array) -> crate::Result<Self>;
}

#[cfg(target_arch = "wasm32")]
macro_rules! encode_arity {
    () => {
        impl EncodeArgs for () {
            fn encode_args(&self, _writer: &mut crate::codec::Writer) {}
        }
    };
    ($($idx:tt $ty:ident),*) => {
        impl<$($ty: crate::codec::Encode + Decode + Send + 'static),*> EncodeArgs for ($($ty,)*) {
            fn encode_args(&self, writer: &mut crate::codec::Writer) {
                $( crate::codec::Encode::encode(&self.$idx, writer); )*
            }
        }
    };
}

#[cfg(target_arch = "wasm32")]
encode_arity!();
#[cfg(target_arch = "wasm32")]
encode_arity!(0 A1);
#[cfg(target_arch = "wasm32")]
encode_arity!(0 A1, 1 A2);
#[cfg(target_arch = "wasm32")]
encode_arity!(0 A1, 1 A2, 2 A3);
#[cfg(target_arch = "wasm32")]
encode_arity!(0 A1, 1 A2, 2 A3, 3 A4);
#[cfg(target_arch = "wasm32")]
encode_arity!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5);
#[cfg(target_arch = "wasm32")]
encode_arity!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5, 5 A6);
#[cfg(target_arch = "wasm32")]
encode_arity!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5, 5 A6, 6 A7);
#[cfg(target_arch = "wasm32")]
encode_arity!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5, 5 A6, 6 A7, 7 A8);

#[cfg(target_arch = "wasm32")]
macro_rules! encode_arity_js {
    () => {
        impl EncodeArgsJs for () {
            fn push_js(&self, _out: &js_sys::Array) -> crate::Result<()> {
                Ok(())
            }
        }
    };
    ($($idx:tt $ty:ident),*) => {
        impl<$($ty: crate::web::JsArg + Send + 'static),*> EncodeArgsJs for ($($ty,)*) {
            fn push_js(&self, out: &js_sys::Array) -> crate::Result<()> {
                $( out.push(&crate::web::JsArg::to_js_value(&self.$idx)); )*
                Ok(())
            }
        }
    };
}

#[cfg(target_arch = "wasm32")]
encode_arity_js!();
#[cfg(target_arch = "wasm32")]
encode_arity_js!(0 A1);
#[cfg(target_arch = "wasm32")]
encode_arity_js!(0 A1, 1 A2);
#[cfg(target_arch = "wasm32")]
encode_arity_js!(0 A1, 1 A2, 2 A3);
#[cfg(target_arch = "wasm32")]
encode_arity_js!(0 A1, 1 A2, 2 A3, 3 A4);
#[cfg(target_arch = "wasm32")]
encode_arity_js!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5);
#[cfg(target_arch = "wasm32")]
encode_arity_js!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5, 5 A6);
#[cfg(target_arch = "wasm32")]
encode_arity_js!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5, 5 A6, 6 A7);
#[cfg(target_arch = "wasm32")]
encode_arity_js!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5, 5 A6, 6 A7, 7 A8);

#[cfg(target_arch = "wasm32")]
macro_rules! decode_arity_js {
    () => {
        impl DecodeArgsJs for () {
            fn pull_js(_input: &js_sys::Array) -> crate::Result<Self> {
                Ok(())
            }
        }
    };
    ($($idx:tt $ty:ident),*) => {
        impl<$($ty: crate::web::JsArg + Send + 'static),*> DecodeArgsJs for ($($ty,)*) {
            fn pull_js(input: &js_sys::Array) -> crate::Result<Self> {
                Ok(( $( <$ty as crate::web::JsArg>::from_js(&input.get($idx as u32))?, )* ))
            }
        }
    };
}

#[cfg(target_arch = "wasm32")]
decode_arity_js!();
#[cfg(target_arch = "wasm32")]
decode_arity_js!(0 A1);
#[cfg(target_arch = "wasm32")]
decode_arity_js!(0 A1, 1 A2);
#[cfg(target_arch = "wasm32")]
decode_arity_js!(0 A1, 1 A2, 2 A3);
#[cfg(target_arch = "wasm32")]
decode_arity_js!(0 A1, 1 A2, 2 A3, 3 A4);
#[cfg(target_arch = "wasm32")]
decode_arity_js!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5);
#[cfg(target_arch = "wasm32")]
decode_arity_js!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5, 5 A6);
#[cfg(target_arch = "wasm32")]
decode_arity_js!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5, 5 A6, 6 A7);
#[cfg(target_arch = "wasm32")]
decode_arity_js!(0 A1, 1 A2, 2 A3, 3 A4, 4 A5, 5 A6, 6 A7, 7 A8);
