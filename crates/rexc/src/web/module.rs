use crate::Result;

#[cfg(target_arch = "wasm32")]
use super::interop::platform_invoke_js;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsValue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Function,
    Getter,
    Setter,
    Event,
}

#[derive(Clone)]
pub struct Module {
    name: String,
}

impl Module {
    pub fn bind_module(name: &str) -> Result<Self> {
        Ok(Module { name: name.to_string() })
    }

    pub fn bind(
        &self,
        kind: Kind,
        member: &str,
        _text: &str,
        _abi: Option<()>,
        closure_args: &'static [u8],
    ) -> Result<Function> {
        Ok(Function {
            entry: Entry {
                module: self.name.clone(),
                member: member.to_string(),
                kind,
                closure_args,
            },
        })
    }

    /// Subscribes from Rust to an event; keeps JS observing hooks aligned with `addListener`.
    #[cfg(target_arch = "wasm32")]
    pub fn subscribe<T, F>(&self, event: &str, handler: F) -> Result<super::Subscription>
    where
        T: super::JsArg + Send + 'static,
        F: Fn(crate::Result<T>) + Send + Sync + 'static,
    {
        super::events::subscribe(&self.name, event, handler)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn subscribe<T, F>(&self, event: &str, handler: F) -> Result<super::Subscription>
    where
        T: crate::codec::Decode + Send + 'static,
        F: Fn(crate::Result<T>) + Send + Sync + 'static,
    {
        super::events::subscribe(&self.name, event, handler)
    }
}

#[derive(Clone)]
struct Entry {
    module: String,
    member: String,
    kind: Kind,
    closure_args: &'static [u8],
}

impl Entry {
    #[cfg(target_arch = "wasm32")]
    fn call_js(&self, args: JsValue) -> Result<JsValue> {
        platform_invoke_js(&self.module, &self.member, &args)
    }
}

#[derive(Clone)]
pub struct Function {
    entry: Entry,
}

impl Function {
    #[cfg(target_arch = "wasm32")]
    pub fn invoke_js(&self, args: JsValue) -> Result<JsValue> {
        self.entry.call_js(args)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn invoke_js_async(&self, args: JsValue) -> super::AsyncCall<JsValue> {
        let module = self.entry.module.clone();
        let member = self.entry.member.clone();
        let closure_args = self.entry.closure_args;
        super::AsyncCall::spawn(async move {
            super::export::web_invoke_async_with_closures(&module, &member, args, closure_args).await
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn invoke_buffer(&self, _args: &[u8]) -> Result<Vec<u8>> {
        Err(crate::Error::new(
            "ERR_REXC_UNSUPPORTED_PLATFORM",
            "web platform invoke needs wasm32",
        ))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn invoke_buffer(&self, _args: &[u8]) -> Result<Vec<u8>> {
        Err(crate::Error::new(
            "ERR_REXC_UNSUPPORTED_PLATFORM",
            "web platform byte invoke was removed; use invoke_js",
        ))
    }
}

#[derive(Default)]
pub struct Host;

impl Host {
    pub fn module(&self, name: &str) -> Result<Module> {
        Module::bind_module(name)
    }
}

pub struct HostCache<M> {
    cache: std::sync::OnceLock<std::sync::Arc<M>>,
}

impl<M> HostCache<M> {
    pub const fn new() -> Self {
        HostCache { cache: std::sync::OnceLock::new() }
    }

    pub fn get<F>(&self, bind: F) -> Result<std::sync::Arc<M>>
    where
        F: FnOnce(&Host) -> Result<M>,
    {
        if let Some(cached) = self.cache.get() {
            return Ok(cached.clone());
        }
        static HOST: Host = Host;
        let bound = std::sync::Arc::new(bind(&HOST)?);
        let _ = self.cache.set(bound.clone());
        Ok(bound)
    }
}