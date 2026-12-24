//! What one opened page holds of Rust, and Rust of it, on the page's thread. Closing it breaks every edge.
use super::call::ValueCall;
use super::nodes::{index, Node};
use super::objects::Kept;
use super::queue::{ticket, Queue, Wake};
use super::table::API;
use super::wire::{Failure, List, Written};
use crate::js::abi::{Handle, Owned, Raw, Span};
use crate::js::host::{Event, Guard};
use crate::js::keys::span_bytes;
use crate::js::{Member, Module};
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

/// What a call threw.
#[derive(Debug)]
pub(super) struct Raised {
    pub code: String,
    pub message: String,
    pub fields: Vec<(String, usize)>,
}

/// The page's side of a listener Rust holds.
pub(super) enum Listening {
    /// A function for each member.
    Functions(Vec<u64>),
    /// One function for all, which takes the member's name and its arguments: a generated web binding's.
    Named(u64, Vec<String>),
}

impl Listening {
    fn functions(&self) -> &[u64] {
        match self {
            Self::Functions(functions) => functions,
            Self::Named(function, _) => std::slice::from_ref(function),
        }
    }
}

pub(super) struct Scope {
    pub queue: Arc<Queue>,
    next: Cell<u64>,
    pub listeners: RefCell<HashMap<u64, Listening>>,
    /// Pending calls by the page's own numbers. Dropping one's value cancels its Rust future.
    pub promises: RefCell<HashMap<u64, Option<Guard>>>,
    pub objects: RefCell<HashMap<u64, Kept>>,
    /// The number of each kept object, by its address.
    pub places: RefCell<HashMap<usize, u64>>,
    /// The types of the objects the page has got.
    pub types: RefCell<HashMap<&'static str, &'static Module>>,
}

impl Scope {
    pub fn new(wake: Wake) -> Self {
        Self {
            queue: Queue::new(wake),
            next: Cell::new(1),
            listeners: RefCell::default(),
            promises: RefCell::default(),
            objects: RefCell::default(),
            places: RefCell::default(),
            types: RefCell::default(),
        }
    }

    /// Numbers are never used twice, so a late return cannot reach another object.
    pub fn next_id(&self) -> u64 {
        let id = self.next.get();
        self.next.set(id + 1);
        id
    }

    /// Whether `id` was given to something once.
    pub fn had(&self, id: u64) -> bool {
        (1..self.next.get()).contains(&id)
    }

    /// Runs `member` and tells what came of it.
    pub fn run(&self, member: &'static Member, call: &mut ValueCall<'_>, promise: Option<u64>) -> Outcome {
        if member.is_async() {
            let Some(promise) = promise else {
                call.throw("ERR_REXC_ASYNC", format!("'{}' answers later: call it with a promise", member.name()));
                return Outcome::Threw;
            };
            call.target = promise;
            self.promises.borrow_mut().insert(promise, None);
        }
        let result = unsafe { (member.invoke)(&API, call.raw()) };
        let outcome = outcome(call, result, "incompatible Rexc JS table");
        if call.started && matches!(outcome, Outcome::Returned(_)) {
            return Outcome::Pending;
        }
        if member.is_async() {
            let cancelled = self.promises.borrow_mut().remove(&call.target);
            drop(cancelled);
        }
        outcome
    }

    /// What the page has to do for `event`, as JSON.
    pub fn deliver(&self, event: &mut Event) -> Option<String> {
        let Some(job) = event.job.take() else {
            let listening = self.listeners.borrow_mut().remove(&event.id)?;
            return write(&Released { release: listening.functions() });
        };
        if !event.listener && !self.promises.borrow().contains_key(&event.id) {
            event.job = Some(job);
            return None;
        }
        let mut call = ValueCall::new(self);
        call.target = event.id;
        call.method = event.method;
        let result = unsafe { (job.run)(job.payload.data, &API, call.raw()) };
        let outcome = outcome(&mut call, result, "invalid Rexc result");
        if event.listener {
            return match outcome {
                Outcome::Threw => write(&Delivery { call: &call, outcome, settle: None }),
                _ => {
                    let (function, args) = call.notified.take()?;
                    write(&Notification { call: &call, function, args: &args })
                }
            };
        }
        let settled = self.promises.borrow_mut().remove(&event.id);
        drop(settled);
        write(&Delivery { call: &call, outcome, settle: Some(event.id) })
    }

    /// The page goes away: its futures are cancelled, its objects released and its listeners dropped.
    pub fn close(&self) {
        self.queue.close();
        let promises = std::mem::take(&mut *self.promises.borrow_mut());
        let objects = std::mem::take(&mut *self.objects.borrow_mut());
        self.listeners.borrow_mut().clear();
        self.places.borrow_mut().clear();
        // Dropping these runs the app's code, which may post to this scope again.
        let _ = catch_unwind(AssertUnwindSafe(|| drop(promises)));
        for (_, object) in objects {
            let _ = catch_unwind(AssertUnwindSafe(|| drop(object)));
        }
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        self.close();
    }
}

fn outcome(call: &mut ValueCall<'_>, result: Handle, broken: &str) -> Outcome {
    match index(result) {
        _ if call.raised.is_some() => Outcome::Threw,
        Some(value) => Outcome::Returned(value),
        None => {
            call.throw("ERR_REXC_ABI", broken.to_owned());
            Outcome::Threw
        }
    }
}

pub(super) enum Outcome {
    Returned(usize),
    Threw,
    Pending,
}

