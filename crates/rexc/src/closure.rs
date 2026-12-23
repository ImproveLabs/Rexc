//! What the closures Rust passes to a module have in common on both backends: their arguments arrive as one tuple,
//! decoded in order, and a closure is any Rust function of that many arguments.
//!
//! A generated method takes `&rexc::Closure<(A, B), R>` for a Swift parameter `(A, B) throws -> R` or a Kotlin
//! parameter `(A, B) -> R`, and `&rexc::AsyncClosure<(A, B), R>` for an `async` Swift closure or a Kotlin `suspend`
//! lambda (or one returning `Promise<R>`). `Closure::new(|a, b| ...)` builds one from a function that can't fail;
//! `Closure::try_new(|a, b| -> rexc::Result<R> ...)` from one that can.
//!
//! A closure whose declaration borrows an argument (`&[u8]`, `&str`) reads it with no `Vec` or `String` made for each call:
//! `Closure::borrowing(|frame: &[u8]| ...)`. The generated method's type then names the argument [`Borrowed`].
//!
//! A closure takes at most eight arguments ([`MAX_CLOSURE_ARGUMENTS`]), as many as a Kotlin lambda parameter may declare
//! (Expo's `Trampoline.MAX_ARGUMENTS`). The Swift macro, the Kotlin compiler plugin and rexc-codegen refuse a wider
//! one, each saying to pass a record instead.

use crate::codec::{Decode, Reader};
use crate::Result;
#[cfg(not(target_arch = "wasm32"))]
use std::borrow::Cow;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsValue;

/// The most arguments a closure takes: wider ones carry a record instead.
pub const MAX_CLOSURE_ARGUMENTS: usize = 8;

/// The arguments of an [`crate::AsyncClosure`], decoded in order from what the module wrote. They are owned: the future
/// outlives the call.
pub trait Args: Sized + Send + 'static {
    fn decode_args(input: &mut Reader<'_>) -> Result<Self>;
}

/// An argument that a [`crate::Closure`] borrows for the call: `Borrowed<[u8]>` where the declaration says `&[u8]`,
/// `Borrowed<str>` where it says `&str`. It only names the argument in the closure's type: the function takes the
/// reference, and [`crate::Closure::borrowing`] makes the closure.
pub struct Borrowed<T: ?Sized>(PhantomData<fn(&T)>);

/// A type that crosses as an owned value.
#[cfg(not(target_arch = "wasm32"))]
pub trait Owned: Decode + Send + 'static {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Decode + Send + 'static> Owned for T {}
#[cfg(target_arch = "wasm32")]
pub trait Owned: crate::web::JsArg + Send + 'static {}
#[cfg(target_arch = "wasm32")]
impl<T: crate::web::JsArg + Send + 'static> Owned for T {}

/// One argument of a [`crate::Closure`]: an owned type, or [`Borrowed`].
pub trait Argument: 'static {
    /// What a call keeps of the argument while the function runs.
    type Held<'a>;
    /// What the function takes.
    type Given<'a>;
    /// Whether the function reads the memory that the module wrote the arguments into.
    const BORROWS: bool = false;

    #[cfg(not(target_arch = "wasm32"))]
    fn hold<'a>(input: &mut Reader<'a>) -> Result<Self::Held<'a>>;
    /// The argument from a 64-bit slot ([`Decode::from_slot`]): `None` for one that is not a primitive.
    #[cfg(not(target_arch = "wasm32"))]
    fn hold_slot(_slot: i64) -> Option<Self::Held<'static>> {
        None
    }
    #[cfg(target_arch = "wasm32")]
    fn hold_js(value: &JsValue) -> Result<Self::Held<'static>>;
    #[cfg(target_arch = "wasm32")]
    fn to_js(given: &Self::Given<'_>) -> JsValue;

    /// The function's argument, taken once.
    fn give<'a>(held: &'a mut Self::Held<'_>) -> Self::Given<'a>;
}

