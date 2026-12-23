//! Golden tests of the declaration reader: every row of REXC.md 5.4 (its canonical text and Android transport) and
//! every error code, each at the line and column of the declaration.

use rexc_decl::canonical::{fingerprint, member_text};
use rexc_decl::{codes, read_file, transport, MemberKind, TypeRef};

const SOURCE: &str = r#"
/// Where a counter starts.
#[derive(Debug, rexc::Record)]
pub struct Start { pub at: i32, pub label: Option<String> }

#[derive(rexc::Enum)]
pub enum Step { One, TenTimes }

#[derive(rexc::Union)]
pub enum Anchor { Room, Window(i32), Hand { left: bool, offset: f64 } }

/// Counts.
#[rexc::module(name = "Count", kotlin = "dev.example.CounterModule", swift = "Counter")]
pub trait Counter {
    /// Adds `by`.
    fn add(&self, by: i32) -> i32;
    fn reset(&self, start: &Start) -> rexc::Result<()>;
    async fn slowly(&self, steps: &[Step]) -> Vec<u8>;
    fn watch(&self, handler: &rexc::Closure<(i32, String), bool>);
    #[rexc(get, set)]
    fn anchor(&self) -> Option<Anchor>;
    #[rexc(event, observed)]
    fn changed(value: i32);
}
"#;

#[test]
fn a_trait_reads_as_its_members() {
    let declarations = read_file(SOURCE).unwrap();
    assert_eq!(declarations.types.len(), 3);
    let [module] = &declarations.modules[..] else { panic!("one module") };
    assert_eq!((module.name.as_str(), module.js_name.as_str()), ("Counter", "Count"));
    assert_eq!(module.kotlin_package(), Some("dev.example"));
    assert_eq!(module.swift.as_deref(), Some("Counter"));
    assert_eq!(module.doc.as_deref(), Some("Counts."));
    let names: Vec<_> = module.members.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["add", "reset", "slowly", "watch", "anchor", "changed"]);
    assert_eq!(module.members[0].doc.as_deref(), Some("Adds `by`."));
    assert_eq!(module.members[1].returns, TypeRef::Unit);
    assert_eq!(module.members[4].kind, MemberKind::Property { settable: true });
    assert_eq!(module.members[5].kind, MemberKind::Event { observed: true });

    let find = |name: &str| declarations.find(name);
    let texts: Vec<String> = module.members.iter().map(|m| member_text(m, &find)).collect();
    assert_eq!(
        texts,
        [
            "(i32)->i32",
            "(Start{at:i32,label:string?})->()",
            "async ([Step{one|tenTimes}])->bytes",
            "(fn(i32,string)->bool)->()",
            "()->Anchor(Room:tag|Window:i32|Hand:Hand{left:bool,offset:f64})?",
            "i32",
        ]
    );
    let shapes: Vec<Option<String>> = module.members.iter().map(transport::member).collect();
    assert_eq!(
        shapes,
        [Some("(I)I".into()), Some("(b)V".into()), Some("a(b)b".into()), Some("(f)V".into()), Some("()b".into()), None]
    );
    assert_eq!(transport::setter(&module.members[4]), "(b)V");
    assert_eq!(fingerprint("(i32,i32)->i32"), fingerprint("(i32,i32)->i32"));
    assert_eq!(fingerprint(""), "cbf29ce484222325");
}

/// One member `fn m(&self, p: <parameter>) -> <result>` of a module on both platforms.
fn member(parameter: &str, result: &str) -> (String, String, String) {
    let source = format!(
        "#[derive(rexc::Record)] pub struct R {{ pub x: i32 }}\n#[rexc::module(kotlin = \"a.M\", swift = \"M\")]\npub trait M {{ fn m(&self, p: {parameter}) -> {result}; }}"
    );
    let declarations = read_file(&source).unwrap_or_else(|e| panic!("{parameter} -> {result}: {e}"));
    let m = &declarations.modules[0].members[0];
    let find = |name: &str| declarations.find(name);
    (member_text(m, &find), transport::member(m).unwrap(), format!("{:?}", m.parameters[0].ty))
}

