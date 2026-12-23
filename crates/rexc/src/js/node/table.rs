//! The rexc_js.h table over Node-API. A JavaScript exception thrown by a getter, proxy or allocation stays pending in the
//! environment and the operation reports an ordinary failure, so Rust returns and the host function rethrows it.
use super::call::{handle, ok, pending, type_of, value, NodeCall};
use super::{listeners, objects, promises, queue};
use crate::js::abi::{Api, Handle, OwnedBytes, Raw, Span, VERSION};
use crate::js::keys;
use napi_sys::{self as sys, napi_value, KeyCollectionMode, KeyConversion, KeyFilter, PropertyAttributes, TypedarrayType, ValueType};
use std::ffi::c_void;
use std::ptr::null;

pub(super) static API: Api = Api {
    size: std::mem::size_of::<Api>() as u32,
    version: VERSION,
    argument,
    kind,
    number,
    boolean,
    bigint,
    string: read_string,
    date,
    bytes,
    object,
    length,
    numbers,
    item,
    intern,
    get,
    keys,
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
    listen: listeners::listen,
    notify: listeners::notify,
    start: promises::start,
    post: queue::post,
    release: queue::release,
    make_numbers,
    make_record,
};

fn out(result: napi_value, status: sys::napi_status) -> Handle {
    if ok(status) {
        handle(result)
    } else {
        null()
    }
}

unsafe extern "C" fn argument(raw: Raw, index: usize) -> Handle {
    let c = NodeCall::from(raw);
    if index < c.count {
        handle(*c.args.add(index))
    } else {
        undefined(raw)
    }
}

unsafe extern "C" fn kind(raw: Raw, h: Handle) -> u8 {
    let c = NodeCall::from(raw);
    match type_of(c.env, value(h)) {
        Some(ValueType::napi_null) => 1,
        Some(ValueType::napi_boolean) => 2,
        Some(ValueType::napi_number) => 3,
        Some(ValueType::napi_string) => 4,
        Some(ValueType::napi_bigint) => 5,
        Some(ValueType::napi_object | ValueType::napi_function | ValueType::napi_external) => 6,
        Some(ValueType::napi_symbol) => 7,
        _ => 0,
    }
}

unsafe extern "C" fn number(raw: Raw, h: Handle, result: *mut f64) -> bool {
    let c = NodeCall::from(raw);
    ok(sys::napi_get_value_double(c.env, value(h), result))
}

unsafe extern "C" fn boolean(raw: Raw, h: Handle, result: *mut bool) -> bool {
    let c = NodeCall::from(raw);
    ok(sys::napi_get_value_bool(c.env, value(h), result))
}

unsafe extern "C" fn bigint(raw: Raw, h: Handle, result: *mut u64) -> bool {
    let c = NodeCall::from(raw);
    let mut lossless = false;
    ok(sys::napi_get_value_bigint_uint64(c.env, value(h), result, &mut lossless)) && lossless
}

/// UTF-8 into the call's inline or scratch buffer in a single N-API call for short strings.
unsafe extern "C" fn read_string(raw: Raw, h: Handle, result: *mut Span, wide: *mut bool) -> bool {
    let c = NodeCall::from(raw);
    let mut written = 0;
    let status = sys::napi_get_value_string_utf8(
        c.env,
        value(h),
        c.inline_scratch.as_mut_ptr().cast(),
        c.inline_scratch.len(),
        &mut written,
    );
    if !ok(status) {
        return false;
    }
    if written < c.inline_scratch.len() - 1 {
        *result = Span { data: c.inline_scratch.as_ptr().cast(), len: written };
        *wide = false;
        return true;
    }
    let mut len = 0;
    if !ok(sys::napi_get_value_string_utf8(c.env, value(h), std::ptr::null_mut(), 0, &mut len)) {
        return false;
    }
    c.scratch.clear();
    c.scratch.resize(len + 1, 0);
    if !ok(sys::napi_get_value_string_utf8(c.env, value(h), c.scratch.as_mut_ptr().cast(), len + 1, &mut written)) {
        return false;
    }
    *result = Span { data: c.scratch.as_ptr(), len: written };
    *wide = false;
    true
}

unsafe extern "C" fn date(raw: Raw, h: Handle, result: *mut f64) -> bool {
    let c = NodeCall::from(raw);
    let mut is_date = false;
    ok(sys::napi_is_date(c.env, value(h), &mut is_date))
        && is_date
        && ok(sys::napi_get_date_value(c.env, value(h), result))
}