impl<T: Owned> Argument for T {
    type Held<'a> = Option<T>;
    type Given<'a> = T;

    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    fn hold<'a>(input: &mut Reader<'a>) -> Result<Option<T>> {
        T::decode(input).map(Some)
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    fn hold_slot(slot: i64) -> Option<Option<T>> {
        T::from_slot(slot).map(Some)
    }
    #[cfg(target_arch = "wasm32")]
    fn hold_js(value: &JsValue) -> Result<Option<T>> {
        T::from_js(value).map(Some)
    }
    #[cfg(target_arch = "wasm32")]
    fn to_js(given: &T) -> JsValue {
        given.to_js_value()
    }
    #[inline]
    fn give<'a>(held: &'a mut Option<T>) -> T {
        held.take().expect("an argument is given once")
    }
}

impl Argument for Borrowed<[u8]> {
    #[cfg(not(target_arch = "wasm32"))]
    type Held<'a> = &'a [u8];
    #[cfg(target_arch = "wasm32")]
    type Held<'a> = Vec<u8>;
    type Given<'a> = &'a [u8];
    const BORROWS: bool = true;

    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    fn hold<'a>(input: &mut Reader<'a>) -> Result<&'a [u8]> {
        let count = input.count()?;
        input.bytes(count)
    }
    #[cfg(target_arch = "wasm32")]
    fn hold_js(value: &JsValue) -> Result<Vec<u8>> {
        crate::web::JsArg::from_js(value)
    }
    #[cfg(target_arch = "wasm32")]
    fn to_js(given: &&[u8]) -> JsValue {
        crate::web::js_wire::write_bytes(given)
    }
    #[inline]
    fn give<'a>(held: &'a mut Self::Held<'_>) -> &'a [u8] {
        held
    }
}

impl Argument for Borrowed<str> {
    // Kotlin writes text that is not ASCII as UTF-16, which is decoded.
    #[cfg(not(target_arch = "wasm32"))]
    type Held<'a> = Cow<'a, str>;
    #[cfg(target_arch = "wasm32")]
    type Held<'a> = String;
    type Given<'a> = &'a str;
    const BORROWS: bool = true;

    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    fn hold<'a>(input: &mut Reader<'a>) -> Result<Cow<'a, str>> {
        input.text()
    }
    #[cfg(target_arch = "wasm32")]
    fn hold_js(value: &JsValue) -> Result<String> {
        crate::web::JsArg::from_js(value)
    }
    #[cfg(target_arch = "wasm32")]
    fn to_js(given: &&str) -> JsValue {
        crate::web::js_wire::write_string(given)
    }
    #[inline]
    fn give<'a>(held: &'a mut Self::Held<'_>) -> &'a str {
        held
    }
}

