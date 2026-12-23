//! `#[rexc::object]` values. The page gets a number for each, and one reference for each time it got it: it returns them
//! when its wrapper is disposed or collected.
use super::call::ValueCall;
use super::nodes::Node;
use super::scope::Scope;
use crate::js::abi::{Handle, Owned, Raw};
use crate::js::host::Guard;
use crate::js::Module;
use std::panic::{catch_unwind, AssertUnwindSafe};

pub(super) struct Kept {
    module: *const Module,
    object: Guard,
    /// How often the page got it and did not return it.
    references: u32,
}

/// # Safety
/// `raw` must be a live call and `module` a registered object descriptor.
pub(super) unsafe extern "C" fn wrap(raw: Raw, module: *const Module, data: Owned) -> Handle {
    let owned = Guard::from(data);
    let c = ValueCall::from(raw);
    catch_unwind(AssertUnwindSafe(|| {
        let module: &'static Module = &*module;
        let id = c.scope.keep(module, owned);
        if c.scope.types.borrow_mut().insert(module.name(), module).is_none() {
            c.types.push(module);
        }
        c.make(Node::Rust(id, Some(module.name())))
    }))
    .unwrap_or(std::ptr::null())
}

/// # Safety
/// `raw` must be a live call.
pub(super) unsafe extern "C" fn unwrap(raw: Raw, h: Handle, module: *const Module, disposed: *mut bool) -> Raw {
    let c = ValueCall::from(raw);
    let id = match *c.nodes.get(h) {
        Node::Rust(id, _) => id,
        Node::Number(id) if c.numbered && id >= 1.0 && id.fract() == 0.0 => id as u64,
        _ => return std::ptr::null_mut(),
    };
    match c.scope.objects.borrow().get(&id) {
        Some(kept) if kept.module == module => {
            *disposed = false;
            kept.object.data()
        }
        Some(_) => std::ptr::null_mut(),
        None => {
            *disposed = c.scope.had(id);
            std::ptr::null_mut()
        }
    }
}

impl Scope {
    fn keep(&self, module: &'static Module, object: Guard) -> u64 {
        let place = object.data() as usize;
        if let Some(&id) = self.places.borrow().get(&place) {
            if let Some(kept) = self.objects.borrow_mut().get_mut(&id) {
                kept.references += 1;
                // The scope already owns a strong count: `object` releases the extra one.
                return id;
            }
        }
        let id = self.next_id();
        self.places.borrow_mut().insert(place, id);
        self.objects.borrow_mut().insert(id, Kept { module, object, references: 1 });
        id
    }

    /// The page is done with one reference to the object.
    pub fn return_object(&self, id: u64) {
        let released = {
            let mut objects = self.objects.borrow_mut();
            let Some(kept) = objects.get_mut(&id) else { return };
            kept.references -= 1;
            if kept.references > 0 {
                return;
            }
            objects.remove(&id)
        };
        if let Some(kept) = &released {
            self.places.borrow_mut().remove(&(kept.object.data() as usize));
        }
        // Its Drop may call back into the scope.
        let _ = catch_unwind(AssertUnwindSafe(|| drop(released)));
    }
}
