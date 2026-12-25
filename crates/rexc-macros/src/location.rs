//! Opt-in `module-file` enforcement for `#[rexc::module]`.
//!
//! By default, `#[rexc::module]` is allowed in any `.rs` file of a crate. When `[package.metadata.rexc] module-file`
//! or `[workspace.metadata.rexc] module-file` is explicitly configured, `#[rexc::module]` inside the library's source
//! tree (`<source_dir>`, the parent directory of `[lib].path`, defaulting to `src/lib.rs`) must live in
//! `<source_dir>/<module-file>`. A span with no file (rust-analyzer) is accepted, and so is any file outside the
//! library's source tree (`tests/`, `__tests__/`, `examples/`, `benches/`, `build.rs`, `target/`, `generated/`, and
//! `OUT_DIR`). A Flatcap package counts as a crate, though it is a module of one: see [`package_of`].

use std::path::{Component, Path, PathBuf};

use proc_macro::TokenStream;

const DEFAULT_LIB_PATH: &str = "src/lib.rs";
/// Where a Flatcap crate lists the packages that are its modules, and the entry file each has.
const FLATCAP_PACKAGES: &str = "package.metadata.flatcap";
const FLATCAP_LIB_PATH: &str = "+.rs";
const ROOT_EXEMPT_DIRS: &[&str] = &["tests", "__tests__", "examples", "benches", "target", "generated"];

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Expected {
    pub(crate) path: PathBuf,
    pub(crate) relative: String,
}

/// `Some(expected)` when `module-file` is configured, `path` is inside its crate's library source tree (and not
/// exempt), and `path` is not the expected module file.
pub(crate) fn misplaced(path: &Path) -> Option<Expected> {
    let path = normalize(path);
    let crate_root = normalize(&crate_root(&path)?);
    let manifest_text = std::fs::read_to_string(crate_root.join("Cargo.toml")).ok()?;
    let mut manifest = parse_manifest(&manifest_text);
    let root = if manifest.packages.is_empty() {
        crate_root.clone()
    } else {
        let package = package_of(&path, &crate_root, &manifest.packages)?;
        manifest.lib_path = Some(FLATCAP_LIB_PATH.to_string());
        manifest.package_module_file = package.module_file;
        crate_root.join(&package.path)
    };

    let lib_path = manifest.lib_path.as_deref().unwrap_or(DEFAULT_LIB_PATH);
    let lib_full = normalize(&root.join(lib_path));
    let source_dir = lib_full.parent().map(Path::to_path_buf).unwrap_or_else(|| root.clone());

    if !path.starts_with(&source_dir) {
        return None;
    }

    if source_dir == root {
        let rel = path.strip_prefix(&root).ok()?;
        if is_root_exempt(rel) {
            return None;
        }
    }

    let module_file = manifest.package_module_file.clone().or_else(|| workspace_module_file(&crate_root, &manifest))?;

    let expected = normalize(&source_dir.join(&module_file));
    if path == expected {
        return None;
    }

    let relative = expected
        .strip_prefix(&root)
        .unwrap_or(&expected)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");

    Some(Expected { path: expected, relative })
}

/// The Flatcap package that `path` is in: the deepest of those in the crate's `[package.metadata.flatcap]`, since a
/// package can be in the folder of another.
fn package_of(path: &Path, crate_root: &Path, packages: &[Package]) -> Option<Package> {
    let holding = packages.iter().filter(|package| path.starts_with(crate_root.join(&package.path)));
    holding.max_by_key(|package| Path::new(&package.path).components().count()).cloned()
}

fn is_root_exempt(rel: &Path) -> bool {
    if rel == Path::new("build.rs") {
        return true;
    }
    let mut components = rel.components();
    if let Some(Component::Normal(first)) = components.next() {
        if components.next().is_some() {
            if let Some(name) = first.to_str() {
                if ROOT_EXEMPT_DIRS.contains(&name) {
                    return true;
                }
            }
        }
    }
    false
}

fn workspace_module_file(root: &Path, own: &ManifestInfo) -> Option<String> {
    if own.has_workspace {
        return own.workspace_module_file.clone();
    }
    let mut dir = root.parent()?;
    loop {
        let candidate = dir.join("Cargo.toml");
        if candidate.is_file() {
            if let Ok(text) = std::fs::read_to_string(&candidate) {
                let info = parse_manifest(&text);
                if info.has_workspace {
                    return info.workspace_module_file;
                }
            }
        }
        dir = dir.parent()?;
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(component);
                }
            }
            other => out.push(other),
        }
    }
    out
}