/// What came of a call, for the page.
pub(super) struct Delivery<'a> {
    pub call: &'a ValueCall<'a>,
    pub outcome: Outcome,
    /// The promise it settles, when it is not the answer to a call.
    pub settle: Option<u64>,
}

impl Serialize for Delivery<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let Self { call, outcome, settle } = self;
        let mut map = to.serialize_map(None)?;
        if let Some(promise) = settle {
            map.serialize_entry("settle", promise)?;
        }
        match (outcome, &call.raised) {
            (Outcome::Returned(value), _) => map.serialize_entry("value", &Written(&call.nodes, *value))?,
            (Outcome::Threw, Some(raised)) => map.serialize_entry("error", &Failure(&call.nodes, raised))?,
            (Outcome::Threw, None) | (Outcome::Pending, _) => map.serialize_entry("pending", &true)?,
        }
        if !call.held.is_empty() {
            map.serialize_entry("held", &call.held)?;
        }
        types(&mut map, call)?;
        map.end()
    }
}

/// One of the page's functions to call.
struct Notification<'a> {
    call: &'a ValueCall<'a>,
    function: u64,
    args: &'a [usize],
}

impl Serialize for Notification<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut map = to.serialize_map(None)?;
        map.serialize_entry("notify", &self.function)?;
        map.serialize_entry("args", &List(&self.call.nodes, self.args))?;
        types(&mut map, self.call)?;
        map.end()
    }
}

/// Functions of the page that Rust holds no longer.
#[derive(Serialize)]
struct Released<'a> {
    release: &'a [u64],
}

fn types<M: SerializeMap>(map: &mut M, call: &ValueCall<'_>) -> Result<(), M::Error> {
    if call.types.is_empty() {
        return Ok(());
    }
    map.serialize_entry("types", &call.types.iter().map(|module| Described(module)).collect::<Vec<_>>())
}

/// A module or a type of objects, for the page's wrappers.
pub(super) struct Described(pub &'static Module);

impl Serialize for Described {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Described {
            name: &'static str,
            arity: u32,
            is_async: bool,
            is_getter: bool,
        }
        let members = self.0.members().iter().map(|member| Described {
            name: member.name(),
            arity: member.arity,
            is_async: member.is_async(),
            is_getter: member.is_getter(),
        });
        let mut map = to.serialize_map(Some(3))?;
        map.serialize_entry("name", self.0.name())?;
        map.serialize_entry("fingerprint", &format!("{:016x}", (self.0.fingerprint)()))?;
        map.serialize_entry("members", &members.collect::<Vec<_>>())?;
        map.end()
    }
}

pub(super) fn write(message: &impl Serialize) -> Option<String> {
    serde_json::to_string(message).ok()
}

/// # Safety
/// `raw` must be a live call, and `names` must point to `count` spans.
pub(super) unsafe extern "C" fn listen(raw: Raw, h: Handle, names: *const Span, count: usize) -> Raw {
    let c = ValueCall::from(raw);
    let function = |node: &Node| match node {
        Node::Function(id) => Some(*id),
        _ => None,
    };
    let listening = match c.nodes.get(h) {
        // What the page answered as `rexcWebRetainClosure`.
        Node::Number(id) if c.numbered && *id >= 1.0 && id.fract() == 0.0 => {
            let member = |index| String::from_utf8_lossy(span_bytes(*names.add(index))).into_owned();
            Some(Listening::Named(*id as u64, (0..count).map(member).collect()))
        }
        node if count == 1 => function(node).map(|id| Listening::Functions(vec![id])),
        Node::Object(fields) => (0..count)
            .map(|index| {
                let name = span_bytes(*names.add(index));
                let (_, value) = fields.iter().find(|(key, _)| key.as_bytes() == name)?;
                function(c.nodes.at(*value))
            })
            .collect::<Option<_>>()
            .map(Listening::Functions),
        _ => None,
    };
    let Some(listening) = listening else { return std::ptr::null_mut() };
    c.held.extend(listening.functions());
    let id = c.scope.next_id();
    c.scope.listeners.borrow_mut().insert(id, listening);
    ticket(c, id, true)
}

/// # Safety
/// `raw` must be a delivery to a held listener, and `handles` must point to `count` values of this call.
pub(super) unsafe extern "C" fn notify(raw: Raw, handles: *const Handle, count: usize) -> bool {
    let c = ValueCall::from(raw);
    let args: Option<Vec<usize>> = (0..count).map(|at| index(*handles.add(at))).collect();
    let Some(args) = args else { return false };
    let method = c.method as usize;
    c.notified = match c.scope.listeners.borrow().get(&c.target) {
        Some(Listening::Functions(functions)) => functions.get(method).map(|function| (*function, args)),
        Some(Listening::Named(function, members)) => members.get(method).map(|member| {
            let member = c.nodes.add(Node::Text(member.clone()));
            let args = c.nodes.add(Node::List(args));
            (*function, vec![c.nodes.add(Node::List(vec![member, args]))])
        }),
        None => None,
    };
    c.notified.is_some()
}

/// # Safety
/// `raw` must be the live call of an async member.
pub(super) unsafe extern "C" fn start(raw: Raw, cancel: Owned) -> Raw {
    let cancel = Guard::from(cancel);
    let c = ValueCall::from(raw);
    c.started = true;
    let mut promises = c.scope.promises.borrow_mut();
    let Some(pending) = promises.get_mut(&c.target) else { return std::ptr::null_mut() };
    *pending = Some(cancel);
    drop(promises);
    ticket(c, c.target, false)
}