unsafe extern "C" fn bytes(raw: Raw, h: Handle, result: *mut Span) -> bool {
    let c = NodeCall::from(raw);
    let mut typed = false;
    if !ok(sys::napi_is_typedarray(c.env, value(h), &mut typed)) || !typed {
        return false;
    }
    let (mut kind, mut len, mut data, mut buffer, mut offset) = (0, 0, std::ptr::null_mut(), std::ptr::null_mut(), 0);
    if !ok(sys::napi_get_typedarray_info(c.env, value(h), &mut kind, &mut len, &mut data, &mut buffer, &mut offset))
        || kind != TypedarrayType::uint8_array
    {
        return false;
    }
    *result = Span { data: if len == 0 { null() } else { data.cast_const().cast() }, len };
    true
}

unsafe extern "C" fn object(raw: Raw, h: Handle) -> bool {
    let c = NodeCall::from(raw);
    let mut array = false;
    type_of(c.env, value(h)) == Some(ValueType::napi_object)
        && ok(sys::napi_is_array(c.env, value(h), &mut array))
        && !array
}

unsafe extern "C" fn length(raw: Raw, h: Handle, result: *mut usize) -> bool {
    let c = NodeCall::from(raw);
    let mut array = false;
    let mut len = 0u32;
    if !ok(sys::napi_is_array(c.env, value(h), &mut array)) || !array {
        return false;
    }
    if !ok(sys::napi_get_array_length(c.env, value(h), &mut len)) {
        return false;
    }
    *result = len as usize;
    true
}

unsafe extern "C" fn numbers(raw: Raw, h: Handle, dest: *mut f64, len: usize, invalid: *mut Handle) -> bool {
    let c = NodeCall::from(raw);
    for index in 0..len {
        let mut element = std::ptr::null_mut();
        if !ok(sys::napi_get_element(c.env, value(h), index as u32, &mut element)) {
            return false;
        }
        if !ok(sys::napi_get_value_double(c.env, element, dest.add(index))) {
            *invalid = handle(element);
            return false;
        }
    }
    true
}

unsafe extern "C" fn make_numbers(raw: Raw, src: *const f64, len: usize) -> Handle {
    let c = NodeCall::from(raw);
    let mut array = std::ptr::null_mut();
    if !ok(sys::napi_create_array_with_length(c.env, len, &mut array)) {
        return null();
    }
    for index in 0..len {
        let mut elem = std::ptr::null_mut();
        if !ok(sys::napi_create_double(c.env, *src.add(index), &mut elem)) {
            return null();
        }
        if !ok(sys::napi_set_element(c.env, array, index as u32, elem)) {
            return null();
        }
    }
    handle(array)
}

fn push_escaped_js_key(out: &mut String, key: &str) {
    out.push('"');
    for ch in key.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
}

unsafe extern "C" fn make_record(
    raw: Raw,
    slot: *mut usize,
    key_spans: *const Span,
    keys_len: usize,
    values: *const Handle,
    len: usize,
) -> Handle {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let c = NodeCall::from(raw);
    if keys_len == 0 {
        return make_object(raw);
    }
    let slot_ref = &*(slot.cast::<AtomicUsize>());
    let mut id = slot_ref.load(Ordering::Relaxed);
    if id == 0 {
        static NEXT_RECORD_SLOT: AtomicUsize = AtomicUsize::new(1);
        let candidate = NEXT_RECORD_SLOT.fetch_add(1, Ordering::Relaxed);
        match slot_ref.compare_exchange(0, candidate, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => id = candidate,
            Err(existing) => id = existing,
        }
    }
    let scope = c.scope();
    let cached_ref = scope.record_factories.borrow().get(&id).copied();
    let factory = if let Some(r) = cached_ref {
        match super::call::deref(c.env, r) {
            Some(f) => f,
            None => return null(),
        }
    } else {
        let mut source = String::with_capacity(keys_len * 16 + 16);
        source.push('(');
        for i in 0..keys_len {
            if i > 0 {
                source.push(',');
            }
            source.push('f');
            source.push_str(&i.to_string());
        }
        source.push_str(")=>({");
        for i in 0..keys_len {
            if i > 0 {
                source.push(',');
            }
            let span = *key_spans.add(i);
            let bytes = std::slice::from_raw_parts(span.data, span.len);
            let key = std::str::from_utf8_unchecked(bytes);
            push_escaped_js_key(&mut source, key);
            source.push_str(":f");
            source.push_str(&i.to_string());
        }
        source.push_str("})");
        let mut script = std::ptr::null_mut();
        if !ok(sys::napi_create_string_utf8(
            c.env,
            source.as_ptr().cast(),
            source.len() as isize,
            &mut script,
        )) {
            return null();
        }
        let mut fn_val = std::ptr::null_mut();
        if !ok(sys::napi_run_script(c.env, script, &mut fn_val)) {
            return null();
        }
        if let Some(r) = super::call::reference(c.env, fn_val, 1) {
            scope.record_factories.borrow_mut().insert(id, r);
        }
        fn_val
    };
    let mut result = std::ptr::null_mut();
    let status = sys::napi_call_function(
        c.env,
        super::call::undefined(c.env),
        factory,
        len,
        values.cast::<napi_value>(),
        &mut result,
    );
    out(result, status)
}

