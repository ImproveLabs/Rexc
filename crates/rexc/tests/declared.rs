//! A module declared with `#[rexc::module]`: the API it expands to, bound on the Apple backend to a vtable of ABI
//! version 2 that this test exports in place of Swift's, and to a mock with the `mock` feature. On the Android backend
//! without `mock` there is no host to bind, so the file is empty there.
#![cfg(any(feature = "mock", all(target_vendor = "apple", not(feature = "jvm"))))]

#[path = "fixtures/counters.rs"]
mod counters;
use counters::*;

#[test]
fn signatures_are_the_declarations() {
    let declarations = rexc_decl::read_file(include_str!("fixtures/counters.rs")).unwrap();
    let module = &declarations.modules[0];
    let find = |n: &str| declarations.find(n);
    let signatures = Counter::signatures();
    for member in &module.members {
        let signature = signatures.iter().find(|s| s.name == member.js_name).unwrap();
        assert_eq!(signature.text, rexc_decl::canonical::member_text(member, &find));
        assert_eq!(signature.shape.map(str::to_string), rexc_decl::transport::member(member));
    }
    let setter = signatures.iter().find(|s| s.kind == rexc::wire::Kind::Setter).unwrap();
    assert_eq!(setter.text, "(i32)->()");
    assert_eq!(setter.android().unwrap(), rexc::wire::android_binding("(I)V", "(i32)->()"));
    assert_eq!(signatures.iter().find(|s| s.name == "reset").unwrap().text, "(Start{at:i32,label:string})->string");
}

#[test]
fn union_case_sharing_nested_type_name_matches_declaration() {
    #[derive(rexc::Enum)]
    enum WindowAction {
        Close,
        Undo,
    }

    #[derive(rexc::Union)]
    enum Dispatch {
        WindowAction { window: Option<i32>, action: WindowAction },
    }

    let source = r#"
        #[derive(rexc::Enum)]
        pub enum WindowAction { Close, Undo }
        #[derive(rexc::Union)]
        pub enum Dispatch { WindowAction { window: Option<i32>, action: WindowAction } }
    "#;
    let declarations = rexc_decl::read_file(source).unwrap();
    let find = |n: &str| declarations.find(n);
    let expected = rexc_decl::canonical::type_text(&rexc_decl::TypeRef::Named("Dispatch".into()), &find);
    let actual = rexc::wire::Text::of::<Dispatch>();
    assert_eq!(actual, expected);
    assert_eq!(actual, "Dispatch(WindowAction:WindowAction{window:i32?,action:WindowAction{close|undo}})");
}

#[cfg(feature = "mock")]
mod mocked {
    use super::*;

    struct Fake;

    impl CounterMock for Fake {
        fn add(&self, a: i32, b: i32) -> rexc::Result<i32> {
            Ok(a + b)
        }
        fn greet(&self, name: &str) -> rexc::Result<String> {
            Ok(format!("hello {name}"))
        }
    }

    #[test]
    fn calls_reach_the_mock() {
        let counter = Counter::get();
        assert_eq!(counter.add(1, 2).unwrap_err().code, "ERR_REXC_NOT_MOCKED");
        let _mock = Counter::mock(Fake);
        assert_eq!(counter.add(1, 2).unwrap(), 3);
        assert_eq!(counter.greet("rexc").unwrap(), "hello rexc");
        assert_eq!(counter.count().unwrap_err().code, "ERR_REXC_NOT_MOCKED");
    }
}

