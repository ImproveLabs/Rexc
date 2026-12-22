//! `#[rexc::object]` values: one JavaScript object per live Rust object, with a prototype per type that holds its
//! methods, getters and `dispose`. A Rexc type tag marks the wrappers, so an object from another add-on is never read as
//! one of ours.
use super::call::{deref, error, get, handle, ok, reference, string, throw, type_of, undefined, value, NodeCall};
use super::functions::{member_function, method_property};
use super::promises::Guard;
use super::scope::Scope;
use crate::js::abi::{Handle, Owned, Raw};
use crate::js::Module;
use napi_sys::{self as sys, napi_env, napi_value, PropertyAttributes, ValueType};
use std::ffi::{c_void, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::{Rc, Weak};

/// Changes with the layout of `State`.
const TAG: sys::napi_type_tag = sys::napi_type_tag { lower: 0x7265_785f_6f62_6a01, upper: 0x6e6f_6465_5f68_6f73 };

pub(super) struct State {
    module: *const Module,
    key: usize,
    object: Option<Guard>,
    scope: Weak<Scope>,
}

pub(super) struct Wrapper {
    weak: sys::napi_ref,
    state: *mut State,
}

impl Wrapper {
    /// At close: release the Rust object. The wrapper's finalizer frees the state later.
    pub fn dispose(self) {
        unsafe { (*self.state).object = None };
    }
}

unsafe fn state_of<'a>(env: napi_env, object: napi_value) -> Option<&'a mut State> {
    if type_of(env, object) != Some(ValueType::napi_object) {
        return None;
    }
    let mut tagged = false;
    if !ok(sys::napi_check_object_type_tag(env, object, &TAG, &mut tagged)) || !tagged {
        return None;
    }
    let mut data = std::ptr::null_mut();
    if !ok(sys::napi_unwrap(env, object, &mut data)) || data.is_null() {
        return None;
    }
    Some(&mut *data.cast::<State>())
}

unsafe extern "C" fn finalize(env: napi_env, data: *mut c_void, _: *mut c_void) {
    let state = Box::from_raw(data.cast::<State>());
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(scope) = state.scope.upgrade() {
            let mut wrappers = scope.wrappers.borrow_mut();
            if wrappers.get(&state.key).is_some_and(|wrapper| wrapper.state == data.cast()) {
                if let Some(wrapper) = wrappers.remove(&state.key) {
                    drop(wrappers);
                    scope.release(wrapper.weak);
                }
            }
        }
        let _ = env;
        drop(state);
    }));
}

/// # Safety
/// `raw` must be a live call and `module` a registered object descriptor.
pub(super) unsafe extern "C" fn wrap(raw: Raw, module: *const Module, data: Owned) -> Handle {
    let owned = Guard::from(data);
    let c = NodeCall::from(raw);
    catch_unwind(AssertUnwindSafe(|| wrap_object(c, module, owned).map(handle)))
        .ok()
        .flatten()
        .unwrap_or(std::ptr::null())
}

unsafe fn wrap_object(c: &mut NodeCall, module: *const Module, owned: Guard) -> Option<napi_value> {
    let env = c.env;
    let scope = Scope::get(env)?;
    let key = owned_key(&owned);
    let existing = scope.wrappers.borrow().get(&key).map(|wrapper| (wrapper.weak, wrapper.state));
    if let Some((weak, state)) = existing {
        if let Some(object) = deref(env, weak) {
            if (*state).object.is_some() {
                // The wrapper already owns a strong count: release the extra one.
                drop(owned);
                return Some(object);
            }
        }
    }
    let prototype = prototype(&scope, module)?;
    let object = create(env, prototype)?;
    let state = Box::into_raw(Box::new(State { module, key, object: Some(owned), scope: Rc::downgrade(&scope) }));
    if !ok(sys::napi_type_tag_object(env, object, &TAG))
        || !ok(sys::napi_wrap(env, object, state.cast(), Some(finalize), std::ptr::null_mut(), std::ptr::null_mut()))
    {
        drop(Box::from_raw(state));
        return None;
    }
    let weak = reference(env, object, 0)?;
    sweep(&scope);
    if let Some(previous) = scope.wrappers.borrow_mut().insert(key, Wrapper { weak, state }) {
        scope.release(previous.weak);
    }
    Some(object)
}

fn owned_key(owned: &Guard) -> usize {
    owned.data() as usize
}

