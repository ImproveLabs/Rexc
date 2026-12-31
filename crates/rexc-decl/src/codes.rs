//! The codes of every declaration error (REXC.md, "Diagnostics"): `REXC01xx` declaration structure, `REXC02xx` types,
//! `REXC03xx` names, `REXC04xx` generated output and configuration. Codes are stable; [`describe`] is what
//! `rexc-codegen explain` prints.

pub const SYNTAX: &str = "REXC0100";
pub const MODULE_SHAPE: &str = "REXC0101";
pub const MEMBER_SHAPE: &str = "REXC0102";
pub const ATTRIBUTE: &str = "REXC0103";
pub const EVENT_SHAPE: &str = "REXC0104";
pub const CONDITIONAL: &str = "REXC0105";
pub const MACRO_EXPANSION: &str = "REXC0106";
pub const ARITY: &str = "REXC0107";
pub const PROPERTY_SHAPE: &str = "REXC0108";
pub const TYPE_SHAPE: &str = "REXC0109";
pub const RUST_MODULE: &str = "REXC0110";
pub const RUST_FUNCTION: &str = "REXC0111";
pub const RUST_RESULT: &str = "REXC0211";
pub const UNION_TAG: &str = "REXC0212";
pub const TAGGED_CASE: &str = "REXC0213";
pub const ERROR_CODES: &str = "REXC0214";
pub const UNION_JS_SHAPES: &str = "REXC0215";
pub const JSON_SHAPE: &str = "REXC0221";
pub const COMMAND_SHAPE: &str = "REXC0222";

pub const NO_FORM: &str = "REXC0201";
pub const UNKNOWN_TYPE: &str = "REXC0202";
pub const BORROWING: &str = "REXC0203";
pub const NO_KOTLIN_WIDTH: &str = "REXC0204";
pub const NO_KOTLIN_TYPE: &str = "REXC0205";
pub const CLOSURE_POSITION: &str = "REXC0206";
pub const MAP_KEY: &str = "REXC0207";
pub const NO_KOTLIN_SLOT: &str = "REXC0209";
pub const JAVASCRIPT_UNION: &str = "REXC0210";
pub const SHARED_REF_POSITION: &str = "REXC0220";

pub const DUPLICATE_TYPE: &str = "REXC0301";
pub const DUPLICATE_MEMBER: &str = "REXC0302";
pub const RESERVED_NAME: &str = "REXC0303";

pub const SHARED_PACKAGE: &str = "REXC0401";
pub const STALE: &str = "REXC0402";
pub const PACKAGE: &str = "REXC0403";
pub const OUTPUT_COLLISION: &str = "REXC0404";
pub const CONSTANT_ATTRIBUTE: &str = "REXC0112";
pub const MODULE_FILE: &str = "REXC0113";
pub const CONSTANT_EXPRESSION: &str = "REXC0216";
pub const CONSTANT_OVERFLOW: &str = "REXC0217";
pub const CONSTANT_REPRESENTATION: &str = "REXC0218";
pub const LIFETIME_POSITION: &str = "REXC0219";
pub const AUDIENCE_CONFLICT: &str = "REXC0114";
pub const SERVICE_SHAPE: &str = "REXC0115";
pub const PROVIDER_SHAPE: &str = "REXC0116";
pub const START_SHAPE: &str = "REXC0117";
pub const INSTALLED_SHAPE: &str = "REXC0118";
pub const LAYOUT: &str = "REXC0119";

