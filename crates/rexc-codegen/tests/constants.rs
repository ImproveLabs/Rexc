use std::path::PathBuf;

use rexc_codegen::project;

fn fixture(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rexc-constants-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"sample-crate\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/lib.rs"), source).unwrap();
    dir.join("Cargo.toml")
}

#[test]
fn renders_literals_arithmetic_arrays_and_records_in_the_selected_languages() {
    let manifest = fixture(
        "outputs",
        r#"
        const BASE: u32 = 3;
        mod values {
            pub const STEP: u32 = 2;
        }
        use crate::values::STEP as SHIFT;
        /// The longest name, in characters.
        #[rexc::constant(typescript, kotlin, swift)]
        pub const NAME_LENGTH: u32 = (BASE << SHIFT) * 4 + (7 % 3) - (2 / 2);
        #[rexc::constant(typescript, kotlin, swift)]
        pub const LICENSES: &[&str] = &["MIT", "Apache-2.0"];
        #[rexc::constant(typescript, kotlin, swift)]
        pub const BYTES: [u8; 2] = [1, 255];
        #[rexc::constant(typescript, kotlin, swift)]
        pub const EMPTY: [u8; 0] = [];
        #[rexc::constant(typescript, kotlin, swift)]
        pub const ON: bool = true;
        #[rexc::constant(typescript, kotlin, swift)]
        pub const NOTE: &str = "hello\n$world\0";
        #[rexc::constant(typescript, kotlin, swift)]
        pub const TENTH: f32 = 1.0 / 10.0;
        #[rexc::constant(typescript, kotlin, swift)]
        pub const RATIO: f64 = (3 as f64) / -2.0;
        #[rexc::constant(kotlin, swift)]
        pub const LARGE: u64 = 9007199254740993;
        #[rexc::constant(typescript, kotlin, swift)]
        pub const MIN: i8 = -128;
        #[rexc::constant(typescript)]
        pub const WRAPPED: u8 = 256u16 as u8;
        #[derive(rexc::Record)]
        pub struct Limits { pub max_width: u32, pub enabled: bool }
        #[rexc::constant(typescript, kotlin, swift)]
        pub const LIMITS: Limits = Limits { enabled: ON, max_width: NAME_LENGTH };
        #[rexc::module(swift = "Measurements")]
        pub trait Measurements { fn width(&self) -> u32; }
    "#,
    );
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    let ts = &files["typescript/constants.gen.ts"];
    for expected in [
        "The longest name, in characters.",
        "export const NAME_LENGTH = 48;",
        "export const LICENSES = [\"MIT\", \"Apache-2.0\"] as const;",
        "export const ON = true;",
        "export const TENTH = 0.10000000149011612;",
        "export const RATIO = -1.5;",
        "export const LIMITS = { \"maxWidth\": 48, \"enabled\": true } as const;",
        "export const WRAPPED = 0;",
    ] {
        assert!(ts.contains(expected), "missing {expected}: {ts}");
    }
    assert!(!ts.contains("import ") && !ts.contains("export const BASE") && !ts.contains("export const LARGE"));
    let kt = &files["kotlin/sample_crate/SampleCrateConstants.kt"];
    assert!(kt.contains("const val NAME_LENGTH: UInt = 48u") && kt.contains("val LICENSES = listOf<String>"));
    assert!(kt.contains("const val NOTE = \"hello\\n\\$world\\u0000\""));
    assert!(kt.contains("const val TENTH: Float = 0.1f") && kt.contains("listOf<UByte>(1u, 255u)"));
    assert!(kt.contains("val EMPTY = emptyList<UByte>()") && !kt.contains("WRAPPED"));
    assert!(kt.contains("const val LARGE: ULong = 9007199254740993uL"));
    let swift = &files["swift/SampleCrateConstants.swift"];
    assert!(
        swift.contains("public enum SampleCrateConstants")
            && swift.contains("public static let NAME_LENGTH = UInt32(48)")
    );
    assert!(swift.contains("public static let NOTE = \"hello\\n$world\\u{0}\""));
    assert!(swift.contains("public static let EMPTY = [] as [UInt8]") && !swift.contains("WRAPPED"));

    project::generate(&manifest, false).unwrap();
    project::generate(&manifest, true).unwrap();
    let file = manifest.with_file_name("src/lib.rs");
    let changed = std::fs::read_to_string(&file).unwrap().replace("const BASE: u32 = 3", "const BASE: u32 = 4");
    std::fs::write(file, changed).unwrap();
    let error = project::generate(&manifest, true).unwrap_err();
    assert!(error.contains("REXC0402") && error.contains("NAME_LENGTH"), "{error}");
    let changed = project::files(&project::read(&manifest).unwrap()).unwrap();
    assert_eq!(files["rexc.json"], changed["rexc.json"]);
    std::fs::remove_dir_all(manifest.parent().unwrap()).unwrap();
}