/// Drops entries for collected wrappers once the map doubles.
fn sweep(scope: &Scope) {
    if scope.wrappers.borrow().len() < scope.sweep_at.get() {
        return;
    }
    let env = scope.env;
    let dead: Vec<usize> = scope
        .wrappers
        .borrow()
        .iter()
        .filter(|(_, wrapper)| deref(env, wrapper.weak).is_none())
        .map(|(key, _)| *key)
        .collect();
    for key in dead {
        if let Some(wrapper) = scope.wrappers.borrow_mut().remove(&key) {
            scope.release(wrapper.weak);
        }
    }
    scope.sweep_at.set(scope.wrappers.borrow().len() * 2 + 64);
}

/// Object.create(prototype).
unsafe fn create(env: napi_env, prototype: napi_value) -> Option<napi_value> {
    let mut global = std::ptr::null_mut();
    sys::napi_get_global(env, &mut global);
    let object = get(env, global, "Object")?;
    let create = get(env, object, "create")?;
    super::call::call(env, object, create, &[prototype])
}

/// # Safety
/// `raw` must be a live call.
pub(super) unsafe extern "C" fn unwrap(raw: Raw, h: Handle, module: *const Module, disposed: *mut bool) -> *mut c_void {
    let c = NodeCall::from(raw);
    let Some(state) = state_of(c.env, value(h)) else { return std::ptr::null_mut() };
    if state.module != module {
        return std::ptr::null_mut();
    }
    match &state.object {
        Some(guard) => {
            *disposed = false;
            owned_key(guard) as *mut c_void
        }
        None => {
            *disposed = true;
            std::ptr::null_mut()
        }
    }
}

/// The prototype of a type: its methods and getters, `dispose` and `Symbol.dispose`, and getters that report members
/// the generated TypeScript expects but this library lacks.
fn prototype(scope: &Scope, module: *const Module) -> Option<napi_value> {
    let env = scope.env;
    if let Some(&existing) = scope.prototypes.borrow().get(&module) {
        return deref(env, existing);
    }
    let descriptor = unsafe { &*module };
    let mut prototype = std::ptr::null_mut();
    if !ok(unsafe { sys::napi_create_object(env, &mut prototype) }) {
        return None;
    }
    let mut properties = Vec::new();
    for member in descriptor.members() {
        properties.push(method_property(env, member)?);
    }
    let dispose = dispose_function(env, module)?;
    properties.push(value_property(string(env, "dispose"), dispose));
    properties.push(value_property(dispose_symbol(env)?, dispose));
    if !ok(unsafe { sys::napi_define_properties(env, prototype, properties.len(), properties.as_ptr()) }) {
        return None;
    }
    let held = reference(env, prototype, 1)?;
    scope.prototypes.borrow_mut().insert(module, held);
    let expected = scope.expected.borrow().get(descriptor.name()).cloned();
    if let Some(names) = expected {
        missing(scope, prototype, descriptor.name(), &names);
    }
    Some(prototype)
}

fn value_property(name: napi_value, value: napi_value) -> sys::napi_property_descriptor {
    sys::napi_property_descriptor {
        utf8name: std::ptr::null(),
        name,
        method: None,
        getter: None,
        setter: None,
        value,
        attributes: PropertyAttributes::writable | PropertyAttributes::configurable,
        data: std::ptr::null_mut(),
    }
}

/// Symbol.dispose, defined as `using` lowered by Babel or Bun expects when the engine lacks it.
fn dispose_symbol(env: napi_env) -> Option<napi_value> {
    let mut global = std::ptr::null_mut();
    unsafe { sys::napi_get_global(env, &mut global) };
    let symbols = get(env, global, "Symbol")?;
    let symbol = get(env, symbols, "dispose")?;
    if type_of(env, symbol) == Some(ValueType::napi_symbol) {
        return Some(symbol);
    }
    let lookup = get(env, symbols, "for")?;
    let symbol = super::call::call(env, symbols, lookup, &[string(env, "Symbol.dispose")])?;
    unsafe { super::table::define(env, symbols, string(env, "dispose"), symbol) };
    Some(symbol)
}

fn dispose_function(env: napi_env, module: *const Module) -> Option<napi_value> {
    member_function(env, "dispose", 0, Some(dispose), module.cast_mut().cast())
}

unsafe extern "C" fn dispose(env: napi_env, info: sys::napi_callback_info) -> napi_value {
    let mut receiver = std::ptr::null_mut();
    let mut data = std::ptr::null_mut();
    let mut count = 0;
    sys::napi_get_cb_info(env, info, &mut count, std::ptr::null_mut(), &mut receiver, &mut data);
    let module = data.cast_const().cast::<Module>();
    match state_of(env, receiver) {
        Some(state) if state.module == module => {
            let object = state.object.take();
            let _ = catch_unwind(AssertUnwindSafe(|| drop(object)));
        }
        _ => throw(env, "ERR_REXC_ARGUMENT", &format!("expected {}", (*module).name())),
    }
    undefined(env)
}

