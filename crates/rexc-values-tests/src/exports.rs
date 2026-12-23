//! The C functions the test calls through `bun:ffi`, in the place of a web view: one page for the process, on the thread
//! that opens it.
use ::rexc::js::values::Page;
use ::rexc::js::{self, Member, Module, ToJs};
use std::cell::RefCell;
use std::ffi::c_void;

unsafe extern "C" fn add(api: *const js::Api, raw: *mut c_void) -> *const c_void {
    js::invoke(api, raw, |call| {
        let a: f64 = call.argument(0, "a")?;
        let b: f64 = call.argument(1, "b")?;
        (a + b).to_js(call)
    })
}

unsafe extern "C" fn ready(api: *const js::Api, raw: *mut c_void) -> *const c_void {
    js::invoke(api, raw, |call| {
        let value: u32 = call.argument(0, "value")?;
        call.spawn(async move { Ok(value + 1) })
    })
}

extern "C" fn hash() -> u64 {
    1
}

static MANUAL: Module = Module::new(
    "Manual",
    hash,
    &[unsafe { Member::new("add", 2, add) }, unsafe { Member::new("ready", 1, ready) }.asynchronous()],
);

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
    /// What the last function returned, until the next one.
    static TEXT: RefCell<String> = const { RefCell::new(String::new()) };
}

fn modules() -> [&'static Module; 7] {
    [
        &MANUAL,
        &rexc_counter::RustCounter::REXC_JS,
        &crate::bench::Bench::REXC_JS,
        &crate::downloads::Downloads::REXC_JS,
        &crate::lifetimes::Life::REXC_JS,
        &crate::throughput::Throughput::REXC_JS,
        &crate::round_trips::RoundTrips::REXC_JS,
    ]
}

/// Opens the process's page. `wake` runs on any thread.
#[no_mangle]
pub extern "C" fn page_open(wake: extern "C" fn()) -> bool {
    crate::lifetimes::mark_thread();
    let twice = Page::new(&[&MANUAL, &MANUAL], || {});
    let refused = twice.is_err_and(|e| e.code == "ERR_REXC_DUPLICATE" && e.message.contains("Manual"));
    let page = Page::new(&modules(), move || wake());
    PAGE.set(page.ok());
    refused && PAGE.with_borrow(Option::is_some)
}

/// Keeps `text` for [`page_text`] and tells its length.
fn keep(text: String) -> usize {
    let len = text.len();
    TEXT.set(text);
    len
}

/// # Safety
/// `request` must be `len` bytes of UTF-8.
#[no_mangle]
pub unsafe extern "C" fn page_answer(request: *const u8, len: usize) -> usize {
    let request = std::str::from_utf8(std::slice::from_raw_parts(request, len)).expect("UTF-8");
    keep(PAGE.with_borrow(|page| page.as_ref().expect("an open page").answer(request)))
}

#[no_mangle]
pub extern "C" fn page_take() -> usize {
    keep(PAGE.with_borrow(|page| page.as_ref().and_then(Page::take)).unwrap_or_default())
}

/// # Safety
/// `to` must have room for what the last function kept.
#[no_mangle]
pub unsafe extern "C" fn page_text(to: *mut u8) {
    TEXT.with_borrow(|text| std::ptr::copy_nonoverlapping(text.as_ptr(), to, text.len()));
}

/// The page goes away.
#[no_mangle]
pub extern "C" fn page_close() {
    PAGE.with_borrow(|page| {
        if let Some(page) = page {
            page.close();
        }
    });
}

/// The listeners, promises and objects between the page and Rust, a digit group of three each.
#[no_mangle]
pub extern "C" fn page_holds() -> u32 {
    let holds = PAGE.with_borrow(|page| page.as_ref().map(Page::holds).unwrap_or_default());
    (holds.listeners * 1_000_000 + holds.promises * 1000 + holds.objects) as u32
}
