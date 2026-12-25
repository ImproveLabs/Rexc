use std::ffi::{c_void, CStr, CString};
use std::sync::{Arc, Mutex, OnceLock};

use super::module::{Module, ModuleInner};
use super::sys;
use super::sys::{rexc_api, rexc_error};
use crate::{Error, Result};

impl Error {
    /// The error librexc-core wrote, which this frees.
    pub(crate) unsafe fn take(api: &rexc_api, error: *mut rexc_error) -> Self {
        if error.is_null() {
            return Error::new("ERR_REXC_UNKNOWN", "the call failed without an error");
        }
        let code = CStr::from_ptr((*error).code).to_string_lossy().into_owned();
        let message = CStr::from_ptr((*error).message).to_string_lossy().into_owned();
        let fields = super::error_fields((*error).fields, (*error).fields_len);
        (api.error_free)(error);
        Error::new(code, message).with_fields(fields)
    }
}

pub(super) fn cstring(value: &str) -> CString {
    CString::new(value).expect("names never contain NUL")
}

/// The Rexc host: the registry that created every module instance. Rust gets it from Kotlin as two
/// numbers (`RexcHost.apiPointer`, `RexcHost.nativePointer`), so this crate links nothing.
#[derive(Clone, Copy)]
pub struct Host {
    pub(super) api: &'static rexc_api,
    raw: *mut c_void,
}

unsafe impl Send for Host {}
unsafe impl Sync for Host {}

/// Whether a core table of `version` and `size` serves this crate: the same major version, and at least
/// every entry this crate knows (the versioning rule in rexc_android.h).
pub fn check_abi(version: u32, size: u32) -> Result<()> {
    if version != sys::REXC_ANDROID_ABI_VERSION {
        return Err(Error::new(
            "ERR_REXC_ABI",
            format!(
                "librexc-core speaks Rexc ABI {version}, this crate {}: build both from the same Rexc version",
                sys::REXC_ANDROID_ABI_VERSION
            ),
        ));
    }
    let needed = std::mem::size_of::<rexc_api>();
    if (size as usize) < needed {
        return Err(Error::new(
            "ERR_REXC_ABI",
            format!("librexc-core's table is {size} bytes, this crate calls entries up to {needed}: librexc-core is older than this crate"),
        ));
    }
    Ok(())
}

/// librexc-core's table, once found: from the first [`Host::from_raw`], or from the library itself ([`api`]).
static API: OnceLock<&'static rexc_api> = OnceLock::new();

/// The calling thread's `JNIEnv*`, for JNI and NDK functions that take one (`ANativeWindow_fromSurface` with
/// [`SharedRef::as_raw`](super::SharedRef::as_raw)). Asked of the VM each time, never remembered; a thread the VM
/// does not know is attached (as a daemon) first, as a Rexc call would.
pub fn env() -> Result<*mut c_void> {
    let api = api()?;
    let env = unsafe { (api.current_env)() };
    if env.is_null() {
        return Err(Error::new("ERR_REXC_NO_ENV", "this thread could not be attached to the Java VM"));
    }
    Ok(env)
}

/// librexc-core's table, found without Kotlin's help: `rexc_android_api`, an exported symbol of librexc-core, which
/// the Kotlin runtime has loaded by the time a host exists. For Rust that is loaded by the app's own native library
/// (its `JNI_OnLoad`, or any function it calls) and was never handed `RexcHost.apiPointer` by an `external fun`.
pub fn api() -> Result<&'static rexc_api> {
    if let Some(api) = API.get() {
        return Ok(api);
    }
    let found = unsafe { find_api() }.ok_or_else(|| {
        Error::new(
            "ERR_REXC_NO_HOST",
            "librexc-core is not loaded in this process: start a RexcHost (Kotlin) before calling Rexc from Rust",
        )
    })?;
    check_abi(found.abi_version, found.size)?;
    Ok(API.get_or_init(|| found))
}

/// librexc-core's table as the loaded library exports it (`rexc_android_api`), or `None` when librexc-core is not loaded.
/// [`api`] uses it when no `Host::from_raw` came first.
pub fn library_api() -> Option<&'static rexc_api> {
    unsafe { find_api() }
}

unsafe fn find_api() -> Option<&'static rexc_api> {
    extern "C" {
        fn dlopen(path: *const std::ffi::c_char, flags: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
    }
    // RTLD_NOLOAD: only a library already loaded (by System.loadLibrary, in the app's namespace) is found.
    #[cfg(not(target_vendor = "apple"))]
    const FLAGS: i32 = 0x0002 | 0x0004; // RTLD_NOW | RTLD_NOLOAD
    #[cfg(target_vendor = "apple")]
    const FLAGS: i32 = 0x0002 | 0x0010; // RTLD_NOW | RTLD_NOLOAD (Darwin)
    let names: [&[u8]; 2] = [b"librexc-core.so\0", b"librexc-core.dylib\0"];
    for name in names {
        let handle = dlopen(name.as_ptr().cast(), FLAGS);
        if !handle.is_null() {
            let symbol = dlsym(handle, b"rexc_android_api\0".as_ptr().cast());
            if !symbol.is_null() {
                let function: unsafe extern "C" fn() -> *const rexc_api = std::mem::transmute(symbol);
                return function().as_ref();
            }
        }
    }
    None
}