#[test]
fn reports_attribute_expression_overflow_and_representation_errors() {
    for (name, source, code) in [
        ("empty", "#[rexc::constant] pub const BAD: u32 = 1;", "REXC0112"),
        ("unknown", "#[rexc::constant(java)] pub const BAD: u32 = 1;", "REXC0112"),
        ("repeat", "#[rexc::constant(swift, swift)] pub const BAD: u32 = 1;", "REXC0112"),
        ("invalid-name", r#"#[rexc::constant(typescript, name = "first-name")] pub const BAD: u32 = 1;"#, "REXC0112"),
        ("reserved-name", r#"#[rexc::constant(typescript, name = "class")] pub const BAD: u32 = 1;"#, "REXC0112"),
        ("native-name", r#"#[rexc::constant(swift, name = "FIRST")] pub const BAD: u32 = 1;"#, "REXC0112"),
        (
            "duplicate-name",
            r#"#[rexc::constant(typescript, name = "FIRST", name = "SECOND")] pub const BAD: u32 = 1;"#,
            "REXC0112",
        ),
        ("private", "#[rexc::constant(swift)] const BAD: u32 = 1;", "REXC0112"),
        ("call", "#[rexc::constant(typescript)] pub const BAD: u32 = compute();", "REXC0216"),
        ("unknown-ref", "#[rexc::constant(typescript)] pub const BAD: u32 = other::VALUE;", "REXC0216"),
        ("cycle", "const OTHER: u32 = BAD; #[rexc::constant(typescript)] pub const BAD: u32 = OTHER;", "REXC0216"),
        (
            "non-record",
            "struct Other { x: u32 } #[rexc::constant(typescript)] pub const BAD: Other = Other { x: 1 };",
            "REXC0216",
        ),
        (
            "unknown-case",
            "#[derive(rexc::Enum)] pub enum Slot { Focus } #[rexc::constant(typescript)] pub const BAD: Slot = Slot::Gone;",
            "REXC0216",
        ),
        ("overflow", "#[rexc::constant(typescript)] pub const BAD: u8 = 255 + 1 - 1;", "REXC0217"),
        ("div-zero", "#[rexc::constant(typescript)] pub const BAD: u32 = 1 / 0;", "REXC0217"),
        ("shift", "#[rexc::constant(typescript)] pub const BAD: u8 = 1 << 8;", "REXC0217"),
        ("kotlin-wide", "#[rexc::constant(typescript, kotlin)] pub const BAD: u128 = 1 << 100;", "REXC0218"),
    ] {
        let manifest = fixture(name, source);
        let error = project::generate(&manifest, false).unwrap_err();
        assert!(
            error.contains(code) && error.contains("BAD") && error.contains("src/lib.rs") && error.contains("help:"),
            "{error}"
        );
        assert!(!manifest.parent().unwrap().join("generated").exists());
        std::fs::remove_dir_all(manifest.parent().unwrap()).unwrap();
    }
}

#[test]
fn enum_cases_read_as_the_generated_enum() {
    let manifest = fixture(
        "enums",
        r#"
        pub mod slots {
            #[derive(rexc::Enum)]
            pub enum Slot { Focus, HandInput, Default }
        }
        use slots::Slot;
        #[rexc::constant(typescript, kotlin, swift)]
        pub const FIRST: Slot = Slot::HandInput;
        #[rexc::constant(typescript, kotlin, swift)]
        pub const TICKED: &[Slot] = &[FIRST, slots::Slot::Default];
        #[rexc::constant(typescript)]
        pub const MAYBE: Option<Slot> = None;
        #[rexc::constant(typescript, kotlin, swift)]
        pub const NONE: [Slot; 0] = [];
        #[rexc::module(kotlin = "sample.modules.Ticks", swift = "Ticks")]
        pub trait Ticks { fn slot(&self) -> Slot; }
    "#,
    );
    let files = project::files(&project::read(&manifest).unwrap()).unwrap();
    for (path, expected) in [
        ("typescript/constants.gen.ts", "export const FIRST = \"handInput\";"),
        ("typescript/constants.gen.ts", "export const TICKED = [\"handInput\", \"default\"] as const;"),
        ("typescript/constants.gen.ts", "export const MAYBE: \"focus\" | \"handInput\" | \"default\" | null = null;"),
        ("kotlin/sample/modules/SampleCrateConstants.kt", "Slot.HAND_INPUT\n"),
        ("kotlin/sample/modules/SampleCrateConstants.kt", "Slot.HAND_INPUT, "),
        ("kotlin/sample/modules/SampleCrateConstants.kt", "Slot>()"),
        ("swift/SampleCrateConstants.swift", "public static let TICKED = [Slot.handInput, Slot.`default`]"),
        ("swift/SampleCrateConstants.swift", "public static let NONE = [] as [Slot]"),
    ] {
        assert!(files[path].contains(expected), "missing {expected}: {}", files[path]);
    }
    std::fs::remove_dir_all(manifest.parent().unwrap()).unwrap();
}

#[test]
fn constants_only_write_the_languages_they_list() {
    let manifest = fixture("one-language", "#[rexc::constant(typescript)] pub const FLAG: bool = false;");
    let project = project::read(&manifest).unwrap();
    let files = project::files(&project).unwrap();
    assert!(files.contains_key("typescript/constants.gen.ts"));
    assert!(!files.keys().any(|name| name.starts_with("swift/") || name.starts_with("kotlin/")));
    std::fs::remove_dir_all(manifest.parent().unwrap()).unwrap();
}

#[test]
fn typescript_values_keep_safe_numbers_readonly_tuples_and_nullable_types() {
    let manifest = fixture(
        "typescript-values",
        r#"
        #[rexc::constant(typescript)]
        pub const COUNT: usize = 2usize;
        #[rexc::constant(typescript)]
        pub const OFFSET: isize = -2isize;
        #[rexc::constant(typescript)]
        pub const UPPER: u64 = 9007199254740991;
        #[rexc::constant(typescript)]
        pub const LOWER: i64 = -9007199254740991;

        #[rexc::constant(typescript)]
        pub const PACKS: &[(&str, usize)] = &[("one", COUNT), ("two", COUNT + 1)];
        #[rexc::constant(typescript)]
        pub const NESTED: [((bool,), &[(&str, isize)]); 1] = [((true,), &[("value", OFFSET)])];
        #[rexc::constant(typescript)]
        pub const PRESENT: Option<u64> = Some(UPPER);
        #[rexc::constant(typescript)]
        pub const ABSENT: std::option::Option<&str> = Option::None;
        #[rexc::constant(typescript)]
        pub const MIXED: (&str, Option<usize>) = ("value", None);
        #[rexc::constant(typescript)]
        pub const EMPTY: &[Option<u32>] = &[];
        #[derive(rexc::Record)]
        pub struct Entry { pub class_id: Option<u32>, pub id: u32 }
        #[rexc::constant(typescript)]
        pub const RECORD: Option<Entry> = Some(Entry { class_id: None, id: 9 });
        #[rexc::constant(typescript)]
        pub const OPTIONAL_TUPLE: Option<(&str, usize)> = Some(("one", COUNT));

        mod first {
            #[rexc::constant(typescript, kotlin)]
            pub const MANIFEST: u32 = 1;
        }
        mod second {
            #[rexc::constant(typescript, name = "PACK_MANIFEST")]
            pub const MANIFEST: u32 = 2;
            #[rexc::constant(typescript)]
            pub const COPY: u32 = MANIFEST;
        }
    "#,
    );
    project::generate(&manifest, false).unwrap();
    let dir = manifest.parent().unwrap();
    let ts = std::fs::read_to_string(dir.join("generated/typescript/constants.gen.ts")).unwrap();
    for expected in [
        "export const COUNT = 2;",
        "export const OFFSET = -2;",
        "export const UPPER = 9007199254740991;",
        "export const LOWER = -9007199254740991;",
        r#"export const PACKS = [["one", 2], ["two", 3]] as const;"#,
        r#"export const NESTED = [[[true], [["value", -2]]]] as const;"#,
        "export const PRESENT: number | null = 9007199254740991 as const;",
        "export const ABSENT: string | null = null;",
        r#"export const MIXED: readonly [string, number | null] = ["value", null] as const;"#,
        "export const EMPTY: ReadonlyArray<number | null> = [] as const;",
        r#"export const RECORD: { readonly "classId": number | null; readonly "id": number } | null = { "classId": null, "id": 9 } as const;"#,
        r#"export const OPTIONAL_TUPLE: readonly [string, number] | null = ["one", 2] as const;"#,
        "export const MANIFEST = 1;",
        "export const PACK_MANIFEST = 2;",
        "export const COPY = 2;",
    ] {
        assert!(ts.contains(expected), "missing {expected}: {ts}");
    }
    let kotlin =
        std::fs::read_to_string(dir.join("generated/android/kotlin/sample_crate/SampleCrateConstants.kt")).unwrap();
    assert!(kotlin.contains("const val MANIFEST: UInt = 1u") && !kotlin.contains("PACK_MANIFEST"));

    std::fs::write(
        dir.join("usage.ts"),
        r#"
        import { ABSENT, EMPTY, MIXED, PACKS, PRESENT } from "./generated/typescript/constants.gen";
        type Equal<A, B> = [A, B] extends [B, A] ? true : false;
        const types: [
            Equal<typeof PRESENT, number | null>,
            Equal<typeof ABSENT, string | null>,
            Equal<typeof MIXED, readonly [string, number | null]>,
            Equal<typeof EMPTY, ReadonlyArray<number | null>>
        ] = [true, true, true, true];
        const [name, count]: readonly [string, number] = PACKS[0];
        // @ts-expect-error A tuple field is readonly.
        PACKS[0][1] = count;
        void [types, name];
        "#,
    )
    .unwrap();
    let output = std::process::Command::new(std::env::var_os("TSC").unwrap_or_else(|| "tsc".into()))
        .current_dir(dir)
        .args(["--strict", "--noEmit", "--target", "ES2022", "usage.ts"])
        .output()
        .expect("run tsc (set TSC to its path)");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn typescript_rejects_unsafe_integers_and_reports_both_paths_for_collisions() {
    let outside = [
        ("signed-below", "pub const OUTSIDE: i64 = -9007199254740992;"),
        ("unsigned-above", "pub const OUTSIDE: u64 = 9007199254740992;"),
        ("primitive-limit", "pub const OUTSIDE: u64 = u64::MAX;"),
        ("nested", "pub const OUTSIDE: &[(&str, Option<i64>)] = &[(\"wide\", Some(i64::MAX))];"),
    ];
    let pointer_limits = [
        ("usize-above", "pub const OUTSIDE: usize = usize::MAX;"),
        ("isize-below", "pub const OUTSIDE: isize = isize::MIN;"),
    ];
    let pointer_limits = if usize::BITS == 64 { &pointer_limits[..] } else { &[] };
    for &(fixture_name, value) in outside.iter().chain(pointer_limits) {
        let manifest = fixture(fixture_name, &format!("#[rexc::constant(typescript)] {value}"));
        let error = project::generate(&manifest, false).unwrap_err();
        assert!(
            error.contains("REXC0218") && error.contains("OUTSIDE") && error.contains("Number.MAX_SAFE_INTEGER"),
            "{error}"
        );
        assert!(!manifest.parent().unwrap().join("generated").exists());
        std::fs::remove_dir_all(manifest.parent().unwrap()).unwrap();
    }
    for (fixture_name, second) in [
        ("collision", "#[rexc::constant(typescript)] pub const MANIFEST: u32 = 2;"),
        ("renamed-collision", "#[rexc::constant(typescript, name = \"MANIFEST\")] pub const COPY: u32 = 2;"),
    ] {
        let source = format!(
            "mod first {{ #[rexc::constant(typescript)] pub const MANIFEST: u32 = 1; }} mod second {{ {second} }}"
        );
        let manifest = fixture(fixture_name, &source);
        let error = project::generate(&manifest, false).unwrap_err();
        let second_path = if fixture_name == "collision" { "second::MANIFEST" } else { "second::COPY" };
        assert!(
            error.contains("REXC0404") && error.contains("first::MANIFEST") && error.contains(second_path),
            "{error}"
        );
        std::fs::remove_dir_all(manifest.parent().unwrap()).unwrap();
    }
}

#[test]
fn tables_of_other_crates_and_cases_with_fields_reach_typescript_with_their_types() {
    let dir = std::env::temp_dir().join(format!("rexc-constants-tables-{}", std::process::id()));
    let krate = |name: &str, dependencies: &str, files: &[(&str, &str)]| {
        let root = dir.join(name);
        std::fs::create_dir_all(root.join("src")).unwrap();
        let rexc = concat!(env!("CARGO_MANIFEST_DIR"), "/../rexc");
        std::fs::write(
            root.join("Cargo.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nrexc = {{ path = {rexc:?} }}\n{dependencies}\n[workspace]\n"),
        )
        .unwrap();
        for (file, source) in files {
            std::fs::write(root.join("src").join(file), source).unwrap();
        }
        root.join("Cargo.toml")
    };
    krate(
        "sample-themes",
        "",
        &[
            (
                "lib.rs",
                "mod colors;\nmod kinds;\nmod plain;\npub use colors::{BACKGROUNDS, NAMES as THEME_NAMES};\npub use kinds::*;\npub use plain::*;",
            ),
            (
                "colors.rs",
                r#"
                #[rexc::constant(typescript)]
                pub const BACKGROUNDS: [i64; 2] = [0xFF1E_1E1E, 0xFFFD_F6E3];
                pub const NAMES: &[&str] = &["dark", "light"];
                "#,
            ),
            (
                "kinds.rs",
                r#"
                /// How a choice shows.
                #[derive(rexc::Constant)]
                pub enum Shown { InList, Gallery }
                #[derive(rexc::Constant)]
                pub struct Choice {
                    /// What is stored.
                    pub value: &'static str,
                    pub color: Option<u32>,
                    pub shown: Shown,
                }
                "#,
            ),
            (
                "plain.rs",
                r#"
                use crate::kinds::*;
                pub const PLAIN: Choice = Choice { value: "", color: None, shown: Shown::InList };
                "#,
            ),
        ],
    );
    let manifest = krate(
        "sample-settings",
        "sample-themes = { path = \"../sample-themes\" }",
        &[
            ("lib.rs", "mod choices;\nmod schema;\nmod settings;\npub use settings::*;"),
            (
                "schema.rs",
                r#"
                use sample_themes::Choice;
                #[derive(rexc::Constant)]
                #[rexc(tag = "kind")]
                pub enum Control {
                    Heading,
                    Toggle { default: bool },
                    PickOne { options: &'static [Choice], max_length: Option<u32> },
                    Slider(Range),
                }
                #[derive(rexc::Record)]
                pub struct Range { pub min: f64, pub max: f64 }
                "#,
            ),
            (
                "choices.rs",
                r#"
                use sample_themes::{Choice, Shown, BACKGROUNDS, PLAIN, THEME_NAMES};
                pub const THEMES: &[Choice] = &[
                    Choice { value: THEME_NAMES[0], color: Some(BACKGROUNDS[0] as u32), ..PLAIN },
                    Choice { shown: Shown::Gallery, value: THEME_NAMES[1], ..PLAIN },
                ];
                "#,
            ),
            (
                "settings.rs",
                r#"
                use crate::choices::*;
                use crate::schema::*;
                #[rexc::constant(typescript)]
                pub const CONTROLS: &[Control] = &[
                    Control::Heading,
                    Control::Toggle { default: true },
                    Control::PickOne { options: THEMES, max_length: None },
                    Control::Slider(Range { min: 0.5, max: 2.0 }),
                ];
                #[rexc::constant(typescript)]
                pub const SHOWN: sample_themes::Shown = sample_themes::Shown::Gallery;
                "#,
            ),
        ],
    );
    project::generate(&manifest, false).unwrap();
    let root = manifest.parent().unwrap();
    let ts = std::fs::read_to_string(root.join("generated/typescript/constants.gen.ts")).unwrap();
    for expected in [
        "export interface Choice {\n  /** What is stored. */\n  readonly value: string;\n  readonly color?: number;\n  readonly shown: Shown;\n}\n",
        "/** How a choice shows. */\nexport type Shown =\n  | \"inList\"\n  | \"gallery\";\n",
        "  | { readonly kind: \"pickOne\"; readonly options: ReadonlyArray<Choice>; readonly maxLength?: number }\n",
        "  | { readonly kind: \"slider\" } & { readonly \"min\": number; readonly \"max\": number };\n",
        "export const CONTROLS: ReadonlyArray<Control> = [\n  { \"kind\": \"heading\" },\n  { \"kind\": \"toggle\", \"default\": true },\n",
        "{ \"value\": \"dark\", \"color\": 4280163870, \"shown\": \"inList\" }, { \"value\": \"light\", \"shown\": \"gallery\" }",
        "  { \"kind\": \"slider\", \"min\": 0.5, \"max\": 2.0 },\n] as const;\n",
        "  { \"kind\": \"pickOne\", \"options\": [",
        "export const SHOWN: Shown = \"gallery\" as const;",
    ] {
        assert!(ts.contains(expected), "missing {expected}: {ts}");
    }
    std::fs::write(
        root.join("usage.ts"),
        r#"
        import { CONTROLS, SHOWN, type Choice } from "./generated/typescript/constants.gen";
        const shown: "inList" | "gallery" = SHOWN;
        const values = CONTROLS.flatMap((control): readonly Choice[] => (control.kind === "pickOne" ? control.options : []));
        const widths = CONTROLS.map((control) => (control.kind === "slider" ? control.max - control.min : 0));
        void [shown, values, widths];
        "#,
    )
    .unwrap();
    let output = std::process::Command::new(std::env::var_os("TSC").unwrap_or_else(|| "tsc".into()))
        .current_dir(root)
        .args(["--strict", "--noEmit", "--target", "ES2022", "usage.ts"])
        .output()
        .expect("run tsc (set TSC to its path)");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    // A change in the other crate makes this one's file stale.
    let colors = dir.join("sample-themes/src/colors.rs");
    let changed = std::fs::read_to_string(&colors).unwrap().replace("0xFF1E_1E1E", "0xFF00_0000");
    std::fs::write(colors, changed).unwrap();
    assert!(project::generate(&manifest, true).unwrap_err().contains("REXC0402"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn says_what_is_wrong_with_a_table() {
    let types = r#"
        #[derive(rexc::Constant)] pub struct Item { pub name: &'static str, pub size: u32 }
        #[derive(rexc::Constant)] pub enum Shape { Dot, Line { length: u32 }, Named(Item), Raw(u32) }
        #[derive(rexc::Constant)] pub enum Side { Left, Right }
        const SIZES: [u32; 2] = [1, 2];
    "#;
    for (name, constant, code) in [
        ("missing", "#[rexc::constant(typescript)] pub const BAD: Item = Item { name: \"a\" };", "REXC0216"),
        (
            "extra",
            "#[rexc::constant(typescript)] pub const BAD: Shape = Shape::Line { length: 1, width: 2 };",
            "REXC0216",
        ),
        ("no-fields", "#[rexc::constant(typescript)] pub const BAD: Shape = Shape::Line;", "REXC0216"),
        ("scalar-case", "#[rexc::constant(typescript)] pub const BAD: Shape = Shape::Raw(1);", "REXC0216"),
        ("past-end", "#[rexc::constant(typescript)] pub const BAD: u32 = SIZES[2];", "REXC0216"),
        ("index-type", "#[rexc::constant(typescript)] pub const BAD: u8 = SIZES[0];", "REXC0216"),
        ("native-case", "#[rexc::constant(kotlin)] pub const BAD: Shape = Shape::Dot;", "REXC0218"),
        ("native-enum", "#[rexc::constant(swift)] pub const BAD: Side = Side::Left;", "REXC0218"),
        ("tag", "#[derive(rexc::Constant)] pub enum BAD { A { r#type: u32 } }", "REXC0109"),
        ("generic", "#[derive(rexc::Constant)] pub struct BAD<'a> { name: &'a str }", "REXC0109"),
    ] {
        let manifest = fixture(&format!("table-{name}"), &format!("{types}{constant}"));
        let error = project::generate(&manifest, false).unwrap_err();
        assert!(error.contains(code) && error.contains("BAD") && error.contains("help:"), "{name}: {error}");
        std::fs::remove_dir_all(manifest.parent().unwrap()).unwrap();
    }
}