#[test]
fn every_declared_type_has_its_text_and_transport() {
    // (parameter, result, canonical text, shape)
    let rows = [
        ("bool", "bool", "(bool)->bool", "(Z)Z"),
        ("i32", "i32", "(i32)->i32", "(I)I"),
        ("i64", "i64", "(i64)->i64", "(J)J"),
        ("u8", "u16", "(u8)->u16", "(I)I"),
        ("u32", "u32", "(u32)->u32", "(J)J"),
        ("f32", "f64", "(f32)->f64", "(F)D"),
        ("&str", "String", "(string)->string", "(S)S"),
        ("Option<&str>", "Option<String>", "(string?)->string?", "(S)S"),
        ("&[u8]", "Vec<u8>", "(bytes)->bytes", "(B)B"),
        ("Option<&[u8]>", "Option<Vec<u8>>", "(bytes?)->bytes?", "(B)B"),
        ("&[i32]", "Vec<i32>", "([i32])->[i32]", "(N)b"),
        ("Option<&[i32]>", "Option<Vec<i32>>", "([i32]?)->[i32]?", "(b)b"),
        ("Option<&[i64]>", "Option<Vec<i64>>", "([i64]?)->[i64]?", "(b)b"),
        ("Option<&[f32]>", "Option<Vec<f32>>", "([f32]?)->[f32]?", "(b)b"),
        ("Option<&[f64]>", "Option<Vec<f64>>", "([f64]?)->[f64]?", "(b)b"),
        ("Option<&[bool]>", "Option<Vec<bool>>", "([bool]?)->[bool]?", "(b)b"),
        ("&[i64]", "Vec<f32>", "([i64])->[f32]", "(G)b"),
        ("&[f32]", "Vec<f64>", "([f32])->[f64]", "(R)b"),
        ("&[f64]", "Vec<bool>", "([f64])->[bool]", "(U)b"),
        ("&[bool]", "Vec<R>", "([bool])->[R{x:i32}]", "(O)b"),
        ("&[R]", "Option<R>", "([R{x:i32}])->R{x:i32}?", "(b)b"),
        ("Option<i32>", "Option<i64>", "(i32?)->i64?", "(b)b"),
        ("&HashMap<String, i32>", "HashMap<String, R>", "({string:i32})->{string:R{x:i32}}", "(b)b"),
        ("&R", "R", "(R{x:i32})->R{x:i32}", "(b)b"),
        ("Option<&R>", "()", "(R{x:i32}?)->()", "(b)V"),
        ("rexc::ActivityId", "rexc::ActivityId", "(activity)->activity", "(b)b"),
        ("&rexc::RexcBuffer", "rexc::RexcBuffer", "(buffer)->buffer", "(X)X"),
        ("&rexc::SharedRef", "Option<rexc::SharedRef>", "(ref)->ref?", "(P)P"),
        ("&rexc::Closure<(i32,), bool>", "()", "(fn(i32)->bool)->()", "(f)V"),
        ("&rexc::Closure<(&[u8], &str), Vec<u8>>", "()", "(fn(bytes,string)->bytes)->()", "(f)V"),
        ("&rexc::Closure<(Vec<u8>, String), Vec<u8>>", "()", "(fn(bytes,string)->bytes)->()", "(f)V"),
        ("&rexc::AsyncClosure<(String,), String>", "()", "(async fn(string)->string)->()", "(f)V"),
    ];
    for (parameter, result, text, shape) in rows {
        let (actual_text, actual_shape, _) = member(parameter, result);
        assert_eq!((actual_text.as_str(), actual_shape.as_str()), (text, shape), "{parameter} -> {result}");
    }
}

/// The error a declaration gets: `line:column: [CODE] message`.
fn error(source: &str) -> String {
    read_file(source).err().unwrap_or_else(|| panic!("no error for {source}")).to_string()
}

fn module_error(body: &str) -> String {
    error(&format!("#[rexc::module(kotlin = \"a.M\")]\npub trait M {{\n{body}\n}}\n"))
}

