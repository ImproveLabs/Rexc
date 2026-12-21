//! Async calls, buffers, closures and subscriptions on wasm web.

use crate::closure::{BoxFuture, Callable};
use crate::codec::{Decode, Encode, Reader, Writer};
use crate::{Error, ErrorKind, Result};
use std::cell::UnsafeCell;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_futures::spawn_local;

/// A buffer whose clones share one 8-aligned allocation, as on Quest and Apple: Rust code lends it to several owners
/// and views it through [`Region`] (`RegionExt::bytes`, `view`). JavaScript still gets a copy where one crosses
/// (see REXC.md): the browser has no other side that writes into this memory.
pub struct RexcBuffer {
    block: Arc<Block>,
}

struct Block {
    words: Box<[UnsafeCell<u64>]>,
    len: usize,
    layout: Mutex<Option<String>>,
}

// SAFETY: the region contract (rexc_buffer) governs access to the shared words; wasm32-unknown-unknown has one thread.
unsafe impl Send for Block {}
unsafe impl Sync for Block {}

impl RexcBuffer {
    pub fn allocate(len: usize) -> Result<Self> {
        if len > rexc_buffer::MAX_SIZE {
            return Err(Error::new("ERR_REXC_OUT_OF_MEMORY", format!("no memory for a RexcBuffer of {len} bytes")));
        }
        let words = (0..len.div_ceil(8)).map(|_| UnsafeCell::new(0u64)).collect();
        Ok(RexcBuffer { block: Arc::new(Block { words, len, layout: Mutex::new(None) }) })
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        let mut buffer = RexcBuffer::allocate(bytes.len()).expect("a Vec fits a RexcBuffer");
        buffer.as_mut_slice().copy_from_slice(&bytes);
        buffer
    }

    pub fn len(&self) -> usize {
        self.block.len
    }

    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: `len` bytes of the block's words, alive while `self` lives.
        unsafe { std::slice::from_raw_parts(rexc_buffer::Region::as_ptr(self), self.block.len) }
    }

    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: as `as_slice`; the region contract makes the caller's writes exclusive.
        unsafe { std::slice::from_raw_parts_mut(rexc_buffer::Region::as_ptr(self), self.block.len) }
    }
}

impl Clone for RexcBuffer {
    fn clone(&self) -> Self {
        RexcBuffer { block: Arc::clone(&self.block) }
    }
}

// SAFETY: the words never move or free while any clone lives, and are 8-aligned.
unsafe impl rexc_buffer::Region for RexcBuffer {
    fn as_ptr(&self) -> *mut u8 {
        self.block.words.as_ptr() as *mut u8
    }

    fn len(&self) -> usize {
        self.block.len
    }

    fn record_layout(&self, canonical: &str) -> rexc_buffer::Recorded {
        let mut recorded = self.block.layout.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match recorded.as_deref() {
            None => {
                *recorded = Some(canonical.to_owned());
                rexc_buffer::Recorded::Same
            }
            Some(held) if held == canonical => rexc_buffer::Recorded::Same,
            Some(held) => rexc_buffer::Recorded::Other(held.to_owned()),
        }
    }

    fn other_side(&self) -> &'static str {
        "the web side"
    }
}

impl Encode for RexcBuffer {
    fn encode(&self, writer: &mut Writer) {
        self.as_slice().to_vec().encode(writer);
    }
}

#[cfg(target_arch = "wasm32")]
impl super::JsArg for RexcBuffer {
    fn from_js(value: &wasm_bindgen::JsValue) -> Result<Self> {
        Ok(RexcBuffer::from_bytes(super::js_wire::read_bytes(value)?))
    }

    fn to_js_value(&self) -> wasm_bindgen::JsValue {
        super::js_wire::write_bytes(self.as_slice())
    }
}

impl Decode for RexcBuffer {
    fn decode(reader: &mut Reader<'_>) -> Result<Self> {
        Ok(RexcBuffer::from_bytes(Vec::<u8>::decode(reader)?))
    }
}

/// A platform object a module handed over, or Rust hands to one: on the web a JavaScript object (a canvas, an
/// OffscreenCanvas, a VideoFrame, a MediaStreamTrack), passed through unchanged. Not shared memory (see `RexcBuffer`).
#[derive(Clone)]
pub struct SharedRef {
    #[cfg(target_arch = "wasm32")]
    value: wasm_bindgen::JsValue,
}

#[cfg(target_arch = "wasm32")]
impl SharedRef {
    pub fn as_js(&self) -> &wasm_bindgen::JsValue {
        &self.value
    }
}