unsafe extern "C" fn item(raw: Raw, h: Handle, index: usize) -> Handle {
    let c = NodeCall::from(raw);
    let mut result = std::ptr::null_mut();
    let status = sys::napi_get_element(c.env, value(h), index as u32, &mut result);
    out(result, status)
}

unsafe extern "C" fn intern(_: Raw, name: Span) -> usize {
    keys::intern(name)
}

unsafe extern "C" fn get(raw: Raw, h: Handle, index: usize) -> Handle {
    let c = NodeCall::from(raw);
    let Some(name) = c.scope().key(index) else { return null() };
    let mut result = std::ptr::null_mut();
    let status = sys::napi_get_named_property(c.env, value(h), name, &mut result);
    out(result, status)
}

/// Object.keys: own, enumerable, string-keyed.
unsafe extern "C" fn keys(raw: Raw, h: Handle) -> Handle {
    let c = NodeCall::from(raw);
    let mut result = std::ptr::null_mut();
    let status = sys::napi_get_all_property_names(
        c.env,
        value(h),
        KeyCollectionMode::own_only,
        KeyFilter::enumerable | KeyFilter::skip_symbols,
        KeyConversion::numbers_to_strings,
        &mut result,
    );
    out(result, status)
}

unsafe extern "C" fn lookup(raw: Raw, h: Handle, key: Span) -> Handle {
    let c = NodeCall::from(raw);
    let mut result = std::ptr::null_mut();
    let status = sys::napi_get_property(c.env, value(h), key_value(c, key), &mut result);
    out(result, status)
}

unsafe fn key_value(c: &NodeCall, key: Span) -> napi_value {
    let mut name = std::ptr::null_mut();
    sys::napi_create_string_utf8(c.env, key.data.cast(), key.len as isize, &mut name);
    name
}

unsafe extern "C" fn undefined(raw: Raw) -> Handle {
    let mut result = std::ptr::null_mut();
    let status = sys::napi_get_undefined(NodeCall::from(raw).env, &mut result);
    out(result, status)
}

unsafe extern "C" fn null_value(raw: Raw) -> Handle {
    let mut result = std::ptr::null_mut();
    let status = sys::napi_get_null(NodeCall::from(raw).env, &mut result);
    out(result, status)
}

unsafe extern "C" fn make_number(raw: Raw, n: f64) -> Handle {
    let mut result = std::ptr::null_mut();
    let status = sys::napi_create_double(NodeCall::from(raw).env, n, &mut result);
    out(result, status)
}

unsafe extern "C" fn make_boolean(raw: Raw, b: bool) -> Handle {
    let mut result = std::ptr::null_mut();
    let status = sys::napi_get_boolean(NodeCall::from(raw).env, b, &mut result);
    out(result, status)
}

unsafe extern "C" fn make_bigint(raw: Raw, n: u64) -> Handle {
    let mut result = std::ptr::null_mut();
    let status = sys::napi_create_bigint_uint64(NodeCall::from(raw).env, n, &mut result);
    out(result, status)
}

unsafe extern "C" fn make_string(raw: Raw, s: Span, ascii: bool) -> Handle {
    let c = NodeCall::from(raw);
    let mut result = std::ptr::null_mut();
    let status = if ascii {
        sys::napi_create_string_latin1(c.env, s.data.cast(), s.len as isize, &mut result)
    } else {
        sys::napi_create_string_utf8(c.env, s.data.cast(), s.len as isize, &mut result)
    };
    out(result, status)
}

unsafe extern "C" fn make_date(raw: Raw, ms: f64) -> Handle {
    let mut result = std::ptr::null_mut();
    let status = sys::napi_create_date(NodeCall::from(raw).env, ms, &mut result);
    out(result, status)
}

unsafe extern "C" fn release_bytes(_: sys::napi_env, _: *mut c_void, hint: *mut c_void) {
    let bytes = Box::from_raw(hint.cast::<OwnedBytes>());
    (bytes.release)(bytes.data, bytes.len, bytes.capacity);
}