#[test]
fn every_code_is_raised_at_the_declaration() {
    let cases: &[(&str, String)] = &[
        (codes::SYNTAX, error("pub trait {")),
        (codes::MODULE_SHAPE, error("#[rexc::module]\npub trait M<T> {}")),
        (codes::MODULE_SHAPE, module_error("    type T;")),
        (codes::MEMBER_SHAPE, module_error("    fn f(&mut self);")),
        (codes::MEMBER_SHAPE, module_error("    fn f(&self) {}")),
        (codes::ATTRIBUTE, module_error("    #[rexc(fast)]\n    fn f(&self);")),
        (codes::ATTRIBUTE, error("#[rexc::module(colour = \"red\")]\npub trait M {}")),
        (codes::EVENT_SHAPE, module_error("    #[rexc(event)]\n    fn e(&self);")),
        (codes::EVENT_SHAPE, module_error("    #[rexc(event)]\n    fn e(a: i32, b: i32);")),
        (codes::CONDITIONAL, module_error("    #[cfg(test)]\n    fn f(&self);")),
        (
            codes::ARITY,
            module_error("    fn f(&self, a: i32, b: i32, c: i32, d: i32, e: i32, f: i32, g: i32, h: i32, i: i32);"),
        ),
        (codes::PROPERTY_SHAPE, module_error("    #[rexc(get)]\n    fn p(&self, a: i32) -> i32;")),
        (codes::TYPE_SHAPE, error("#[derive(rexc::Enum)]\npub enum E { A(i32) }")),
        (codes::NO_FORM, module_error("    fn f(&self, n: usize);")),
        (codes::UNKNOWN_TYPE, module_error("    fn f(&self, n: &other::Thing);")),
        (codes::BORROWING, module_error("    fn f(&self, s: String);")),
        (codes::BORROWING, module_error("    fn f(&self) -> &str;")),
        (codes::NO_KOTLIN_WIDTH, module_error("    fn f(&self) -> u64;")),
        (codes::NO_KOTLIN_TYPE, module_error("    fn f(&self, u: rexc::Url);")),
        (codes::CLOSURE_POSITION, module_error("    fn f(&self) -> rexc::Closure<(), ()>;")),
        (codes::BORROWING, module_error("    fn f(&self, c: &rexc::Closure<(&[i32],), ()>);")),
        (codes::BORROWING, module_error("    fn f(&self, c: &rexc::Closure<(&mut [u8],), ()>);")),
        (codes::BORROWING, module_error("    fn f(&self, c: &rexc::Closure<(Option<&str>,), ()>);")),
        (codes::BORROWING, module_error("    fn f(&self, c: &rexc::Closure<(i32,), &str>);")),
        (codes::BORROWING, module_error("    fn f(&self, c: &rexc::AsyncClosure<(&[u8],), ()>);")),
        (codes::CLOSURE_POSITION, module_error("    fn f(&self, c: Option<&rexc::Closure<(), ()>>);")),
        (
            codes::CLOSURE_POSITION,
            error("#[derive(rexc::Record)]\npub struct R { port: u16, end: rexc::Closure<(), ()> }"),
        ),
        (codes::MAP_KEY, module_error("    fn f(&self, m: &HashMap<i32, i32>);")),
        (codes::NO_KOTLIN_SLOT, module_error("    fn f(&self, b: Option<&rexc::RexcBuffer>);")),
        (codes::NO_KOTLIN_SLOT, module_error("    fn f(&self, make: &rexc::Closure<(), rexc::RexcBuffer>);")),
        (codes::NO_KOTLIN_SLOT, module_error("    fn f(&self, make: &rexc::Closure<(), Vec<rexc::RexcBuffer>>);")),
        (codes::NO_KOTLIN_SLOT, module_error("    fn f(&self, make: &rexc::AsyncClosure<(i32,), rexc::RexcBuffer>);")),
        (
            codes::DUPLICATE_MEMBER,
            module_error("    fn send_tick(&self);\n    #[rexc(name = \"sendTick\")]\n    fn other(&self);"),
        ),
        (codes::RESERVED_NAME, module_error("    fn get(&self);")),
        (codes::RESERVED_NAME, module_error("    fn when(&self);")),
        (codes::SHARED_REF_POSITION, module_error("    fn f(&self, r: &[rexc::SharedRef]);")),
        (codes::SHARED_REF_POSITION, module_error("    fn f(&self) -> Vec<rexc::SharedRef>;")),
        (codes::TYPE_SHAPE, error("#[derive(rexc::Record)]\npub struct R(i32);")),
        (codes::NO_FORM, error("#[derive(rexc::Record)]\npub struct R { n: usize }")),
    ];
    for (code, message) in cases {
        assert!(message.contains(&format!("[{code}]")), "expected {code}: {message}");
        assert!(rexc_decl::codes::describe(code).is_some(), "{code} has no description");
        if *code != codes::SYNTAX {
            // Every diagnostic names the declaration (and the member) and says what to write instead.
            assert!(message.contains("] `M") || message.contains("] `R") || message.contains("] `E"), "{message}");
            assert!(message.contains("\n= help: "), "no help: {message}");
        }
    }
    assert_eq!(
        module_error("    fn f(&mut self);"),
        "3:10: [REXC0102] `M::f`: a member takes `&self`: a module is shared, so a member never takes it by value or \
         `&mut`\n= help: write `&self`"
    );
    assert_eq!(
        error("#[derive(rexc::Union)]\npub enum U { A { n: usize } }"),
        "2:21: [REXC0201] `U::A.n`: `usize` has no Swift form\n= help: use a fixed-width integer (`i32`, `u64`, ...) \
         or a `String`"
    );
    assert_eq!(
        module_error("    fn f(&self, s: String);"),
        "3:20: [REXC0203] `M::f`: a parameter takes `String` borrowed\n= help: write `&str`"
    );
}

