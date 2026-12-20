//! One scope per Node-API environment, on its JavaScript thread: pending promises, held listeners, live object
//! wrappers and prototypes. The environment's cleanup hook closes it and breaks every edge back into the engine.
use super::call::{call, deref, error, take_exception, undefined, unref, NodeCall};
use super::listeners::Callback;
use super::objects::Wrapper;
use super::promises::Deferred;
use super::queue::{Event, Queue};
use super::table::API;
use crate::js::Module;
use napi_sys::{self as sys, napi_env, napi_ref, napi_value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CString};
use std::rc::Rc;
use std::sync::Arc;

pub(super) struct Scope {
    pub env: napi_env,
    pub closed: Cell<bool>,
    next: Cell<u64>,
    pub queue: Arc<Queue>,
    pub listeners: RefCell<HashMap<u64, Callback>>,
    pub promises: RefCell<HashMap<u64, Deferred>>,
    pub wrappers: RefCell<HashMap<usize, Wrapper>>,
    pub sweep_at: Cell<usize>,
    pub prototypes: RefCell<HashMap<*const Module, napi_ref>>,
    pub record_factories: RefCell<HashMap<usize, napi_ref>>,
    pub expected: RefCell<HashMap<String, Vec<String>>>,
    /// Owned by the scope: the messages of drift getters, passed to them as data.
    pub messages: RefCell<Vec<CString>>,
    /// Called with a listener's exception. Without one, the exception is uncaught.
    pub reporter: Cell<Option<napi_ref>>,
    pub reports: Cell<u64>,
    keys: RefCell<Vec<*const c_char>>,
    alive: Cell<bool>,
}

impl Scope {
    /// The scope of this environment, created on first use.
    pub fn attach(env: napi_env) -> Option<Rc<Self>> {
        if let Some(scope) = Self::get(env) {
            return Some(scope);
        }
        let scope = Rc::new(Self {
            env,
            closed: Cell::new(false),
            next: Cell::new(1),
            queue: Queue::new(env)?,
            listeners: RefCell::default(),
            promises: RefCell::default(),
            wrappers: RefCell::default(),
            sweep_at: Cell::new(64),
            prototypes: RefCell::default(),
            record_factories: RefCell::default(),
            expected: RefCell::default(),
            messages: RefCell::default(),
            reporter: Cell::new(None),
            reports: Cell::new(0),
            keys: RefCell::default(),
            alive: Cell::new(false),
        });
        let data = Box::into_raw(Box::new(scope.clone()));
        unsafe {
            if !super::call::ok(sys::napi_set_instance_data(env, data.cast(), Some(finalize), std::ptr::null_mut())) {
                drop(Box::from_raw(data));
                return None;
            }
            // The hook owns its own handle: hosts differ in whether it runs before the instance data is finalized.
            let hook = Box::into_raw(Box::new(scope.clone()));
            sys::napi_add_env_cleanup_hook(env, Some(cleanup), hook.cast());
        }
        Some(scope)
    }

    pub fn get(env: napi_env) -> Option<Rc<Self>> {
        let mut data = std::ptr::null_mut();
        unsafe { sys::napi_get_instance_data(env, &mut data) };
        (!data.is_null()).then(|| unsafe { (*data.cast::<Rc<Self>>()).clone() })
    }

    pub fn next_id(&self) -> u64 {
        let id = self.next.get();
        self.next.set(id + 1);
        id
    }

    /// The NUL-terminated name of an interned key, cached for this thread.
    pub fn key(&self, index: usize) -> Option<*const c_char> {
        if let Some(&name) = self.keys.borrow().get(index) {
            if !name.is_null() {
                return Some(name);
            }
        }
        let name = super::keys::name(index)?;
        let mut keys = self.keys.borrow_mut();
        if keys.len() <= index {
            keys.resize(index + 1, std::ptr::null());
        }
        keys[index] = name;
        Some(name)
    }

    /// Pending calls and held listeners keep the event loop alive. With neither, the process can exit.
    pub fn update_alive(&self) {
        let alive = !self.closed.get() && (!self.promises.borrow().is_empty() || !self.listeners.borrow().is_empty());
        if alive != self.alive.replace(alive) {
            self.queue.set_alive(self.env, alive);
        }
    }

    pub fn deliver(&self, event: &mut Event) {
        let Some(job) = event.job.take() else {
            if let Some(callback) = self.listeners.borrow_mut().remove(&event.id) {
                callback.release(self.env);
            }
            self.update_alive();
            return;
        };
        if !event.listener && !self.promises.borrow().contains_key(&event.id) {
            event.job = Some(job);
            return;
        }
        let env = self.env;
        let mut handles = std::ptr::null_mut();
        unsafe { sys::napi_open_handle_scope(env, &mut handles) };
        let mut call = NodeCall::new(env, self, &[]);
        call.target = event.id;
        call.method = event.method;
        let result = unsafe { (job.run)(job.payload.data, &API, call.raw()) };
        let failure = take_exception(env)
            .or_else(|| result.is_null().then(|| error(env, "ERR_REXC_JS", "invalid Rexc result")));
        match failure {
            Some(failure) if event.listener => self.report(failure),
            Some(failure) => self.settle(event.id, failure, true),
            None if !event.listener => self.settle(event.id, super::call::value(result), false),
            None => {}
        }
        unsafe { sys::napi_close_handle_scope(env, handles) };
    }

    /// A listener threw. Without a reporter, the exception is uncaught, as in an EventEmitter listener.
    pub fn report(&self, failure: napi_value) {
        self.reports.set(self.reports.get() + 1);
        let reporter = self.reporter.get().and_then(|reporter| deref(self.env, reporter));
        match reporter {
            Some(reporter) => {
                call(self.env, undefined(self.env), reporter, &[failure]);
                take_exception(self.env);
            }
            None => unsafe {
                sys::napi_fatal_exception(self.env, failure);
            },
        }
    }

    /// Before the environment goes away: cancel tasks, release objects and drop listeners. JavaScript cannot run, so
    /// engine references are left for the environment to free.
    pub fn close(&self) {
        if self.closed.replace(true) {
            return;
        }
        self.queue.close();
        let promises = std::mem::take(&mut *self.promises.borrow_mut());
        drop(promises);
        self.listeners.borrow_mut().clear();
        let wrappers = std::mem::take(&mut *self.wrappers.borrow_mut());
        for wrapper in wrappers.into_values() {
            wrapper.dispose();
        }
        self.prototypes.borrow_mut().clear();
        self.record_factories.borrow_mut().clear();
    }

    pub fn release(&self, reference: napi_ref) {
        if !self.closed.get() {
            unref(self.env, reference);
        }
    }
}

unsafe extern "C" fn cleanup(data: *mut c_void) {
    let scope = Box::from_raw(data.cast::<Rc<Scope>>());
    scope.close();
}

unsafe extern "C" fn finalize(_: napi_env, data: *mut c_void, _: *mut c_void) {
    let scope = Box::from_raw(data.cast::<Rc<Scope>>());
    scope.close();
}