/// Every code with its description.
pub const ALL: &[(&str, &str)] = &[
    (LIFETIME_POSITION, "Use Arc<Object> in supported containers and pass each listener as a direct Box<dyn Listener> or Arc<dyn Listener> parameter."),
    (CONSTANT_ATTRIBUTE, "A public constant lists one or more of typescript, kotlin and swift."),
    (
        MODULE_FILE,
        "When `module-file` is configured in `[package.metadata.rexc]` or `[workspace.metadata.rexc]`, a Rexc module \
         must be written in that file.",
    ),
    (CONSTANT_EXPRESSION, "A constant uses an unsupported value, reference or expression."),
    (CONSTANT_OVERFLOW, "A numeric constant overflows its Rust type or uses invalid arithmetic."),
    (CONSTANT_REPRESENTATION, "An output language cannot represent the constant exactly."),
    (SYNTAX, "The source is not Rust that parses."),
    (MODULE_SHAPE, "A module trait is not generic, has no supertraits, and declares methods only."),
    (
        MEMBER_SHAPE,
        "A member takes `&self`, names its parameters, has no body, and is not generic, unsafe or variadic.",
    ),
    (ATTRIBUTE, "An attribute or attribute argument Rexc does not know, or a value it does not take."),
    (
        SERVICE_SHAPE,
        "A service (`#[rexc::service]`) is a public, non-generic `Send + Sync` trait whose methods take `&self` and \
         `dyn Trait` can call: not generic, not async, and naming neither `Self` nor `impl Trait` outside the receiver.",
    ),
    (
        PROVIDER_SHAPE,
        "A provider (`#[rexc::provide]`) is `impl Service for Type` on a public, non-generic type named alone, which \
         implements `Default`, with the service trait named by its path or imported by name.",
    ),
    (
        START_SHAPE,
        "A start hook (`#[rexc::start]`) is a public function, re-exported at the crate root, that takes nothing, \
         returns nothing, and is not generic, async, unsafe, extern or const.",
    ),
    (AUDIENCE_CONFLICT, "A declaration is marked both `rs` and `js`, or a member conflicts with its module's audience."),
    (EVENT_SHAPE, "An event (`#[rexc(event)]`) has no receiver, at most one payload parameter, and no result."),
    (INSTALLED_SHAPE, "An installed closure (`#[rexc(installed)]`) has no receiver, no result, and one or more owned `rexc::Closure` or `rexc::AsyncClosure` parameters."),
    (CONDITIONAL, "A conditional Rexc declaration or attribute, including a cfg-gated type a member uses: declare it unconditionally. Target a platform with `#[rexc(android)]` or `#[rexc(apple)]` on a member."),
    (
        MACRO_EXPANSION,
        "A declaration another macro produced: the generator reads source files, so write the declaration out.",
    ),
    (LAYOUT, "A `rexc_buffer::layout!` with a generated view (`#[rexc_buffer(kotlin)]`, `#[rexc_buffer(swift)]`) is unconditional, and the crate of each layout it nests generates that one's view."),
    (ARITY, "A member takes at most 8 parameters and a closure at most 8 arguments: past that, declare a record."),
    (PROPERTY_SHAPE, "A property (`#[rexc(get)]`) takes no parameters, returns its value, and is not async."),
    (TYPE_SHAPE, "A record has named fields, an enum unit variants, and neither is generic."),
    (RUST_MODULE, "A Rust-implemented module or object is an inherent impl of a concrete named type."),
    (RUST_FUNCTION, "Use safe Rust exports with named parameters and concrete types. Object and synchronous listener methods take &self."),
    (RUST_RESULT, "A fallible Rust export declares `Result<T, E>`, with a named `E` that implements `rexc::ErrorCodes`."),
    (UNION_TAG, "Set a union's JavaScript discriminator with one non-empty `#[rexc(tag = \"kind\")]` on the enum."),
    (TAGGED_CASE, "A tagged union case has named fields or carries one record, and cannot reuse the tag as a field name."),
    (ERROR_CODES, "A declared error enum uses unit or named-field variants with distinct, non-empty `#[rexc(code = \"…\")]` values."),
    (UNION_JS_SHAPES, "One union reaches JavaScript through both a Rust implementation and a platform implementation. Give each shape a separate union or keep the platform member Rust-only."),
    (JSON_SHAPE, "Rexc can't tell the JSON of a type with `rexc::Json` from its source: name the type whose JSON it has with `#[rexc(json = \"...\")]`."),
    (COMMAND_SHAPE, "The functions of an impl with `#[rexc::commands]` take `&self` and then owned values that JSON can carry, and have no type parameters. One with `#[rexc::test_export]` has no `self`, and may borrow with `&`."),
    (NO_FORM, "The type has no Kotlin, Swift and JavaScript form."),
    (UNKNOWN_TYPE, "A named type that no Rexc derive declares in the crate or a Rexc crate it depends on."),
    (BORROWING, "Parameters borrow (`&str`, `&[T]`, `&Record`); results and nested types are owned; never `&mut`."),
    (NO_KOTLIN_WIDTH, "`i8`, `i16` and `u64` have no Kotlin slot Rust can fill: use `i32` or `i64`."),
    (NO_KOTLIN_TYPE, "`rexc::Url` and `rexc::Date` have no Kotlin form: pass a string or milliseconds."),
    (CLOSURE_POSITION, "Pass a closure as a separate borrowed member parameter. Keep any accompanying data in a record."),
    (MAP_KEY, "A map's keys are strings."),
    (NO_KOTLIN_SLOT, "Android buffer slots require a non-null buffer. Write `&rexc::RexcBuffer` for a parameter or `rexc::RexcBuffer` for a result, and use an empty buffer for absence if the API reserves that value. A closure takes a buffer and never returns one there."),
    (JAVASCRIPT_UNION, "A member JavaScript calls reaches a union JavaScript cannot tell the cases of apart."),
    (
        SHARED_REF_POSITION,
        "A `rexc::SharedRef` is a member's parameter or result, or an optional one: never inside another type, and \
         only a synchronous closure takes or returns one.",
    ),
    (DUPLICATE_TYPE, "Two Rexc types share a name in the same output namespace, or an unqualified reference has more than one declaring crate."),
    (DUPLICATE_MEMBER, "Two members or events of a module would share a name in Rust, Kotlin, Swift or JavaScript."),
    (RESERVED_NAME, "A name the generated API uses itself, or a keyword: rename it with `#[rexc(name = \"...\")]`."),
    (
        SHARED_PACKAGE,
        "Kotlin modules of several packages reach one type or closure: name the package it goes to with \
         `kotlin-package` in `[package.metadata.rexc]`.",
    ),
    (STALE, "`generated/` is not what the declarations produce: run `rexc-codegen generate` and commit the result."),
    (
        PACKAGE,
        "The crate cannot be read: `cargo metadata` fails, it has no library target, or `[package.metadata.rexc]` \
         holds a key or value Rexc does not know.",
    ),
    (OUTPUT_COLLISION, "Generated files or exported names collide: choose distinct destinations or export names."),
];

/// The description of `code`.
pub fn describe(code: &str) -> Option<&'static str> {
    ALL.iter().find(|(c, _)| *c == code).map(|(_, d)| *d)
}