/// Installs the process's table from the two numbers Kotlin hands over (`RexcHost.apiPointer`,
/// `RexcHost.nativePointer`) and returns that host. Optional: [`host`] finds both without it.
///
/// # Safety
/// As for [`Host::from_raw`].
pub unsafe fn init(api: i64, host: i64) -> Result<Host> {
    Host::from_raw(api, host)
}

/// The process's current host: the `RexcHost` started last and not yet closed, as librexc-core reports it on every
/// call (so a host closed and started again is found again). This is what `Module::get()`, `Closure::new` and
/// `RexcBuffer::allocate` use.
pub fn host() -> Result<Host> {
    let api = api()?;
    let raw = unsafe { (api.current_host)() };
    if raw.is_null() {
        return Err(Error::new(
            "ERR_REXC_NO_HOST",
            "Rexc has no host: no RexcHost is started in this process (or it was closed)",
        ));
    }
    Ok(Host { api, raw })
}

struct CachedHost<T> {
    host_id: usize,
    value: T,
}

/// A generated module's binding to the current host, made on first use and made again when the host changes (a
/// `RexcHost` closed and another started): what generated `Module::get()` returns on Android. Holding the reference
/// keeps calling the host it was bound to; call `get()` again after a host change.
pub struct HostCache<T: 'static> {
    cached: std::sync::atomic::AtomicPtr<CachedHost<T>>,
    init: Mutex<()>,
}

impl<T: 'static> HostCache<T> {
    pub const fn new() -> Self {
        HostCache {
            cached: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
            init: Mutex::new(()),
        }
    }

    /// The binding for the current host, from `bind` the first time that host is seen.
    #[inline]
    pub fn get(&self, bind: impl FnOnce(&Host) -> Result<T>) -> Result<&'static T> {
        use std::sync::atomic::Ordering;
        let host = host()?;
        let id = host.id();
        let ptr = self.cached.load(Ordering::Acquire);
        if !ptr.is_null() {
            let entry = unsafe { &*ptr };
            if entry.host_id == id {
                return Ok(&entry.value);
            }
        }
        self.get_slow(&host, bind)
    }

    #[cold]
    fn get_slow(&self, host: &Host, bind: impl FnOnce(&Host) -> Result<T>) -> Result<&'static T> {
        use std::sync::atomic::Ordering;
        let _guard = self.init.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let id = host.id();
        let ptr = self.cached.load(Ordering::Relaxed);
        if !ptr.is_null() {
            let entry = unsafe { &*ptr };
            if entry.host_id == id {
                return Ok(&entry.value);
            }
        }
        let entry: &'static CachedHost<T> = Box::leak(Box::new(CachedHost { host_id: id, value: bind(host)? }));
        self.cached.store(entry as *const CachedHost<T> as *mut CachedHost<T>, Ordering::Release);
        Ok(&entry.value)
    }
}

impl<T: 'static> Default for HostCache<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl Host {
    /// # Safety
    /// `api` must be `RexcHost.apiPointer` and `host` a live `RexcHost.nativePointer`.
    pub unsafe fn from_raw(api: i64, host: i64) -> Result<Self> {
        let api = &*(api as usize as *const rexc_api);
        check_abi(api.abi_version, api.size)?;
        let _ = API.set(api);
        Ok(Host { api, raw: host as usize as *mut c_void })
    }

    /// The host's identity (its `RexcHost.nativePointer`), for telling hosts apart.
    pub fn id(&self) -> usize {
        self.raw as usize
    }

    pub fn module(&self, name: &str) -> Result<Module> {
        let name = cstring(name);
        let mut error = std::ptr::null_mut();
        let raw = unsafe { (self.api.module_bind)(self.raw, name.as_ptr(), &mut error) };
        if raw.is_null() {
            return Err(unsafe { Error::take(self.api, error) });
        }
        Ok(Module { inner: Arc::new(ModuleInner { api: self.api, raw }) })
    }

    /// Whether a shared library whose file name contains `name` is mapped into this process.
    pub fn is_library_loaded(&self, name: &str) -> bool {
        let name = cstring(name);
        unsafe { (self.api.is_library_loaded)(name.as_ptr()) != 0 }
    }
}

#[cfg(test)]
mod abi_tests {
    use super::*;

    #[test]
    fn same_version_and_a_table_at_least_as_long_is_accepted() {
        let size = std::mem::size_of::<rexc_api>() as u32;
        assert!(check_abi(sys::REXC_ANDROID_ABI_VERSION, size).is_ok());
        // A newer core that appended entries: still fine for this crate.
        assert!(check_abi(sys::REXC_ANDROID_ABI_VERSION, size + 16).is_ok());
    }

    #[test]
    fn another_major_version_or_a_shorter_table_is_refused() {
        let size = std::mem::size_of::<rexc_api>() as u32;
        assert_eq!(check_abi(sys::REXC_ANDROID_ABI_VERSION + 1, size).unwrap_err().code, "ERR_REXC_ABI");
        assert_eq!(check_abi(sys::REXC_ANDROID_ABI_VERSION - 1, size).unwrap_err().code, "ERR_REXC_ABI");
        // An older core without the last entries this crate calls.
        assert_eq!(check_abi(sys::REXC_ANDROID_ABI_VERSION, size - 8).unwrap_err().code, "ERR_REXC_ABI");
    }
}