impl Scope {
    /// `__rexcExpect({ Type: ["member", …] })`: the generated TypeScript names members a stale library lacks.
    pub fn expect(&self, object: napi_value) {
        let env = self.env;
        let Some(types) = own_keys(env, object) else { return };
        for (name, key) in types {
            let mut members = std::ptr::null_mut();
            if !ok(unsafe { sys::napi_get_property(env, object, key, &mut members) }) {
                return;
            }
            let Some(list) = strings(env, members) else { return };
            let snapshot = {
                let mut expected = self.expected.borrow_mut();
                let entry = expected.entry(name.clone()).or_default();
                // Every evaluation of a generated file names its members again.
                for name in list {
                    if !entry.contains(&name) {
                        entry.push(name);
                    }
                }
                entry.clone()
            };
            let matching: Vec<_> = self
                .prototypes
                .borrow()
                .iter()
                .filter(|(module, _)| unsafe { (***module).name() } == name)
                .filter_map(|(_, prototype)| deref(env, *prototype))
                .collect();
            for prototype in matching {
                missing(self, prototype, &name, &snapshot);
            }
        }
    }
}

fn own_keys(env: napi_env, object: napi_value) -> Option<Vec<(String, napi_value)>> {
    if type_of(env, object) != Some(ValueType::napi_object) {
        return None;
    }
    let mut names = std::ptr::null_mut();
    let status = unsafe {
        sys::napi_get_all_property_names(
            env,
            object,
            sys::KeyCollectionMode::own_only,
            sys::KeyFilter::enumerable | sys::KeyFilter::skip_symbols,
            sys::KeyConversion::numbers_to_strings,
            &mut names,
        )
    };
    if !ok(status) {
        return None;
    }
    let keys = strings_and_values(env, names)?;
    Some(keys)
}

fn strings(env: napi_env, list: napi_value) -> Option<Vec<String>> {
    Some(strings_and_values(env, list)?.into_iter().map(|(text, _)| text).collect())
}

fn strings_and_values(env: napi_env, list: napi_value) -> Option<Vec<(String, napi_value)>> {
    let mut len = 0;
    if !ok(unsafe { sys::napi_get_array_length(env, list, &mut len) }) {
        return None;
    }
    let mut result = Vec::with_capacity(len as usize);
    for index in 0..len {
        let mut item = std::ptr::null_mut();
        if !ok(unsafe { sys::napi_get_element(env, list, index, &mut item) }) {
            return None;
        }
        result.push((read_string(env, item)?, item));
    }
    Some(result)
}

pub(super) fn read_string(env: napi_env, item: napi_value) -> Option<String> {
    let mut len = 0;
    if !ok(unsafe { sys::napi_get_value_string_utf8(env, item, std::ptr::null_mut(), 0, &mut len) }) {
        return None;
    }
    let mut buffer = vec![0u8; len + 1];
    let mut written = 0;
    if !ok(unsafe { sys::napi_get_value_string_utf8(env, item, buffer.as_mut_ptr().cast(), len + 1, &mut written) }) {
        return None;
    }
    buffer.truncate(written);
    String::from_utf8(buffer).ok()
}

/// Getters for the expected members the prototype lacks, each throwing ERR_REXC_DRIFT.
fn missing(scope: &Scope, prototype: napi_value, type_name: &str, names: &[String]) {
    let env = scope.env;
    for name in names {
        let mut present = false;
        let key = string(env, name);
        if !ok(unsafe { sys::napi_has_property(env, prototype, key, &mut present) }) || present {
            continue;
        }
        let message = format!("{type_name}.{name} is missing from the installed app. Rebuild the app.");
        let Ok(message) = CString::new(message) else { continue };
        let data = message.as_ptr().cast_mut().cast();
        scope.messages.borrow_mut().push(message);
        let descriptor = sys::napi_property_descriptor {
            utf8name: std::ptr::null(),
            name: key,
            method: None,
            getter: Some(drift),
            setter: None,
            value: std::ptr::null_mut(),
            attributes: PropertyAttributes::configurable,
            data,
        };
        unsafe { sys::napi_define_properties(env, prototype, 1, &descriptor) };
    }
}

unsafe extern "C" fn drift(env: napi_env, info: sys::napi_callback_info) -> napi_value {
    let mut data = std::ptr::null_mut();
    let mut count = 0;
    sys::napi_get_cb_info(env, info, &mut count, std::ptr::null_mut(), std::ptr::null_mut(), &mut data);
    let message = std::ffi::CStr::from_ptr(data.cast()).to_string_lossy();
    if !super::call::pending(env) {
        sys::napi_throw(env, error(env, "ERR_REXC_DRIFT", &message));
    }
    std::ptr::null_mut()
}
