//! RexcJsCall over values: the scope, the arguments and what came of one invocation.
use super::nodes::{Node, Nodes};
use super::scope::{Raised, Scope};
use crate::js::abi::{Handle, Raw};
use crate::js::Module;

pub(super) struct ValueCall<'a> {
    pub scope: &'a Scope,
    pub nodes: Nodes,
    pub args: Vec<usize>,
    pub receiver: Option<usize>,
    /// The promise a call answers, or the listener a delivery is for.
    pub target: u64,
    pub method: u32,
    pub started: bool,
    /// The page names Rust objects by their bare number (`rexcWebObjectHandle`).
    pub numbered: bool,
    pub raised: Option<Raised>,
    /// The page's function a delivery calls, with its arguments.
    pub notified: Option<(u64, Vec<usize>)>,
    /// The page's functions this call gave Rust to keep, once for each listener.
    pub held: Vec<u64>,
    /// Types of Rust objects the page has not seen before.
    pub types: Vec<&'static Module>,
}

impl<'a> ValueCall<'a> {
    pub fn new(scope: &'a Scope) -> Self {
        Self {
            scope,
            nodes: Nodes::default(),
            args: Vec::new(),
            receiver: None,
            target: 0,
            method: 0,
            started: false,
            numbered: false,
            raised: None,
            notified: None,
            held: Vec::new(),
            types: Vec::new(),
        }
    }

    pub fn raw(&mut self) -> Raw {
        std::ptr::from_mut(self).cast()
    }

    /// # Safety
    /// `raw` must be a live call created by this host.
    pub unsafe fn from<'b>(raw: Raw) -> &'b mut Self {
        &mut *raw.cast::<Self>()
    }

    pub fn make(&mut self, node: Node) -> Handle {
        self.nodes.make(node)
    }

    /// Throws, unless something is thrown already.
    pub fn throw(&mut self, code: &str, message: String) {
        if self.raised.is_none() {
            self.raised = Some(Raised { code: code.to_owned(), message, fields: Vec::new() });
        }
    }
}