#[cfg(target_arch = "wasm32")]
impl From<wasm_bindgen::JsValue> for SharedRef {
    fn from(value: wasm_bindgen::JsValue) -> Self {
        SharedRef { value }
    }
}

#[cfg(target_arch = "wasm32")]
impl super::JsArg for SharedRef {
    fn from_js(value: &wasm_bindgen::JsValue) -> Result<Self> {
        Ok(SharedRef { value: value.clone() })
    }

    fn to_js_value(&self) -> wasm_bindgen::JsValue {
        self.value.clone()
    }
}

pub struct Subscription(Option<Box<dyn FnOnce() + Send>>);

impl Subscription {
    pub fn from_fn(callback: impl FnOnce() + Send + 'static) -> Self {
        Subscription(Some(Box::new(callback)))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(callback) = self.0.take() {
            callback();
        }
    }
}

struct SharedState<T> {
    outcome: Option<Result<T>>,
    waker: Option<Waker>,
}

pub struct AsyncCall<T> {
    shared: Option<Arc<Mutex<SharedState<T>>>>,
    local: Option<Pin<Box<dyn Future<Output = Result<T>> + 'static>>>,
}

impl<T> AsyncCall<T> {
    pub fn failed(error: Error) -> Self {
        Self::ready(Err(error))
    }