#[cfg(all(target_vendor = "apple", not(feature = "jvm"), not(feature = "mock")))]
mod apple {
    use super::*;
    use rexc::apple::{MemberEntry, RexcBuf, VTable};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicI32, Ordering};

    extern "C" {
        fn malloc(size: usize) -> *mut c_void;
    }

    /// Bytes Rust frees with `free`, as Swift hands them over.
    fn given(bytes: &[u8], out: *mut RexcBuf) {
        unsafe {
            let ptr = malloc(bytes.len().max(1)) as *mut u8;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            std::ptr::write(out, RexcBuf { ptr, len: bytes.len(), cap: bytes.len() });
        }
    }

    static COUNT: AtomicI32 = AtomicI32::new(0);

    extern "C" fn add(_: *const c_void, a: i32, b: i32, _: *mut RexcBuf) -> i32 {
        a + b
    }

    extern "C" fn fail(_: *const c_void, code: i32, error: *mut RexcBuf) -> i64 {
        let mut writer = rexc::Writer::new();
        rexc::Encode::encode(&format!("ERR_{code}"), &mut writer);
        rexc::Encode::encode("failed", &mut writer);
        given(writer.bytes(), error);
        0
    }

    extern "C" fn greet(_: *const c_void, args: *const u8, len: usize, out: *mut RexcBuf) -> i32 {
        let name: String = rexc::decode_all(unsafe { std::slice::from_raw_parts(args, len) }).unwrap();
        let mut writer = rexc::Writer::new();
        rexc::Encode::encode(&format!("hello {name}"), &mut writer);
        given(writer.bytes(), out);
        0
    }

    extern "C" fn reset(_: *const c_void, args: *const u8, len: usize, out: *mut RexcBuf) -> i32 {
        let start: Start = rexc::decode_all(unsafe { std::slice::from_raw_parts(args, len) }).unwrap();
        COUNT.store(start.at, Ordering::SeqCst);
        let mut writer = rexc::Writer::new();
        rexc::Encode::encode(&start.label, &mut writer);
        given(writer.bytes(), out);
        0
    }

    extern "C" fn count(_: *const c_void, _: *mut RexcBuf) -> i32 {
        COUNT.load(Ordering::SeqCst)
    }

    extern "C" fn set_count(_: *const c_void, value: i32, _: *mut RexcBuf) {
        COUNT.store(value, Ordering::SeqCst);
    }

    extern "C" fn instance() -> *const c_void {
        8 as *const c_void
    }

    const fn member(
        name: &'static std::ffi::CStr,
        text: &str,
        entry: *const c_void,
        kind: u32,
        abi: u32,
    ) -> MemberEntry {
        MemberEntry { name: name.as_ptr(), fingerprint: rexc::wire::fingerprint(text), entry, kind, abi }
    }

    fn table<const N: usize>(members: [MemberEntry; N]) -> *const VTable {
        let members: &'static [MemberEntry; N] = Box::leak(Box::new(members));
        Box::leak(Box::new(VTable {
            abi_version: rexc::apple::ABI_VERSION,
            count: N as u32,
            instance,
            members: members.as_ptr(),
        }))
    }

    #[no_mangle]
    extern "C" fn rexc_apple_Counter_vtable() -> *const VTable {
        static TABLE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        *TABLE.get_or_init(|| {
            table([
                member(c"add", "(i32,i32)->i32", add as *const c_void, 0, 0),
                member(c"fail", "(i32)->i64", fail as *const c_void, 0, 0),
                member(c"greet", "(string)->string", greet as *const c_void, 0, 1),
                member(c"reset", "(Start{at:i32,label:string})->string", reset as *const c_void, 0, 1),
                member(c"count", "()->i32", count as *const c_void, 1, 0),
                member(c"set:count", "(i32)->()", set_count as *const c_void, 2, 0),
            ]) as usize
        }) as *const VTable
    }

    #[no_mangle]
    extern "C" fn rexc_apple_Drifted_vtable() -> *const VTable {
        static TABLE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        *TABLE.get_or_init(|| table([member(c"add", "(i64,i64)->i64", add as *const c_void, 0, 0)]) as usize)
            as *const VTable
    }

    #[no_mangle]
    extern "C" fn rexc_apple_Missing_vtable() -> *const VTable {
        static TABLE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        *TABLE.get_or_init(|| table([member(c"add", "(i32,i32)->i32", add as *const c_void, 0, 0)]) as usize)
            as *const VTable
    }

    #[test]
    fn calls_reach_the_vtable() {
        let counter = Counter::get();
        assert_eq!(counter.add(2, 3).unwrap(), 5);
        let error = counter.fail(7).unwrap_err();
        assert_eq!((error.code.as_str(), error.message.as_str()), ("ERR_7", "failed"));
        assert_eq!(counter.greet("rexc").unwrap(), "hello rexc");
        assert_eq!(counter.reset(&Start { at: 4, label: "four".into() }).unwrap(), "four");
        assert_eq!(counter.count().unwrap(), 4);
        counter.set_count(9).unwrap();
        assert_eq!(counter.count().unwrap(), 9);
    }

    #[test]
    fn binding_checks_each_member() {
        let drift = Drifted::try_get().err().unwrap();
        assert_eq!(drift.code, "ERR_REXC_DRIFT");
        assert!(drift.message.contains("Drifted.add"), "{}", drift.message);
        let missing = Missing::try_get().err().unwrap();
        assert_eq!(missing.code, "ERR_REXC_NO_MEMBER");
        assert!(missing.message.contains("gone"), "{}", missing.message);
    }
}