#[derive(Default)]
struct ManifestInfo {
    lib_path: Option<String>,
    package_module_file: Option<String>,
    workspace_module_file: Option<String>,
    has_workspace: bool,
    packages: Vec<Package>,
}

/// A package that is a module of the crate, as Flatcap lists it.
#[derive(Clone, Default)]
struct Package {
    path: String,
    module_file: Option<String>,
}

fn parse_manifest(text: &str) -> ManifestInfo {
    let mut info = ManifestInfo::default();
    let mut section = String::new();
    let mut in_multiline: Option<&str> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if let Some(delim) = in_multiline {
            if line.contains(delim) {
                in_multiline = None;
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("[[") {
            let header = strip_comment(rest).trim();
            if let Some(name) = header.strip_suffix("]]") {
                section = normalize_key_path(name);
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let header = strip_comment(rest).trim();
            if let Some(name) = header.strip_suffix(']') {
                section = normalize_key_path(name);
                if section == "workspace" || section.starts_with("workspace.") {
                    info.has_workspace = true;
                }
            }
            continue;
        }
        let Some((raw_key, raw_value)) = split_key_value(line) else {
            continue;
        };
        let value = raw_value.trim();
        if value.starts_with("\"\"\"") {
            if !value[3..].contains("\"\"\"") {
                in_multiline = Some("\"\"\"");
            }
            continue;
        }
        if value.starts_with("'''") {
            if !value[3..].contains("'''") {
                in_multiline = Some("'''");
            }
            continue;
        }
        let key_path = normalize_key_path(raw_key);
        let full_key = if section.is_empty() { key_path } else { format!("{section}.{key_path}") };
        if full_key.starts_with("workspace.") {
            info.has_workspace = true;
        }
        if section == FLATCAP_PACKAGES {
            let mut package = Package::default();
            inline_strings(value, "", &mut |key, string| match key {
                "path" => package.path = string,
                "metadata.rexc.module-file" => package.module_file = Some(string),
                _ => {}
            });
            info.packages.push(package);
        } else if let Some(parsed) = parse_toml_string(value) {
            match full_key.as_str() {
                "lib.path" => info.lib_path = Some(parsed),
                "package.metadata.rexc.module-file" => info.package_module_file = Some(parsed),
                "workspace.metadata.rexc.module-file" => info.workspace_module_file = Some(parsed),
                _ => {}
            }
        }
    }
    info
}

/// Gives `found` each string in an inline table, with its keys joined by dots, and returns what follows the table.
fn inline_strings<'a>(table: &'a str, prefix: &str, found: &mut impl FnMut(&str, String)) -> Option<&'a str> {
    let mut rest = table.trim_start().strip_prefix('{')?;
    loop {
        rest = rest.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
        if let Some(after) = rest.strip_prefix('}') {
            return Some(after);
        }
        let (key, value) = split_key_value(rest)?;
        let (key, value) = (format!("{prefix}{}", normalize_key_path(key)), value.trim_start());
        if value.starts_with('{') {
            rest = inline_strings(value, &format!("{key}."), found)?;
            continue;
        }
        // A string's end is the end of the value; anything else ends at the next comma or brace.
        let end = match value.chars().next()? {
            quote @ ('"' | '\'') => {
                let mut escaped = false;
                let closing = |c: char| {
                    let closes = c == quote && !escaped;
                    escaped = c == '\\' && quote == '"' && !escaped;
                    closes
                };
                1 + value[1..].find(closing)? + 1
            }
            _ => value.find([',', '}'])?,
        };
        if let Some(string) = parse_toml_string(&value[..end]) {
            found(&key, string);
        }
        rest = &value[end..];
    }
}

fn normalize_key_path(raw: &str) -> String {
    raw.split('.')
        .map(|part| {
            let trimmed = part.trim();
            trimmed
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| trimmed.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(trimmed)
        })
        .collect::<Vec<_>>()
        .join(".")
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' => return None,
            '=' => return Some((&line[..idx], &line[idx + 1..])),
            _ => {}
        }
    }
    None
}