    pub fn ready(result: Result<T>) -> Self {
        AsyncCall {
            shared: Some(Arc::new(Mutex::new(SharedState { outcome: Some(result), waker: None }))),
            local: None,
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn from_local_future(future: impl Future<Output = Result<T>> + 'static) -> Self {
        AsyncCall { shared: None, local: Some(Box::pin(future)) }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn spawn<F>(future: F) -> Self
    where
        F: Future<Output = Result<T>> + 'static,
        T: 'static,
    {
        let shared = Arc::new(Mutex::new(SharedState { outcome: None, waker: None }));
        let task = shared.clone();
        spawn_local(async move {
            let outcome = future.await;
            let waker = {
                let mut state = task.lock().expect("async state");
                state.outcome = Some(outcome);
                state.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        });
        AsyncCall { shared: Some(shared), local: None }
    }
}

impl<T: 'static> Future for AsyncCall<T> {
    type Output = Result<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if let Some(local) = &mut this.local {
            return local.as_mut().poll(cx);
        }
        let shared = this.shared.as_ref().expect("async state");
        let mut state = shared.lock().expect("async state");
        if let Some(outcome) = state.outcome.take() {
            return Poll::Ready(outcome);
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

#[cold]
fn closure_dropped() -> Error {
    Error::with_kind(
        ErrorKind::ClosureDropped,
        "ERR_REXC_CLOSURE_DROPPED",
        "the Rust closure was dropped by its owner",
    )
}

struct ClosureState<A, R> {
    id: u64,
    #[cfg(target_arch = "wasm32")]
    rust_sync_id: AtomicU64,
    revoked: AtomicBool,
    body: Option<Arc<dyn Fn(A) -> Result<R> + Send + Sync>>,
}

impl<A, R> ClosureState<A, R> {
    fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
        #[cfg(target_arch = "wasm32")]
        {
            let rust_id = self.rust_sync_id.swap(0, Ordering::AcqRel);
            if rust_id != 0 {
                super::closures::unregister_rust_sync(rust_id);
            }
        }
    }

    fn is_revoked(&self) -> bool {
        self.revoked.load(Ordering::Acquire)
    }
}

impl<A, R> Drop for ClosureState<A, R> {
    fn drop(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            if self.id != 0 && self.id <= u32::MAX as u64 {
                super::interop::release_js_closure(self.id as u32);
            }
            let rust_id = self.rust_sync_id.swap(0, Ordering::AcqRel);
            if rust_id != 0 {
                super::closures::unregister_rust_sync(rust_id);
            }
        }
    }
}

/// JavaScript ↔ Rust closure handle.
pub struct Closure<A, R> {
    state: Arc<ClosureState<A, R>>,
    _types: PhantomData<fn(A) -> R>,
}

impl<A, R> Closure<A, R> {
    pub fn from_id(id: u64) -> Self {
        Closure {
            state: Arc::new(ClosureState {
                id,
                #[cfg(target_arch = "wasm32")]
                rust_sync_id: AtomicU64::new(0),
                revoked: AtomicBool::new(false),
                body: None,
            }),
            _types: PhantomData,
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn from_js_and_rust_sync(
        js_id: u64,
        rust_sync_id: u64,
        body: Arc<dyn Fn(A) -> Result<R> + Send + Sync>,
    ) -> Self {
        Closure {
            state: Arc::new(ClosureState {
                id: js_id,
                rust_sync_id: AtomicU64::new(rust_sync_id),
                revoked: AtomicBool::new(false),
                body: Some(body),
            }),
            _types: PhantomData,
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn js_id(&self) -> i32 {
        i32::try_from(self.state.id).unwrap_or(i32::MAX)
    }

    pub fn detach(self) {
        std::mem::forget(self);
    }

    pub fn revoke(&self) {
        self.state.revoke();
    }

    pub fn hold(&self) -> HeldClosure<A, R> {
        HeldClosure { state: self.state.clone(), _types: PhantomData }
    }
}

impl<A, R> Drop for Closure<A, R> {
    fn drop(&mut self) {
        self.state.revoke();
    }
}

fn call_sync_state<A: crate::closure::EncodeArgsJs, R: super::JsArg + 'static>(
    state: &ClosureState<A, R>,
    arguments: A,
) -> Result<R> {
    if state.is_revoked() {
        return Err(closure_dropped());
    }
    if let Some(body) = &state.body {
        return body(arguments);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let arr = js_sys::Array::new();
        arguments.push_js(&arr)?;
        let packed = if arr.length() == 1 { arr.get(0) } else { arr.into() };
        let value = super::interop::call_js_closure_sync(state.id, packed)?;
        return <R as super::JsArg>::from_js(&value);
    }
    #[cfg(not(target_arch = "wasm32"))]
    Err(Error::new("ERR_REXC_UNSUPPORTED_PLATFORM", "web closures need wasm32"))
}

impl<A: crate::closure::EncodeArgsJs + crate::closure::DecodeArgsJs + 'static, R: super::JsArg + 'static> Closure<A, R> {
    #[cfg(target_arch = "wasm32")]
    pub fn new<F: Callable<A, R>>(function: F) -> Self {
        super::closures::rust_closure_new(move |arguments| Ok(function.call_with(arguments)))
    }

    /// A closure from a Rust function that can fail: its error is what the JavaScript function throws.
    #[cfg(target_arch = "wasm32")]
    pub fn try_new<F: Callable<A, Result<R>>>(function: F) -> Self {
        super::closures::rust_closure_new(move |arguments| function.call_with(arguments))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn new<F: Callable<A, R>>(_function: F) -> Self {
        panic!("web Closure::new needs wasm32");
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn try_new<F: Callable<A, Result<R>>>(_function: F) -> Self {
        panic!("web Closure::try_new needs wasm32");
    }

    pub fn call(&self, arguments: A) -> Result<R> {
        call_sync_state(&self.state, arguments)
    }
}

impl<A, R> Encode for Closure<A, R> {
    fn encode(&self, writer: &mut Writer) {
        let id = i32::try_from(self.state.id).unwrap_or(i32::MAX);
        id.encode(writer);
    }
}

impl<A, R> Decode for Closure<A, R> {
    fn decode(reader: &mut Reader<'_>) -> Result<Self> {
        Ok(Closure::from_id(i32::decode(reader)? as u64))
    }
}

pub struct HeldClosure<A, R> {
    state: Arc<ClosureState<A, R>>,
    _types: PhantomData<fn(A) -> R>,
}

impl<A, R> HeldClosure<A, R> {
    pub fn is_revoked(&self) -> bool {
        self.state.is_revoked()
    }
}

impl<A: crate::closure::EncodeArgsJs, R: super::JsArg + 'static> HeldClosure<A, R> {
    pub fn call(&self, arguments: A) -> Result<R> {
        call_sync_state(&self.state, arguments)
    }
}

impl<A, R> Clone for HeldClosure<A, R> {
    fn clone(&self) -> Self {
        HeldClosure { state: self.state.clone(), _types: PhantomData }
    }
}

struct AsyncClosureState<A, R> {
    id: u64,
    revoked: Arc<AtomicBool>,
    body: Option<Arc<dyn Fn(A) -> BoxFuture<R> + Send + Sync>>,
}

pub struct AsyncClosure<A, R> {
    state: Arc<AsyncClosureState<A, R>>,
    _types: PhantomData<fn(A) -> R>,
}

impl<A, R> AsyncClosure<A, R> {
    pub fn detach(self) {
        std::mem::forget(self);
    }

    pub fn revoke(&self) {
        self.state.revoked.store(true, Ordering::Release);
    }

    pub fn hold(&self) -> HeldAsyncClosure<A, R> {
        HeldAsyncClosure { state: self.state.clone(), _types: PhantomData }
    }
}

impl<A: crate::closure::EncodeArgsJs + crate::closure::DecodeArgsJs + 'static, R: super::JsArg + Send + 'static> AsyncClosure<A, R> {
    /// An async closure from a Rust async function of the closure's arguments: a JavaScript function that returns a
    /// Promise settling with the future's result or error. It lives as long as the page, as a detached closure does.
    #[cfg(target_arch = "wasm32")]
    pub fn new<F: crate::closure::AsyncCallable<A, R>>(function: F) -> Self {
        use wasm_bindgen::JsCast;
        let body: Arc<dyn Fn(A) -> BoxFuture<R> + Send + Sync> =
            Arc::new(move |arguments| function.start_with(arguments));
        let revoked = Arc::new(AtomicBool::new(false));
        let callback_revoked = revoked.clone();
        let callback_body = body.clone();
        let callback = wasm_bindgen::closure::Closure::<dyn Fn(wasm_bindgen::JsValue) -> js_sys::Promise>::new(
            move |packed: wasm_bindgen::JsValue| {
                if callback_revoked.load(Ordering::Acquire) {
                    return js_sys::Promise::reject(&super::js_error::error_to_js(closure_dropped()));
                }
                let array = if packed.is_instance_of::<js_sys::Array>() {
                    js_sys::Array::from(&packed)
                } else {
                    let array = js_sys::Array::new();
                    array.push(&packed);
                    array
                };
                let callback_body = callback_body.clone();
                wasm_bindgen_futures::future_to_promise(async move {
                    let arguments = A::pull_js(&array).map_err(super::js_error::error_to_js)?;
                    callback_body(arguments)
                        .await
                        .map(R::into_js)
                        .map_err(super::js_error::error_to_js)
                })
            },
        );
        let id = super::interop::retain_js_closure(callback.as_ref().unchecked_ref()) as u64;
        callback.forget();
        AsyncClosure {
            state: Arc::new(AsyncClosureState {
                id,
                revoked,
                body: Some(body),
            }),
            _types: PhantomData,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn new<F: crate::closure::AsyncCallable<A, R>>(_function: F) -> Self {
        panic!("web AsyncClosure::new needs wasm32");
    }
}

fn call_async_state<A: crate::closure::EncodeArgsJs + 'static, R: super::JsArg + Send + 'static>(
    state: &Arc<AsyncClosureState<A, R>>,
    arguments: A,
) -> BoxFuture<R> {
    if state.revoked.load(Ordering::Acquire) {
        return Box::pin(std::future::ready(Err(closure_dropped())));
    }
    if let Some(body) = &state.body {
        return body(arguments);
    }
    let id = state.id;
    Box::pin(async move {
        #[cfg(target_arch = "wasm32")]
        {
            let arr = js_sys::Array::new();
            arguments.push_js(&arr)?;
            let packed = if arr.length() == 1 { arr.get(0) } else { arr.into() };
            let value = super::interop::call_js_closure_async(id, packed).await?;
            return <R as super::JsArg>::from_js(&value);
        }
        #[cfg(not(target_arch = "wasm32"))]
        Err(Error::new("ERR_REXC_UNSUPPORTED_PLATFORM", "web closures need wasm32"))
    })
}

impl<A: crate::closure::EncodeArgsJs + 'static, R: super::JsArg + Send + 'static> AsyncClosure<A, R> {
    pub fn call(&self, arguments: A) -> BoxFuture<R> {
        call_async_state(&self.state, arguments)
    }
}

pub struct HeldAsyncClosure<A, R> {
    state: Arc<AsyncClosureState<A, R>>,
    _types: PhantomData<fn(A) -> R>,
}

impl<A, R> HeldAsyncClosure<A, R> {
    pub fn is_revoked(&self) -> bool {
        self.state.revoked.load(Ordering::Acquire)
    }
}

impl<A: crate::closure::EncodeArgsJs + 'static, R: super::JsArg + Send + 'static> HeldAsyncClosure<A, R> {
    pub fn call(&self, arguments: A) -> BoxFuture<R> {
        call_async_state(&self.state, arguments)
    }
}

impl<A, R> Clone for HeldAsyncClosure<A, R> {
    fn clone(&self) -> Self {
        HeldAsyncClosure { state: self.state.clone(), _types: PhantomData }
    }
}

#[cfg(target_arch = "wasm32")]
pub async fn invoke_async(module: &str, member: &str, args: wasm_bindgen::JsValue) -> Result<wasm_bindgen::JsValue> {
    use super::export::web_invoke_async_inner;
    use wasm_bindgen_futures::JsFuture;
    JsFuture::from(web_invoke_async_inner(module, member, args))
        .await
        .map_err(|error| Error::new("ERR_REXC_WEB_ASYNC", format!("{error:?}")))
}