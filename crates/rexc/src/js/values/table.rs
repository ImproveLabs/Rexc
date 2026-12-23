//! The rexc_js.h table over a call's values.
use super::call::ValueCall;
use super::nodes::{handle, index, Node};
use super::scope::Raised;
use super::{objects, queue, scope};
use crate::js::abi::{Api, Handle, OwnedBytes, Raw, Span, VERSION};
use crate::js::keys::{self, span_bytes};
use std::ptr::null;

pub(super) static API: Api = Api {
    size: std::mem::size_of::<Api>() as u32,
    version: VERSION,
    argument,
    kind,
    number,
    boolean,
    bigint,
    string,
    date,
    bytes,
    object,
    length,
    numbers,
    item,
    intern,
    get,
    keys: own_keys,
    lookup,
    undefined,
    null_value,
    make_number,
    make_boolean,
    make_bigint,
    make_string,
    make_date,
    make_bytes,
    make_object,
    make_list,
    set_item,
    set,
    insert,
    raise,
    receiver,
    wrap: objects::wrap,
    unwrap: objects::unwrap,
    listen: scope::listen,
    notify: scope::notify,
    start: scope::start,
    post: queue::post,
    release: queue::release,
    make_numbers,
    make_record,
};

unsafe fn node<'a>(raw: Raw, h: Handle) -> &'a Node {
    ValueCall::from(raw).nodes.get(h)
}

unsafe fn make(raw: Raw, node: Node) -> Handle {
    ValueCall::from(raw).make(node)
}

unsafe fn text(span: Span) -> String {
    String::from_utf8_lossy(span_bytes(span)).into_owned()
}

/// Writes `value` to `result`, when there is one.
unsafe fn out<T>(value: Option<T>, result: *mut T) -> bool {
    match value {
        Some(value) => {
            result.write(value);
            true
        }
        None => false,
    }
}

unsafe extern "C" fn argument(raw: Raw, at: usize) -> Handle {
    let c = ValueCall::from(raw);
    match c.args.get(at) {
        Some(index) => handle(*index),
        None => c.make(Node::Undefined),
    }
}

unsafe extern "C" fn kind(raw: Raw, h: Handle) -> u8 {
    match node(raw, h) {
        Node::Undefined => 0,
        Node::Null => 1,
        Node::Boolean(_) => 2,
        Node::Number(_) => 3,
        Node::Text(_) => 4,
        Node::BigInt(_) => 5,
        Node::Date(_) | Node::Bytes(_) | Node::List(_) | Node::Object(_) | Node::Function(_) | Node::Rust(..) => 6,
        Node::Symbol => 7,
    }
}

unsafe extern "C" fn number(raw: Raw, h: Handle, result: *mut f64) -> bool {
    let value = if let Node::Number(value) = node(raw, h) { Some(*value) } else { None };
    out(value, result)
}

unsafe extern "C" fn boolean(raw: Raw, h: Handle, result: *mut bool) -> bool {
    let value = if let Node::Boolean(value) = node(raw, h) { Some(*value) } else { None };
    out(value, result)
}

unsafe extern "C" fn bigint(raw: Raw, h: Handle, result: *mut u64) -> bool {
    let value = if let Node::BigInt(digits) = node(raw, h) { digits.parse().ok() } else { None };
    out(value, result)
}

unsafe extern "C" fn string(raw: Raw, h: Handle, result: *mut Span, wide: *mut bool) -> bool {
    let value = if let Node::Text(text) = node(raw, h) { Some(Span::new(text)) } else { None };
    *wide = false;
    out(value, result)
}

unsafe extern "C" fn date(raw: Raw, h: Handle, result: *mut f64) -> bool {
    let value = if let Node::Date(time) = node(raw, h) { Some(*time) } else { None };
    out(value, result)
}

unsafe extern "C" fn bytes(raw: Raw, h: Handle, result: *mut Span) -> bool {
    let value = match node(raw, h) {
        Node::Bytes(bytes) if bytes.is_empty() => Some(Span { data: null(), len: 0 }),
        Node::Bytes(bytes) => Some(Span { data: bytes.as_ptr(), len: bytes.len() }),
        _ => None,
    };
    out(value, result)
}

unsafe extern "C" fn object(raw: Raw, h: Handle) -> bool {
    matches!(node(raw, h), Node::Object(_) | Node::Rust(..) | Node::Date(_) | Node::Bytes(_))
}

unsafe extern "C" fn length(raw: Raw, h: Handle, result: *mut usize) -> bool {
    let value = if let Node::List(items) = node(raw, h) { Some(items.len()) } else { None };
    out(value, result)
}

unsafe extern "C" fn numbers(raw: Raw, h: Handle, dest: *mut f64, len: usize, invalid: *mut Handle) -> bool {
    let c = ValueCall::from(raw);
    let Node::List(items) = c.nodes.get(h) else { return false };
    for at in 0..len {
        let Some(item) = items.get(at) else { return false };
        let Node::Number(value) = *c.nodes.at(*item) else {
            *invalid = handle(*item);
            return false;
        };
        dest.add(at).write(value);
    }
    true
}

unsafe extern "C" fn item(raw: Raw, h: Handle, at: usize) -> Handle {
    let found = if let Node::List(items) = node(raw, h) { items.get(at).copied() } else { None };
    found.map_or_else(|| undefined(raw), handle)
}

unsafe extern "C" fn intern(_: Raw, name: Span) -> usize {
    keys::intern(name)
}