fn strip_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_toml_string(value: &str) -> Option<String> {
    let value = strip_comment(value).trim();
    if let Some(rest) = value.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '"' => return chars.as_str().trim().is_empty().then_some(out),
                '\\' => match chars.next()? {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                },
                other => out.push(other),
            }
        }
        None
    } else if let Some(rest) = value.strip_prefix('\'') {
        let end = rest.find('\'')?;
        rest[end + 1..].trim().is_empty().then(|| rest[..end].to_string())
    } else {
        None
    }
}

fn crate_root(path: &Path) -> Option<PathBuf> {
    let mut dir = path.parent()?;
    loop {
        if dir.join("Cargo.toml").is_file() {
            return Some(dir.to_path_buf());
        }
        dir = dir.parent()?;
    }
}

pub(crate) fn enforce(item: &TokenStream) -> Result<(), TokenStream> {
    let span = item.clone().into_iter().next().map(|token| token.span()).unwrap_or_else(proc_macro::Span::call_site);
    let Some(path) = span.local_file() else {
        return Ok(());
    };
    let Some(expected) = misplaced(&path) else {
        return Ok(());
    };
    let diagnostic = rexc_decl::Diagnostic::new(
        rexc_decl::codes::MODULE_FILE,
        span.into(),
        format!("#[rexc::module] belongs in {}", expected.relative),
    )
    .help(format!("move this module to {}", expected.path.display()));
    Err(diagnostic.to_syn().to_compile_error().into())
}

#[cfg(test)]
mod tests {
    use super::misplaced;

