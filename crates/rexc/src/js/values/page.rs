//! One web view's calls to Rust, and Rust's to it.
use super::call::ValueCall;
use super::queue::Wake;
use super::scope::{write, Delivery, Described, Outcome, Scope};
use crate::js::abi::VERSION;
use crate::js::{Member, Module};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// How many events a script gets at once: a burst does not hold up the page's thread.
const BATCH: usize = 1024;

/// What a page asks of Rust.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request {
    /// The page's script starts, again after a reload: what the one before it held is let go.
    Open,
    Call {
        module: String,
        member: String,
        args: Vec<Value>,
        /// The number under which the page waits for an async member.
        #[serde(default)]
        promise: Option<u64>,
        /// The page names Rust objects by their bare number.
        #[serde(default)]
        numbered: bool,
    },
    /// The page waits no longer for the promise.
    Abort { promise: u64 },
    /// The page is done with a reference to each of these objects.
    Return { objects: Vec<u64> },
}

/// How much a page and Rust hold of each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holds {
    pub listeners: usize,
    pub promises: usize,
    pub objects: usize,
}

/// The Rust modules one page may call, on the thread that owns its web view.
///
/// The host **never waits for the page**: the page's script stands still during a call, so an answer that waited for it
/// would hang both. [`Page::answer`] returns what is there; what comes later goes through [`Page::take`].
///
/// A page can call every module it is given, so let only pages of the app's own reach [`Page::answer`].
pub struct Page {
    modules: Vec<&'static Module>,
    wake: Wake,
    scope: RefCell<Option<Rc<Scope>>>,
}

impl Page {
    /// A page that may call `modules`. `wake` runs, on any thread, when there is something to [`take`](Page::take): it
    /// asks the page's thread to do so and returns.
    pub fn new(modules: &[&'static Module], wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        for (index, module) in modules.iter().enumerate() {
            if module.size < std::mem::size_of::<Module>() as u32 || module.version != VERSION {
                return Err(Error::new("ERR_REXC_ABI", "incompatible Rexc JS descriptor"));
            }
            if modules[..index].iter().any(|other| other.name() == module.name()) {
                return Err(Error::new("ERR_REXC_DUPLICATE", format!("duplicate Rust module '{}'", module.name())));
            }
        }
        Ok(Self { modules: modules.to_vec(), wake: Arc::new(wake), scope: RefCell::default() })
    }

    /// Answers one call of the page's script.
    pub fn answer(&self, request: &str) -> String {
        let answer = match serde_json::from_str(request) {
            Ok(Request::Open) => {
                self.close();
                self.scope.replace(Some(Rc::new(Scope::new(Arc::clone(&self.wake)))));
                write(&Opened { modules: self.modules.iter().map(|module| Described(module)).collect() })
            }
            Ok(request) => match self.scope() {
                Some(scope) => self.act(&scope, request),
                None => refusal("ERR_REXC_CLOSED", "Rexc runtime closed"),
            },
            Err(error) => refusal("ERR_REXC_JS", &format!("not a call of a Rexc page: {error}")),
        };
        answer.unwrap_or_else(|| r#"{"error":{"code":"ERR_REXC_JS","message":"the answer is not JSON","fields":{}}}"#.into())
    }

    /// What Rust has for the page since the last time: the JSON text to pass to its `receive`, if there is something.
    pub fn take(&self) -> Option<String> {
        let scope = self.scope()?;
        let events: Vec<String> =
            scope.queue.take(BATCH).iter_mut().filter_map(|event| scope.deliver(event)).collect();
        (!events.is_empty()).then(|| format!("[{}]", events.join(",")))
    }

    /// The page is gone, or about to load again: cancels its calls, drops its listeners and releases its objects.
    pub fn close(&self) {
        let scope = self.scope.take();
        if let Some(scope) = scope {
            scope.close();
        }
    }

    pub fn holds(&self) -> Holds {
        self.scope().map_or_else(Holds::default, |scope| Holds {
            listeners: scope.listeners.borrow().len(),
            promises: scope.promises.borrow().len(),
            objects: scope.objects.borrow().len(),
        })
    }

    fn scope(&self) -> Option<Rc<Scope>> {
        self.scope.borrow().clone()
    }

    fn act(&self, scope: &Scope, request: Request) -> Option<String> {
        match request {
            Request::Open => None,
            Request::Call { module, member, args, promise, numbered } => {
                let mut call = ValueCall::new(scope);
                call.numbered = numbered;
                let outcome = self.call(&mut call, &module, &member, args, promise);
                write(&Delivery { call: &call, outcome, settle: None })
            }
            Request::Abort { promise } => {
                let cancelled = scope.promises.borrow_mut().remove(&promise);
                drop(cancelled);
                write(&Done {})
            }
            Request::Return { objects } => {
                for id in objects {
                    scope.return_object(id);
                }
                write(&Done {})
            }
        }
    }

    fn call(
        &self,
        call: &mut ValueCall<'_>,
        module: &str,
        member: &str,
        args: Vec<Value>,
        promise: Option<u64>,
    ) -> Outcome {
        for arg in args {
            match call.nodes.read(arg) {
                Ok(arg) => call.args.push(arg),
                Err(what) => {
                    call.throw("ERR_REXC_JS", format!("{module}.{member}: an argument is not {what}"));
                    return Outcome::Threw;
                }
            }
        }
        match self.member(call, module, member) {
            Ok(member) => call.scope.run(member, call, promise),
            Err(error) => {
                call.throw(&error.code, error.message.to_string());
                Outcome::Threw
            }
        }
    }

    /// The member of a module, or of a type of objects, whose first argument is the object.
    fn member(&self, call: &mut ValueCall<'_>, module: &str, member: &str) -> Result<&'static Member> {
        let descriptor = match self.modules.iter().find(|known| known.name() == module) {
            Some(descriptor) => *descriptor,
            None => {
                let descriptor = call.scope.types.borrow().get(module).copied().ok_or_else(|| {
                    Error::new("ERR_REXC_NO_MODULE", format!("no Rust module '{module}' is registered"))
                })?;
                call.receiver = (!call.args.is_empty()).then(|| call.args.remove(0));
                descriptor
            }
        };
        descriptor.members().iter().find(|known| known.name() == member).ok_or_else(|| {
            Error::new("ERR_REXC_NO_MEMBER", format!("Rust module '{module}' has no member '{member}'"))
        })
    }
}

#[derive(Serialize)]
struct Opened {
    modules: Vec<Described>,
}

#[derive(Serialize)]
struct Done {}

fn refusal(code: &str, message: &str) -> Option<String> {
    #[derive(Serialize)]
    struct Refusal<'a> {
        error: Reason<'a>,
    }
    #[derive(Serialize)]
    struct Reason<'a> {
        code: &'a str,
        message: &'a str,
        fields: Done,
    }
    write(&Refusal { error: Reason { code, message, fields: Done {} } })
}
