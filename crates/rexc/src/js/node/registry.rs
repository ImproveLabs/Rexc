//! The registry rexc_js_register keeps in the C++ host, kept in Rust for a Node add-on.
use crate::js::abi::VERSION;
use crate::js::Module;
use std::sync::Mutex;

struct Registry {
    modules: Vec<&'static Module>,
    sealed: bool,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { modules: Vec::new(), sealed: false });

/// rexc_js_register: returns the count on success, the index of a duplicate, or usize::MAX for a bad descriptor or a
/// registration after the add-on's exports were built.
///
/// # Safety
/// `modules` must point to `count` static descriptors.
pub(in crate::js) unsafe extern "C" fn register(modules: *const &'static Module, count: usize) -> usize {
    let modules = if count == 0 { &[][..] } else { std::slice::from_raw_parts(modules, count) };
    let Ok(mut registry) = REGISTRY.lock() else { return usize::MAX };
    let mut next = registry.modules.clone();
    for (index, module) in modules.iter().enumerate() {
        if module.size < std::mem::size_of::<Module>() as u32 || module.version != VERSION {
            return usize::MAX;
        }
        if next.iter().any(|other| other.name() == module.name()) {
            return index;
        }
        next.push(module);
    }
    if registry.sealed {
        return usize::MAX;
    }
    registry.modules = next;
    count
}

/// The registered modules by name. Later registrations fail, as after the first JSI lookup.
pub(super) fn seal() -> Vec<&'static Module> {
    let mut registry = REGISTRY.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    registry.sealed = true;
    let mut modules = registry.modules.clone();
    modules.sort_by_key(|module| module.name());
    modules
}

#[derive(Clone, Copy)]
pub(super) struct DirectMember {
    pub module: &'static str,
    pub name: &'static str,
    pub ptr: usize,
    pub args: &'static [&'static str],
    pub ret: &'static str,
}

static DIRECT_MEMBERS: Mutex<Vec<DirectMember>> = Mutex::new(Vec::new());

pub(in crate::js) fn register_direct(
    module: &'static str,
    name: &'static str,
    ptr: *const (),
    args: &'static [&'static str],
    ret: &'static str,
) {
    let mut list = DIRECT_MEMBERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if list.iter().any(|m| m.module == module && m.name == name) {
        return;
    }
    list.push(DirectMember { module, name, ptr: ptr as usize, args, ret });
}

pub(super) fn direct_members() -> Vec<DirectMember> {
    DIRECT_MEMBERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}