#[test]
fn records_under_a_cfg_gate_are_deferred() {
    let declarations =
        read_file("#[cfg(any(feature = \"extra\", test))]\n#[derive(rexc::Record)]\npub struct R { n: i32 }").unwrap();
    assert!(declarations.types.is_empty());
    assert_eq!(declarations.conditional_types["R"].diagnostic.code, codes::CONDITIONAL);
}

#[test]
fn only_hard_keywords_of_the_implementing_languages_are_refused() {
    // Modifier and contextual keywords are legal member and parameter names in Kotlin and Swift.
    let door = "#[rexc::module(kotlin = \"a.DoorModule\", swift = \"Door\")]\npub trait Door {\n    fn open(&self, open: bool, data: i32, value: i32, inner: bool, r#override: bool, r#final: bool) -> bool;\n    fn final_state(&self, get: i32, set: i32) -> i32;\n}\n";
    let declarations = read_file(door).unwrap();
    assert_eq!(declarations.modules[0].members[0].js_name, "open");
    // A hard keyword of a language the module is not implemented in is a legal name (`internal` is one of Swift's).
    read_file("#[rexc::module(kotlin = \"a.M\")]\npub trait M {\n    fn init(&self, repeat: i32, internal: bool);\n}\n")
        .unwrap();
    read_file("#[rexc::module(swift = \"M\")]\npub trait M {\n    fn when(&self, val: i32);\n}\n").unwrap();
    // A hard keyword of an implementing language is not.
    let swift = error("#[rexc::module(kotlin = \"a.M\", swift = \"M\")]\npub trait M {\n    fn init(&self);\n}\n");
    assert!(swift.contains("[REXC0303] `M::init`: `init` is a Swift keyword"), "{swift}");
    let kotlin =
        error("#[rexc::module(swift = \"M\", kotlin = \"a.M\")]\npub trait M {\n    fn f(&self, val: i32);\n}\n");
    assert!(kotlin.contains("[REXC0303] `M::f`: the parameter `val` is a Kotlin keyword"), "{kotlin}");
    // A module with no implementation yet is held to both.
    let both = error("#[rexc::module]\npub trait M {\n    fn f(&self, repeat: i32);\n}\n");
    assert!(both.contains("`repeat` is a Swift keyword"), "{both}");
}

#[test]
fn a_union_case_with_one_named_value_crosses_as_that_value() {
    // REXC.md 5.4: only a case with two or more values is a record named after the case.
    let source = "#[derive(rexc::Union)]\npub enum Knock { Once { loud: bool }, Twice { first: i32, second: i32 }, Gone }\n\n#[rexc::module(kotlin = \"a.DoorModule\")]\npub trait Door {\n    fn knock(&self, knock: &Knock);\n}\n";
    let declarations = read_file(source).unwrap();
    let find = |name: &str| declarations.find(name);
    assert_eq!(
        member_text(&declarations.modules[0].members[0], &find),
        "(Knock(Once:bool|Twice:Twice{first:i32,second:i32}|Gone:tag))->()"
    );
}

#[test]
fn a_closure_takes_at_most_eight_arguments() {
    let closure = |count: usize| {
        let types = vec!["i32"; count].join(", ");
        format!("    fn f(&self, c: &rexc::Closure<({types}), ()>);")
    };
    read_file(&format!("#[rexc::module(kotlin = \"a.M\")]\npub trait M {{\n{}\n}}\n", closure(8))).unwrap();
    let nine = module_error(&closure(9));
    assert!(nine.contains("[REXC0107] `M::f`: a closure takes at most 8 arguments"), "{nine}");
}

#[test]
fn a_property_and_a_function_of_one_javascript_name_fail() {
    let both = module_error(
        "    #[rexc(get)]\n    fn current(&self) -> i32;\n    #[rexc(name = \"current\")]\n    fn token(&self);",
    );
    assert!(both.contains("[REXC0302] `M::token`"), "{both}");
}

#[test]
fn a_member_named_as_a_derived_method_fails() {
    // A property's setter, an event's subscription and a mock's emitter are methods of the Rust caller API too.
    let setter = module_error("    #[rexc(get, set)]\n    fn last(&self) -> i32;\n    fn set_last(&self, n: i32);");
    assert!(setter.contains("[REXC0302]") && setter.contains("set_last"), "{setter}");
    let subscription = module_error("    #[rexc(event)]\n    fn drawn(n: i32);\n    fn on_drawn(&self);");
    assert!(subscription.contains("[REXC0302]") && subscription.contains("on_drawn"), "{subscription}");
    let emitter = module_error("    #[rexc(event)]\n    fn drawn(n: i32);\n    fn emit_drawn(&self);");
    assert!(emitter.contains("[REXC0302]") && emitter.contains("emit_drawn"), "{emitter}");
}