    fn scratch(name: &str, manifest: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rexc-module-file-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), manifest).unwrap();
        dir
    }

    #[test]
    fn without_module_file_any_source_file_is_accepted() {
        let root = scratch("default-any", "[package]\nname = \"probe\"\nversion = \"0.0.0\"\n");
        for path in [
            "src/rexc.rs",
            "src/clipboard_host.rs",
            "src/door_controller.rs",
            "src/nested/mod.rs",
            "tests/probe.rs",
            "examples/probe.rs",
            "benches/probe.rs",
            "build.rs",
            "target/debug/build/probe-hash/out/generated.rs",
        ] {
            assert!(misplaced(&root.join(path)).is_none(), "{path}");
        }
        let _ = std::fs::remove_dir_all(&root);

        let root_lib = scratch(
            "default-any-root-entry",
            "[package]\nname = \"probe\"\nversion = \"0.0.0\"\n\n[lib]\npath = \"+.rs\"\n",
        );
        for path in ["rexc.rs", "clipboard_host.rs", "nested/mod.rs", "tests/probe.rs", "build.rs"] {
            assert!(misplaced(&root_lib.join(path)).is_none(), "{path}");
        }
        let _ = std::fs::remove_dir_all(&root_lib);
    }

    #[test]
    fn configured_module_file_enforces_src_tree_and_exempts_non_lib_paths() {
        let root = scratch(
            "tree",
            "[package]\nname = \"probe\"\nversion = \"0.0.0\"\n\n[package.metadata.rexc]\nmodule-file = \"bindings.rs\"\n",
        );
        let expected = root.join("src/bindings.rs");
        assert!(misplaced(&expected).is_none());
        let elsewhere = root.join("src/other.rs");
        let found = misplaced(&elsewhere).unwrap();
        assert_eq!(found.path, expected);
        assert_eq!(found.relative, "src/bindings.rs");
        assert_eq!(misplaced(&root.join("src/rexc.rs")).unwrap().path, expected);
        assert_eq!(misplaced(&root.join("src/nested/mod.rs")).unwrap().path, expected);
        for exempt in ["tests/probe.rs", "examples/probe.rs", "benches/probe.rs", "build.rs"] {
            assert!(misplaced(&root.join(exempt)).is_none(), "{exempt}");
        }
        let generated = root.join("target/debug/build/probe-hash/out/generated.rs");
        assert!(misplaced(&generated).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn lib_path_at_crate_root_with_configured_module_file_exempts_non_lib_paths() {
        let root = scratch(
            "root-entry",
            "[package]\nname = \"probe\"\nversion = \"0.0.0\"\n\n[lib]\npath = \"+.rs\"\n\n\
             [package.metadata.rexc]\nmodule-file = \"rexc.rs\"\n",
        );
        let rexc = root.join("rexc.rs");
        assert!(misplaced(&rexc).is_none());

        let elsewhere = root.join("other.rs");
        let found = misplaced(&elsewhere).unwrap();
        assert_eq!(found.path, rexc);
        assert_eq!(found.relative, "rexc.rs");
        assert_eq!(misplaced(&root.join("nested/mod.rs")).unwrap().path, rexc);

        for exempt in [
            "build.rs",
            "tests/probe.rs",
            "__tests__/probe.rs",
            "examples/probe.rs",
            "benches/probe.rs",
            "target/debug/build/probe-hash/out/generated.rs",
            "generated/bindings.rs",
        ] {
            assert!(misplaced(&root.join(exempt)).is_none(), "{exempt}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn workspace_module_file_metadata_is_enforced_in_custom_lib_subdir() {
        let ws = std::env::temp_dir().join(format!("rexc-module-file-ws-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(ws.join("member/rust")).unwrap();
        std::fs::write(
            ws.join("Cargo.toml"),
            "[workspace]\nmembers = [\"member\"]\n\n[workspace.metadata.rexc]\nmodule-file = \"api.rs\"\n",
        )
        .unwrap();
        std::fs::write(
            ws.join("member/Cargo.toml"),
            "[package]\nname = \"member\"\nversion = \"0.0.0\"\n\n[lib]\npath = \"rust/entry.rs\"\n",
        )
        .unwrap();
        let member_expected = ws.join("member/rust/api.rs");
        assert!(misplaced(&member_expected).is_none());
        let found = misplaced(&ws.join("member/rust/rexc.rs")).unwrap();
        assert_eq!(found.path, member_expected);
        assert_eq!(found.relative, "rust/api.rs");
        assert!(misplaced(&ws.join("member/src/other.rs")).is_none());
        assert!(misplaced(&ws.join("member/tests/probe.rs")).is_none());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn a_flatcap_package_is_checked_as_a_crate() {
        let ws = std::env::temp_dir().join(format!("rexc-module-file-flatcap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(ws.join("packages")).unwrap();
        let manifest = |clock: &str| {
            format!(
                "[package]\nname = \"acme\"\n\n[package.metadata.flatcap]\n\
                 clock = {{ name = \"@-/acme.clock\", path = \"acme/clock\"{clock} }}\n\
                 clock_face = {{ name = \"@-/acme.clock.face\", path = \"acme/clock/_lib/face\", \
                 metadata = {{ rexc = {{ swift-dir = \"a,}}b\", web = true, module-file = \"face.rs\" }} }} }}\n\n\
                 [lib]\npath = \"-lib.rs\"\n"
            )
        };
        std::fs::write(ws.join("packages/Cargo.toml"), manifest("")).unwrap();
        std::fs::write(ws.join("Cargo.toml"), "[workspace]\nmembers = [\"packages\"]\n").unwrap();
        let (clock, face) = (ws.join("packages/acme/clock"), ws.join("packages/acme/clock/_lib/face"));
        assert!(misplaced(&clock.join("time.rs")).is_none());
        assert!(misplaced(&face.join("face.rs")).is_none());
        let found = misplaced(&face.join("hands.rs")).unwrap();
        assert_eq!(found.path, face.join("face.rs"));
        assert_eq!(found.relative, "face.rs");
        assert!(misplaced(&face.join("__tests__/tests.rs")).is_none());

        // The workspace's setting is for every package that has none of its own, and for no file outside a package.
        std::fs::write(
            ws.join("Cargo.toml"),
            "[workspace]\nmembers = [\"packages\"]\n\n[workspace.metadata.rexc]\nmodule-file = \"rexc.rs\"\n",
        )
        .unwrap();
        assert_eq!(misplaced(&clock.join("time.rs")).unwrap().path, clock.join("rexc.rs"));
        assert!(misplaced(&clock.join("rexc.rs")).is_none());
        assert_eq!(misplaced(&face.join("rexc.rs")).unwrap().path, face.join("face.rs"));
        assert!(misplaced(&ws.join("packages/-lib.rs")).is_none());
        std::fs::write(ws.join("packages/Cargo.toml"), manifest(", metadata = {}")).unwrap();
        assert_eq!(misplaced(&clock.join("time.rs")).unwrap().path, clock.join("rexc.rs"));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn a_path_with_no_crate_is_accepted() {
        let dir = std::env::temp_dir().join(format!("rexc-module-file-none-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(misplaced(&dir.join("src/lib.rs")).is_none());
    }
}