unsafe fn field(raw: Raw, h: Handle, name: &[u8]) -> Handle {
    let found = match node(raw, h) {
        Node::Object(fields) => fields.iter().find(|(key, _)| key.as_bytes() == name).map(|(_, value)| *value),
        _ => None,
    };
    found.map_or_else(|| undefined(raw), handle)
}

unsafe extern "C" fn get(raw: Raw, h: Handle, key: usize) -> Handle {
    keys::name(key).map_or(null(), |name| field(raw, h, name.to_bytes()))
}

unsafe extern "C" fn own_keys(raw: Raw, h: Handle) -> Handle {
    let names: Vec<String> = match node(raw, h) {
        Node::Object(fields) => fields.iter().map(|(key, _)| key.clone()).collect(),
        _ => Vec::new(),
    };
    let c = ValueCall::from(raw);
    let names = names.into_iter().map(|name| c.nodes.add(Node::Text(name))).collect();
    c.make(Node::List(names))
}

unsafe extern "C" fn lookup(raw: Raw, h: Handle, key: Span) -> Handle {
    field(raw, h, span_bytes(key))
}

unsafe extern "C" fn undefined(raw: Raw) -> Handle {
    make(raw, Node::Undefined)
}

unsafe extern "C" fn null_value(raw: Raw) -> Handle {
    make(raw, Node::Null)
}

unsafe extern "C" fn make_number(raw: Raw, value: f64) -> Handle {
    make(raw, Node::Number(value))
}

unsafe extern "C" fn make_boolean(raw: Raw, value: bool) -> Handle {
    make(raw, Node::Boolean(value))
}

unsafe extern "C" fn make_bigint(raw: Raw, value: u64) -> Handle {
    make(raw, Node::BigInt(value.to_string()))
}

unsafe extern "C" fn make_string(raw: Raw, value: Span, _: bool) -> Handle {
    make(raw, Node::Text(text(value)))
}

unsafe extern "C" fn make_date(raw: Raw, time: f64) -> Handle {
    make(raw, Node::Date(time))
}

/// Ownership transfers: the bytes are copied, then released.
unsafe extern "C" fn make_bytes(raw: Raw, bytes: OwnedBytes) -> Handle {
    let copy = span_bytes(Span { data: bytes.data, len: bytes.len }).to_vec();
    (bytes.release)(bytes.data, bytes.len, bytes.capacity);
    make(raw, Node::Bytes(copy))
}

unsafe extern "C" fn make_object(raw: Raw) -> Handle {
    make(raw, Node::Object(Vec::new()))
}

/// Its items are undefined until they are set.
unsafe extern "C" fn make_list(raw: Raw, len: usize) -> Handle {
    let c = ValueCall::from(raw);
    let empty = c.nodes.add(Node::Undefined);
    c.make(Node::List(vec![empty; len]))
}

unsafe extern "C" fn make_numbers(raw: Raw, values: *const f64, len: usize) -> Handle {
    let c = ValueCall::from(raw);
    let items = (0..len).map(|at| c.nodes.add(Node::Number(*values.add(at)))).collect();
    c.make(Node::List(items))
}

unsafe extern "C" fn make_record(
    raw: Raw,
    _: *mut usize,
    keys: *const Span,
    keys_len: usize,
    values: *const Handle,
    len: usize,
) -> Handle {
    let mut fields = Vec::with_capacity(keys_len);
    for at in 0..keys_len.min(len) {
        let Some(value) = index(*values.add(at)) else { return null() };
        fields.push((text(*keys.add(at)), value));
    }
    make(raw, Node::Object(fields))
}

unsafe extern "C" fn set_item(raw: Raw, h: Handle, at: usize, child: Handle) -> bool {
    let c = ValueCall::from(raw);
    let (Some(Node::List(items)), Some(child)) = (c.nodes.get_mut(h), index(child)) else { return false };
    let Some(item) = items.get_mut(at) else { return false };
    *item = child;
    true
}

unsafe fn put(raw: Raw, h: Handle, name: &[u8], child: Handle) -> bool {
    let c = ValueCall::from(raw);
    let (Some(Node::Object(fields)), Some(child)) = (c.nodes.get_mut(h), index(child)) else { return false };
    match fields.iter_mut().find(|(key, _)| key.as_bytes() == name) {
        Some((_, value)) => *value = child,
        None => fields.push((String::from_utf8_lossy(name).into_owned(), child)),
    }
    true
}

unsafe extern "C" fn set(raw: Raw, h: Handle, key: usize, child: Handle) -> bool {
    keys::name(key).is_some_and(|name| put(raw, h, name.to_bytes(), child))
}

unsafe extern "C" fn insert(raw: Raw, h: Handle, key: Span, child: Handle) -> bool {
    put(raw, h, span_bytes(key), child)
}

unsafe extern "C" fn raise(raw: Raw, code: Span, message: Span, fields: Handle) {
    let c = ValueCall::from(raw);
    if c.raised.is_some() {
        return;
    }
    let fields = if let Node::Object(fields) = c.nodes.get(fields) { fields.clone() } else { Vec::new() };
    c.raised = Some(Raised { code: text(code), message: text(message), fields });
}

unsafe extern "C" fn receiver(raw: Raw) -> Handle {
    let c = ValueCall::from(raw);
    match c.receiver {
        Some(receiver) => handle(receiver),
        None => c.make(Node::Undefined),
    }
}
