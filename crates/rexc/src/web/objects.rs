//! `#[rexc::object]` handles for wasm web (`Symbol.dispose` on the TypeScript side).

use crate::{Decode, Encode, Error, Reader, Result, Writer};
use std::any::Any;
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(feature = "js")]
use crate::js::Object;

struct Entry {
    type_name: &'static str,
    value: Arc<dyn Any + Send + Sync>,
}

struct Slab {
    slots: Vec<Option<Entry>>,
    free: Vec<u32>,
}

fn store() -> &'static Mutex<Slab> {
    static STORE: OnceLock<Mutex<Slab>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(Slab { slots: Vec::new(), free: Vec::new() }))
}

/// Keeps an owned object and returns a handle for the Expo codec and JavaScript wrappers.
#[cfg(feature = "js")]
pub fn adopt<T: Object + Send + Sync + 'static>(value: T) -> u32 {
    adopt_arc(Arc::new(value))
}

#[cfg(feature = "js")]
pub fn adopt_arc<T: Object + Send + Sync + 'static>(value: Arc<T>) -> u32 {
    let type_name = T::descriptor().name();
    let stored: Arc<dyn Any + Send + Sync> = value;
    let entry = Entry { type_name, value: stored };
    let mut slab = store().lock().expect("object store");
    if let Some(index) = slab.free.pop() {
        slab.slots[index as usize] = Some(entry);
        index + 1
    } else {
        let index = slab.slots.len() as u32;
        slab.slots.push(Some(entry));
        index + 1
    }
}

#[cfg(feature = "js")]
pub fn unwrap_arc<T: Object + Send + Sync + 'static>(handle: u32) -> Result<Arc<T>> {
    let type_name = T::descriptor().name();
    let slab = store().lock().expect("object store");
    let Some(Some(entry)) = handle.checked_sub(1).and_then(|i| slab.slots.get(i as usize)) else {
        return Err(Error::new(
            "ERR_REXC_ARGUMENT",
            format!("no {type_name} handle {handle}"),
        ));
    };
    if entry.type_name != type_name {
        return Err(Error::new(
            "ERR_REXC_ARGUMENT",
            format!("handle {handle} is not a {type_name}"),
        ));
    }
    let arc = Arc::clone(&entry.value);
    Arc::downcast::<T>(arc).map_err(|_| Error::new("ERR_REXC_ARGUMENT", format!("handle {handle} is not a {type_name}")))
}

#[cfg(feature = "js")]
pub fn dispose(type_name: &str, handle: u32) -> Result<()> {
    let mut slab = store().lock().expect("object store");
    let Some(index) = handle.checked_sub(1).map(|i| i as usize) else {
        return Err(Error::new(
            "ERR_REXC_ARGUMENT",
            format!("no {type_name} handle {handle}"),
        ));
    };
    let Some(slot) = slab.slots.get_mut(index) else {
        return Err(Error::new(
            "ERR_REXC_ARGUMENT",
            format!("no {type_name} handle {handle}"),
        ));
    };
    let Some(entry) = slot.as_ref() else {
        return Err(Error::new(
            "ERR_REXC_ARGUMENT",
            format!("no {type_name} handle {handle}"),
        ));
    };
    if entry.type_name != type_name {
        return Err(Error::new(
            "ERR_REXC_ARGUMENT",
            format!("no {type_name} handle {handle}"),
        ));
    }
    let removed = slot.take();
    slab.free.push(index as u32);
    // The object's Drop may dispose or return another one.
    drop(slab);
    drop(removed);
    Ok(())
}

/// Test hook: the objects JavaScript wrappers hold.
#[cfg(all(feature = "js", target_arch = "wasm32"))]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn rexc_web_object_count() -> usize {
    store().lock().expect("object store").slots.iter().flatten().count()
}

#[cfg(all(feature = "js", target_arch = "wasm32"))]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn rexc_web_dispose_object(type_name: &str, handle: u32) -> std::result::Result<(), wasm_bindgen::JsValue> {
    dispose(type_name, handle).map_err(super::js_error::error_to_js)
}

#[cfg(feature = "js")]
impl<T: Object + Send + Sync + 'static> Encode for Arc<T> {
    fn encode(&self, writer: &mut Writer) {
        let handle = adopt_arc(Arc::clone(self));
        (handle as i32).encode(writer);
    }
}

#[cfg(feature = "js")]
impl<T: Object + Send + Sync + 'static> Decode for Arc<T> {
    fn decode(reader: &mut Reader<'_>) -> Result<Self> {
        let handle = i32::decode(reader)? as u32;
        unwrap_arc(handle)
    }
}

#[cfg(all(feature = "js", target_arch = "wasm32"))]
impl<T: Object + Send + Sync + 'static> super::JsArg for Arc<T> {
    fn from_js(value: &wasm_bindgen::JsValue) -> Result<Self> {
        let handle = <u32 as super::JsArg>::from_js(value)?;
        unwrap_arc(handle)
    }

    fn to_js_value(&self) -> wasm_bindgen::JsValue {
        super::js_wire::write_u32(adopt_arc(Arc::clone(self)))
    }
}