/// The bytes become the backing store of a Uint8Array. Where external buffers are not allowed (V8's sandbox), they are
/// copied. Ownership transfers on every path.
unsafe extern "C" fn make_bytes(raw: Raw, bytes: OwnedBytes) -> Handle {
    let c = NodeCall::from(raw);
    let len = bytes.len;
    let mut buffer = std::ptr::null_mut();
    let hint = Box::into_raw(Box::new(bytes));
    let external = len > 0
        && ok(sys::napi_create_external_arraybuffer(
            c.env,
            (*hint).data.cast(),
            len,
            Some(release_bytes),
            hint.cast(),
            &mut buffer,
        ));
    if !external {
        let bytes = Box::from_raw(hint);
        let mut data = std::ptr::null_mut();
        let created = ok(sys::napi_create_arraybuffer(c.env, len, &mut data, &mut buffer));
        if created && len > 0 {
            std::ptr::copy_nonoverlapping(bytes.data, data.cast::<u8>(), len);
        }
        (bytes.release)(bytes.data, bytes.len, bytes.capacity);
        if !created {
            return null();
        }
    }
    let mut result = std::ptr::null_mut();
    let status = sys::napi_create_typedarray(c.env, TypedarrayType::uint8_array, len, buffer, 0, &mut result);
    out(result, status)
}

unsafe extern "C" fn make_object(raw: Raw) -> Handle {
    let mut result = std::ptr::null_mut();
    let status = sys::napi_create_object(NodeCall::from(raw).env, &mut result);
    out(result, status)
}

unsafe extern "C" fn make_list(raw: Raw, len: usize) -> Handle {
    let mut result = std::ptr::null_mut();
    let status = sys::napi_create_array_with_length(NodeCall::from(raw).env, len, &mut result);
    out(result, status)
}

unsafe extern "C" fn set_item(raw: Raw, h: Handle, index: usize, child: Handle) -> bool {
    let c = NodeCall::from(raw);
    ok(sys::napi_set_element(c.env, value(h), index as u32, value(child)))
}

unsafe extern "C" fn set(raw: Raw, h: Handle, index: usize, child: Handle) -> bool {
    let c = NodeCall::from(raw);
    let Some(name) = c.scope().key(index) else { return false };
    ok(sys::napi_set_named_property(c.env, value(h), name, value(child)))
}

/// Defines an own data property, including for a "__proto__" key.
unsafe extern "C" fn insert(raw: Raw, h: Handle, key: Span, child: Handle) -> bool {
    let c = NodeCall::from(raw);
    if key.len != 9 || std::slice::from_raw_parts(key.data, key.len) != b"__proto__" {
        return ok(sys::napi_set_property(c.env, value(h), key_value(c, key), value(child)));
    }
    define(c.env, value(h), key_value(c, key), value(child))
}

pub(super) unsafe fn define(env: sys::napi_env, object: napi_value, name: napi_value, child: napi_value) -> bool {
    let descriptor = sys::napi_property_descriptor {
        utf8name: null(),
        name,
        method: None,
        getter: None,
        setter: None,
        value: child,
        attributes: PropertyAttributes::writable | PropertyAttributes::enumerable | PropertyAttributes::configurable,
        data: std::ptr::null_mut(),
    };
    ok(sys::napi_define_properties(env, object, 1, &descriptor))
}

unsafe extern "C" fn raise(raw: Raw, code: Span, message: Span, fields: Handle) {
    let c = NodeCall::from(raw);
    if pending(c.env) {
        return;
    }
    let mut error = std::ptr::null_mut();
    if !ok(sys::napi_create_error(c.env, key_value(c, code), key_value(c, message), &mut error)) {
        return;
    }
    if !fields.is_null() {
        let names = keys(raw, fields);
        let mut count = 0;
        if !names.is_null() && ok(sys::napi_get_array_length(c.env, value(names), &mut count)) {
            for index in 0..count {
                let mut name = std::ptr::null_mut();
                let mut field = std::ptr::null_mut();
                if !ok(sys::napi_get_element(c.env, value(names), index, &mut name))
                    || !ok(sys::napi_get_property(c.env, value(fields), name, &mut field))
                    || !define(c.env, error, name, field)
                {
                    return;
                }
            }
        }
    }
    sys::napi_throw(c.env, error);
}

unsafe extern "C" fn receiver(raw: Raw) -> Handle {
    handle(NodeCall::from(raw).receiver)
}