/// The arguments of a [`crate::Closure`], as a tuple: each an owned type, or [`Borrowed`].
pub trait ClosureArgs: 'static {
    /// What the function takes: the tuple itself, with a reference for each [`Borrowed`].
    type Given<'a>;
    /// Whether one of them is borrowed.
    const BORROWS: bool;

    /// Decodes the arguments in order from what the module wrote, then calls `call` with them.
    #[cfg(not(target_arch = "wasm32"))]
    fn decode_with<T>(input: &mut Reader<'_>, call: impl FnOnce(Self::Given<'_>) -> T) -> Result<T>;

    /// As [`ClosureArgs::decode_with`], from 64-bit slots, one per argument: the primitive closure path, on Android and
    /// Apple. `None` when an argument is not a primitive.
    #[cfg(not(target_arch = "wasm32"))]
    fn slots_with<T>(slots: &[i64; MAX_CLOSURE_ARGUMENTS], call: impl FnOnce(Self::Given<'_>) -> T) -> Option<T>;

    /// As [`ClosureArgs::decode_with`], from the JavaScript values of a call.
    #[cfg(target_arch = "wasm32")]
    fn pull_js_with<T>(input: &js_sys::Array, call: impl FnOnce(Self::Given<'_>) -> T) -> Result<T>;

    /// The JavaScript values of a call with `given`.
    #[cfg(target_arch = "wasm32")]
    fn push_js_given(given: &Self::Given<'_>, out: &js_sys::Array);
}

/// A future an [`crate::AsyncClosure`] returns. `Err` with [`crate::Error::cancelled`] cancels the module's side.
#[cfg(target_arch = "wasm32")]
pub type BoxFuture<R> = Pin<Box<dyn Future<Output = Result<R>> + 'static>>;
#[cfg(not(target_arch = "wasm32"))]
pub type BoxFuture<R> = Pin<Box<dyn Future<Output = Result<R>> + Send + 'static>>;

/// A Rust function that can stand for a closure taking `A` (a tuple of owned arguments) and returning `R`.
#[diagnostic::on_unimplemented(
    message = "this function can't stand for a closure of the arguments `{A}`",
    note = "a closure whose declaration borrows an argument (`&[u8]`, `&str`) is made with `Closure::borrowing`"
)]
pub trait Callable<A: ClosureArgs, R>: Send + Sync + 'static {
    fn call_with(&self, args: A::Given<'_>) -> R;
}

/// As [`Callable`], for a function that borrows arguments: it takes the reference for as long as the call lasts.
pub trait BorrowingCallable<A: ClosureArgs, R>: Send + Sync + 'static {
    fn call_borrowing(&self, args: A::Given<'_>) -> R;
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
        }
        impl<$($name: Argument),*> ClosureArgs for ($($name,)*) {
            type Given<'a> = ($($name::Given<'a>,)*);
            const BORROWS: bool = false $(|| $name::BORROWS)*;

            #[cfg(not(target_arch = "wasm32"))]
            #[allow(unused_variables, non_snake_case)]
            #[inline]
            fn decode_with<T>(input: &mut Reader<'_>, call: impl FnOnce(Self::Given<'_>) -> T) -> Result<T> {
                $(let mut $name = $name::hold(input)?;)*
                Ok(call(($($name::give(&mut $name),)*)))
            }
            #[cfg(not(target_arch = "wasm32"))]
            #[allow(unused_variables, unused_mut, non_snake_case)]
            #[inline]
            fn slots_with<T>(slots: &[i64; MAX_CLOSURE_ARGUMENTS], call: impl FnOnce(Self::Given<'_>) -> T) -> Option<T> {
                let mut slots = slots.iter();
                $(let mut $name = $name::hold_slot(*slots.next()?)?;)*
                Some(call(($($name::give(&mut $name),)*)))
            }
            #[cfg(target_arch = "wasm32")]
            #[allow(unused_variables, unused_mut, non_snake_case)]
            fn pull_js_with<T>(input: &js_sys::Array, call: impl FnOnce(Self::Given<'_>) -> T) -> Result<T> {
                let mut indices = 0u32..;
                $(let mut $name = $name::hold_js(&input.get(indices.next().unwrap_or_default()))?;)*
                Ok(call(($($name::give(&mut $name),)*)))
            }
            #[cfg(target_arch = "wasm32")]
            #[allow(unused_variables, non_snake_case)]
            fn push_js_given(given: &Self::Given<'_>, out: &js_sys::Array) {
                let ($($name,)*) = given;
                $(out.push(&$name::to_js($name));)*
            }
        }
        impl<F, R, $($name: Owned),*> Callable<($($name,)*), R> for F
        where
            F: Fn($($name),*) -> R + Send + Sync + 'static,
        {
            #[allow(non_snake_case)]
            #[inline]
            fn call_with(&self, ($($name,)*): <($($name,)*) as ClosureArgs>::Given<'_>) -> R {
                self($($name),*)
            }
        }
        impl<F, R, $($name: Argument),*> BorrowingCallable<($($name,)*), R> for F
        where
            F: for<'a> Fn($($name::Given<'a>),*) -> R + Send + Sync + 'static,
        {
            #[allow(non_snake_case)]
            #[inline]
            fn call_borrowing(&self, ($($name,)*): <($($name,)*) as ClosureArgs>::Given<'_>) -> R {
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

/// Encodes an async closure's arguments as plain JavaScript values.
#[cfg(target_arch = "wasm32")]
pub trait EncodeArgsJs {
    fn push_js(&self, out: &js_sys::Array) -> crate::Result<()>;
}

/// Decodes an async closure's arguments from plain JavaScript values.
#[cfg(target_arch = "wasm32")]
pub trait DecodeArgsJs: Sized {
    fn pull_js(input: &js_sys::Array) -> crate::Result<Self>;
}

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