#[test]
fn a_union_that_holds_itself_is_named_inside_itself() {
    let source =
        "#[derive(rexc::Union)]\npub enum Json { Null, Number(f64), Items(Vec<Json>), Fields(HashMap<String, Json>) }\n";
    let declarations = read_file(source).unwrap();
    let find = |name: &str| declarations.find(name);
    assert_eq!(
        rexc_decl::canonical::type_text(&TypeRef::Named("Json".into()), &find),
        "Json(Null:tag|Number:f64|Items:[Json]|Fields:{string:Json})"
    );
}

#[test]
fn installed_closures_parse_and_check_shape_and_names() {
    let source = r#"
#[derive(rexc::Record)]
pub struct ProfileOptions {
    pub name: String,
}

#[rexc::module(kotlin = "a.FrameModule", swift = "Frame")]
pub trait Frame {
    #[rexc(installed)]
    fn profiles(
        create: rexc::Closure<(ProfileOptions,), bool>,
        release: rexc::Closure<(i64,), ()>,
    );

    #[rexc(installed)]
    fn decider(run: rexc::Closure<(i32,), i32>);

    #[rexc(installed)]
    fn loader(fetch: rexc::AsyncClosure<(String,), String>);
}
"#;
    let declarations = read_file(source).unwrap();
    let module = &declarations.modules[0];
    let find = |name: &str| declarations.find(name);

    assert_eq!(module.installed().count(), 3);
    let profiles = &module.members[0];
    assert_eq!(profiles.kind, MemberKind::Installed);
    assert_eq!(profiles.js_name, "profiles");
    assert_eq!(profiles.wire_name(), "installProfiles");
    assert!(profiles.callable_from_rust(module));
    assert!(!profiles.exported_to_javascript(module));
    assert_eq!(transport::member(profiles).as_deref(), Some("(ff)V"));
    assert_eq!(
        member_text(profiles, &find),
        "(fn(ProfileOptions{name:string})->bool,fn(i64)->())->()"
    );

    let decider = &module.members[1];
    assert_eq!(decider.wire_name(), "installDecider");
    assert_eq!(transport::member(decider).as_deref(), Some("(f)V"));
    assert_eq!(member_text(decider, &find), "(fn(i32)->i32)->()");

    let loader = &module.members[2];
    assert_eq!(loader.wire_name(), "installLoader");
    assert_eq!(member_text(loader, &find), "(async fn(string)->string)->()");

    // Shape errors.
    assert!(module_error("#[rexc(installed)] fn bad(&self, f: rexc::Closure<(), ()>);").contains("[REXC0118]"));
    assert!(module_error("#[rexc(installed)] fn bad(f: rexc::Closure<(), ()>) -> bool;").contains("[REXC0118]"));
    assert!(module_error("#[rexc(installed)] fn bad();").contains("[REXC0118]"));
    assert!(module_error("#[rexc(installed)] fn bad(x: i32);").contains("[REXC0118]"));
    assert!(module_error("#[rexc(installed)] fn bad(x: ());").contains("[REXC0118]"));
    assert!(module_error("#[rexc(installed)] fn bad(f: &rexc::Closure<(), ()>);").contains("[REXC0203]"));
    assert!(module_error("#[rexc(installed, event)] fn bad(f: rexc::Closure<(), ()>);").contains("[REXC0118]"));
    assert!(module_error("#[rexc(installed, js)] fn bad(f: rexc::Closure<(), ()>);").contains("[REXC0114]"));
    assert!(
        error("#[rexc::module(kotlin = \"a.M\", js)]\npub trait M { #[rexc(installed)] fn f(a: rexc::Closure<(), ()>); }")
            .contains("[REXC0114]")
    );

    // Name collision checks against derived names (`install_profiles`, `profilesOrNull`, `installProfiles`).
    assert!(
        module_error("#[rexc(installed)] fn profiles(a: rexc::Closure<(), ()>);\nfn install_profiles(&self);")
            .contains("[REXC0302]")
    );
    assert!(
        module_error("#[rexc(installed)] fn profiles(a: rexc::Closure<(), ()>);\nfn profiles_or_null(&self);")
            .contains("[REXC0302]")
    );
    assert!(
        module_error("#[rexc(installed)] fn profiles(a: rexc::Closure<(), ()>);\nfn profiles(&self);")
            .contains("[REXC0302]")
    );
}
