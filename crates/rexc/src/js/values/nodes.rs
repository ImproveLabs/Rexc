//! The values of one call. A handle is a value's place in the list plus one, so it means nothing after the call.
use crate::js::abi::Handle;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Node {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    Text(String),
    /// In decimal digits: a page's bigint can be larger than any Rust integer.
    BigInt(String),
    Symbol,
    /// Milliseconds since 1970, NaN for an invalid date.
    Date(f64),
    Bytes(Vec<u8>),
    List(Vec<usize>),
    /// Its own enumerable properties, in order.
    Object(Vec<(String, usize)>),
    /// A function the page keeps under this number.
    Function(u64),
    /// A Rust object, by its number in the scope, with its type once Rust gives it to the page.
    Rust(u64, Option<&'static str>),
}

#[derive(Debug, Default)]
pub(super) struct Nodes(Vec<Node>);

impl Nodes {
    pub fn add(&mut self, node: Node) -> usize {
        self.0.push(node);
        self.0.len() - 1
    }

    pub fn at(&self, index: usize) -> &Node {
        self.0.get(index).unwrap_or(&Node::Undefined)
    }

    pub fn make(&mut self, node: Node) -> Handle {
        handle(self.add(node))
    }

    pub fn get(&self, handle: Handle) -> &Node {
        index(handle).map_or(&Node::Undefined, |index| self.at(index))
    }

    pub fn get_mut(&mut self, handle: Handle) -> Option<&mut Node> {
        self.0.get_mut(index(handle)?)
    }
}

pub(super) fn handle(index: usize) -> Handle {
    (index + 1) as Handle
}

pub(super) fn index(handle: Handle) -> Option<usize> {
    (handle as usize).checked_sub(1)
}
