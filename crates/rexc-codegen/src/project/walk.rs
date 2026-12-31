use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use syn::ext::IdentExt;

use super::read::{once, PerPath};
use super::Project;

/// Reads `file` and the files its `mod` items name. `owns_directory`: a crate root or `mod.rs`, whose submodules are
/// beside it; another file's are in the directory of its name. `in_tests`: only the tests have it.
pub(super) fn walk(
    file: &Path,
    owns_directory: bool,
    root: &Path,
    project: &mut Project,
    conditional: Option<(&syn::Attribute, &str)>,
    namespace: &str,
    in_tests: bool,
) -> Result<(), String> {
    let relative = file.strip_prefix(root).unwrap_or(file).display().to_string();
    let Some(stripped) = stripped_source(file)? else {
        return Ok(());
    };
    let mut parsed = syn::parse_file(&stripped).map_err(|e| rexc_decl::Diagnostic::from(e).in_file(&relative))?;
    if let Some(names) = &project.names {
        names.as_crates(&mut parsed, namespace.matches("::").count());
    }
    let in_tests = in_tests || rexc_decl::test_only(&parsed.attrs);
    if in_tests && !project.reads_tests {
        return Ok(());
    }
    project.sources.insert(relative.clone());
    let parent = file.parent().unwrap();
    let directory = if owns_directory { parent.to_path_buf() } else { file.with_extension("") };
    let conditional =
        conditional.or_else(|| rexc_decl::conditional_attribute(&parsed.attrs).map(|attr| (attr, relative.as_str())));
    let mut declarations = if in_tests {
        rexc_decl::Declarations::default()
    } else {
        rexc_decl::read_source(&parsed, conditional.map(|(attr, _)| attr)).map_err(|e| {
            e.in_file(
                conditional.filter(|_| e.code == rexc_decl::codes::CONDITIONAL).map_or(&relative, |(_, file)| file),
            )
        })?
    };
    if project.reads_tests {
        declarations.extend(rexc_decl::read_tests(&parsed, in_tests).map_err(|e| e.in_file(&relative))?);
    }
    for module in &declarations.modules {
        project.files.insert(module.name.clone(), relative.clone());
    }
    for module in declarations.rust_modules.iter().chain(&declarations.rust_objects) {
        project.files.insert(module.name.clone(), relative.clone());
    }
    for listener in &declarations.rust_listeners {
        project.files.insert(listener.name.clone(), relative.clone());
    }
    for ty in declarations.conditional_types.values_mut() {
        ty.file = Some(conditional.map_or(relative.as_str(), |(_, file)| file).to_string());
    }
    for service in &mut declarations.services {
        service.file = relative.clone();
    }
    for provider in &mut declarations.providers {
        provider.file = relative.clone();
    }
    for start in &mut declarations.starts {
        start.file = relative.clone();
    }
    for entry in &mut declarations.constants {
        entry.module.insert_str(0, namespace);
        entry.file = relative.clone();
    }
    for ty in declarations.constant_types.values_mut() {
        ty.module.insert_str(0, namespace);
    }
    declarations.constant_imports = std::mem::take(&mut declarations.constant_imports)
        .into_iter()
        .map(|(module, imports)| (format!("{namespace}{module}"), imports))
        .collect();
    for ty in &mut declarations.json_types {
        ty.module.insert_str(0, namespace);
        ty.file = relative.clone();
    }
    for commands in &mut declarations.commands {
        commands.module.insert_str(0, namespace);
        commands.file = relative.clone();
        if commands.entry.is_some() {
            // The module's name, and the crate's for the functions at its root.
            let module = commands.module.trim_end_matches("::").rsplit("::").next().filter(|name| !name.is_empty());
            let name = rexc_decl::names::upper_camel(module.unwrap_or(&project.name));
            commands.name = syn::Ident::new(&name, commands.name.span());
        }
    }
    for alias in &mut declarations.aliases {
        alias.module.insert_str(0, namespace);
    }
    for import in &mut declarations.uses {
        import.module.insert_str(0, namespace);
    }
    for layout in &mut declarations.layouts {
        layout.module.insert_str(0, namespace);
        layout.file = relative.clone();
    }
    project.type_files.extend(declarations.types.iter().map(|_| relative.clone()));
    project.declarations.extend(declarations);
    walk_items(&parsed.items, &directory, parent, root, &relative, project, conditional, namespace, in_tests)
}

fn walk_items(
    items: &[syn::Item],
    directory: &Path,
    path_base: &Path,
    root: &Path,
    relative: &str,
    project: &mut Project,
    conditional: Option<(&syn::Attribute, &str)>,
    namespace: &str,
    in_tests: bool,
) -> Result<(), String> {
    for item in items {
        let syn::Item::Mod(module) = item else { continue };
        let in_tests = in_tests || rexc_decl::test_only(&module.attrs);
        if in_tests && !project.reads_tests {
            continue;
        }
        let explicit = module.attrs.iter().find(|a| a.path().is_ident("path")).and_then(|a| match &a.meta {
            syn::Meta::NameValue(nv) => match &nv.value {
                syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) => Some(s.value()),
                _ => None,
            },
            _ => None,
        });
        let name = module.ident.unraw().to_string();
        let conditional =
            conditional.or_else(|| rexc_decl::conditional_attribute(&module.attrs).map(|attr| (attr, relative)));
        let namespace = &format!("{namespace}{name}::");
        match &module.content {
            Some((_, items)) => {
                let subdirectory = explicit.map_or_else(|| directory.join(&name), |path| path_base.join(path));
                walk_items(
                    items,
                    &subdirectory,
                    &subdirectory,
                    root,
                    relative,
                    project,
                    conditional,
                    namespace,
                    in_tests,
                )?;
            }
            None => {
                if let Some(path) = explicit {
                    walk(&path_base.join(path), true, root, project, conditional, namespace, in_tests)?;
                } else {
                    let flat = directory.join(format!("{name}.rs"));
                    let nested = directory.join(&name).join("mod.rs");
                    let there = module_file(directory, &name)?;
                    match there {
                        (true, true) => {
                            return Err(format!(
                                "{relative}: module `{name}` has two files, `{}` and `{}`",
                                flat.display(),
                                nested.display()
                            ))
                        }
                        (true, false) => walk(&flat, false, root, project, conditional, namespace, in_tests)?,
                        _ => walk(&nested, true, root, project, conditional, namespace, in_tests)?,
                    }
                }
            }
        }
    }
    Ok(())
}

/// Whether a module has a `<name>.rs` and a `<name>/mod.rs`, by the path without either ending.
static MODULES: PerPath<(bool, bool)> = LazyLock::new(Mutex::default);

/// Whether the module `name` of a file whose submodules are in `directory` has a `<name>.rs` and a `<name>/mod.rs`.
pub(super) fn module_file(directory: &Path, name: &str) -> Result<(bool, bool), String> {
    let path = directory.join(name);
    once(&MODULES, &path, || Ok((directory.join(format!("{name}.rs")).is_file(), path.join("mod.rs").is_file())))
}

/// The modules that `source` has in files of their own, going by its text: not those with an attribute that can put them
/// elsewhere (`path`) or leave them out (`cfg(test)`).
pub(super) fn modules_named(source: &str) -> Vec<&str> {
    let bytes = source.as_bytes();
    let (mut names, mut item, mut i) = (Vec::new(), 0, 0);
    while i < bytes.len() {
        if let Some(next) = skip_non_code(bytes, i) {
            i = next;
        } else if is_ident_start(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            if &bytes[start..i] == b"mod" && !["path", "test"].iter().any(|word| source[item..start].contains(word)) {
                if let Some((name, _)) = source[i..].split_once(';') {
                    let name = name.trim();
                    if !name.is_empty() && name.bytes().all(is_ident_continue) {
                        names.push(name);
                    }
                }
            }
        } else {
            if matches!(bytes[i], b';' | b'{' | b'}') {
                item = i + 1;
            }
            i += 1;
        }
    }
    names
}

/// What [`preprocess_rust_source()`] leaves of each file, for the threads that called [`super::read::share_metadata()`].
/// Each of them parses the crates it reads for itself, since `syn`'s values cannot be sent, but a file's text can.
static SOURCES: PerPath<Option<Arc<str>>> = LazyLock::new(Mutex::default);

/// `file` as [`preprocess_rust_source()`] leaves it.
pub(super) fn stripped_source(file: &Path) -> Result<Option<Arc<str>>, String> {
    once(&SOURCES, file, || {
        let source = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(preprocess_rust_source(&source).map(Arc::from))
    })
}

/// Scans `source` lexically to:
/// 1. Return `None` immediately if the file has no `#` attributes, no `const` or `type` items, no `layout!` and no `mod` items.
/// 2. Otherwise, replace the interior of `fn <ident> ... { ... }` bodies with spaces (preserving all `\n`
///    newlines so line/column spans stay identical) so `syn::parse_file` skips parsing function bodies. The same for
///    the body of an `impl` with no attribute: it declares nothing to Rexc, which looks at an `impl` for its attributes.
/// 3. Leave out what else declares nothing ([`super::undeclared`]).
fn preprocess_rust_source(source: &str) -> Option<String> {
    let bytes = source.as_bytes();
    let mut out = bytes.to_vec();
    let mut has_relevant = false;
    let mut i = 0;

    // State for tracking `fn <ident> ... { body }`.
    let mut in_fn_sig = false;
    let mut fn_saw_ident = false;
    let mut sig_paren_depth: usize = 0;
    let mut sig_bracket_depth: usize = 0;
    // The last byte of code before the current token: an item starts after `{`, `}`, `;` or nothing, and one with an
    // attribute after its `]`.
    let mut before = b';';

    while i < bytes.len() {
        if let Some(next) = skip_non_code(bytes, i) {
            i = next;
            continue;
        }
        let b = bytes[i];
        if !b.is_ascii_whitespace() && !is_ident_start(b) {
            before = b;
        }
        if b == b'#' {
            has_relevant = true;
            i += 1;
            continue;
        }
        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let word = &bytes[start..i];
            let starts_item = matches!(std::mem::replace(&mut before, bytes[i - 1]), b'{' | b'}' | b';');
            if word == b"impl" && starts_item && !in_fn_sig {
                if let Some(open) = body_of_impl(bytes, i) {
                    i = blank_balanced_braces(bytes, &mut out, open);
                    before = b'}';
                }
                continue;
            }
            if word == b"mod"
                || word == b"const"
                || word == b"type"
                || (word == b"layout" && bytes.get(i) == Some(&b'!'))
            {
                has_relevant = true;
            }
            if word == b"fn" && !in_fn_sig {
                in_fn_sig = true;
                fn_saw_ident = false;
                sig_paren_depth = 0;
                sig_bracket_depth = 0;
            } else if in_fn_sig && !fn_saw_ident && sig_paren_depth == 0 && sig_bracket_depth == 0 {
                fn_saw_ident = true;
            }
            continue;
        }
        if in_fn_sig {
            match b {
                b'(' => sig_paren_depth += 1,
                b')' => sig_paren_depth = sig_paren_depth.saturating_sub(1),
                b'[' => sig_bracket_depth += 1,
                b']' => sig_bracket_depth = sig_bracket_depth.saturating_sub(1),
                b';' if sig_paren_depth == 0 && sig_bracket_depth == 0 => {
                    in_fn_sig = false;
                }
                b'{' if fn_saw_ident && sig_paren_depth == 0 && sig_bracket_depth == 0 => {
                    in_fn_sig = false;
                    i = blank_balanced_braces(bytes, &mut out, i);
                    before = b'}';
                    continue;
                }
                b'{' if !fn_saw_ident && sig_paren_depth == 0 && sig_bracket_depth == 0 => {
                    // e.g. `fn` pointer type or unexpected `{` before ident
                    in_fn_sig = false;
                }
                _ => {}
            }
        }
        i += 1;
    }

    if !has_relevant {
        return None;
    }
    super::undeclared::blank_undeclared(&mut out);
    // Both only replaced whole characters between ASCII ones with ASCII `b' '`, so UTF-8 validity is preserved.
    Some(unsafe { String::from_utf8_unchecked(out) })
}

/// The `{` that opens the body of the `impl` whose header starts at `i`. `None` for a header this does not follow, such as
/// one with a braced const argument (`A<{ N }>`), whose body is then kept.
fn body_of_impl(bytes: &[u8], mut i: usize) -> Option<usize> {
    let (mut angles, mut others) = (0usize, 0usize);
    while i < bytes.len() {
        if let Some(next) = skip_non_code(bytes, i) {
            i = next;
            continue;
        }
        match bytes[i] {
            b'<' => angles += 1,
            // Not the end of an arrow, as in `Fn() -> T`.
            b'>' if bytes[i - 1] != b'-' => angles = angles.checked_sub(1)?,
            b'(' | b'[' => others += 1,
            b')' | b']' => others = others.checked_sub(1)?,
            b'{' if angles == 0 && others == 0 => return Some(i),
            b'{' | b'}' | b';' if others == 0 => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

fn blank_balanced_braces(bytes: &[u8], out: &mut [u8], open_brace: usize) -> usize {
    let mut depth: usize = 1;
    let mut i = open_brace + 1;
    while i < bytes.len() && depth > 0 {
        if let Some(next) = skip_non_code(bytes, i) {
            for b in &mut out[i..next] {
                if *b != b'\n' {
                    *b = b' ';
                }
            }
            i = next;
            continue;
        }
        match bytes[i] {
            b'{' => {
                depth += 1;
                out[i] = b' ';
            }
            b'}' => {
                depth -= 1;
                if depth > 0 {
                    out[i] = b' ';
                }
            }
            b'\n' => {}
            _ => out[i] = b' ',
        }
        i += 1;
    }
    i
}

/// If `bytes[i..]` starts a comment, string literal, raw string literal, or char literal,
/// returns `Some(end_index)` past the token.
pub(super) fn skip_non_code(bytes: &[u8], i: usize) -> Option<usize> {
    let b = bytes[i];
    // Line comment `//`
    if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
        let mut j = i + 2;
        while j < bytes.len() && bytes[j] != b'\n' {
            j += 1;
        }
        return Some(j);
    }
    // Nested block comment `/* ... */`
    if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
        let mut depth = 1usize;
        let mut j = i + 2;
        while j < bytes.len() && depth > 0 {
            if bytes[j] == b'/' && bytes.get(j + 1) == Some(&b'*') {
                depth += 1;
                j += 2;
            } else if bytes[j] == b'*' && bytes.get(j + 1) == Some(&b'/') {
                depth -= 1;
                j += 2;
            } else {
                j += 1;
            }
        }
        return Some(j);
    }
    // Normal string `"..."` or byte string `b"..."`
    if b == b'"' || (b == b'b' && bytes.get(i + 1) == Some(&b'"')) {
        let mut j = if b == b'b' { i + 2 } else { i + 1 };
        while j < bytes.len() {
            if bytes[j] == b'\\' {
                j += 2;
            } else if bytes[j] == b'"' {
                return Some(j + 1);
            } else {
                j += 1;
            }
        }
        return Some(bytes.len());
    }
    // Raw string `r#"..."#`, `br#"..."#`, `cr#"..."#`
    let raw_start = if b == b'r' {
        Some(i + 1)
    } else if (b == b'b' || b == b'c') && bytes.get(i + 1) == Some(&b'r') {
        Some(i + 2)
    } else {
        None
    };
    if let Some(mut j) = raw_start {
        let mut hashes = 0usize;
        while j < bytes.len() && bytes[j] == b'#' {
            hashes += 1;
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'"' {
            j += 1;
            while j < bytes.len() {
                if bytes[j] == b'"' {
                    let mut k = j + 1;
                    let mut matched = 0usize;
                    while matched < hashes && k < bytes.len() && bytes[k] == b'#' {
                        matched += 1;
                        k += 1;
                    }
                    if matched == hashes {
                        return Some(k);
                    }
                }
                j += 1;
            }
            return Some(bytes.len());
        }
    }
    // Char literal `'x'` / `'\n'` / `'\u{...}'` vs lifetime `'a`
    if b == b'\'' {
        if bytes.get(i + 1) == Some(&b'\\') {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j] != b'\'' && bytes[j] != b'\n' {
                j += 1;
            }
            return Some(if j < bytes.len() && bytes[j] == b'\'' { j + 1 } else { j });
        }
        // Single-char literal `'x'` (UTF-8 char)
        if let Some(&next) = bytes.get(i + 1) {
            if next != b'\'' && next != b'\n' {
                let mut j = i + 1;
                while j < bytes.len() && (bytes[j] & 0b1100_0000) == 0b1000_0000 {
                    j += 1;
                }
                j += 1; // advance past first byte of char
                if bytes.get(j) == Some(&b'\'') {
                    return Some(j + 1);
                }
            }
        }
    }
    None
}

#[inline]
pub(super) fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

#[inline]
pub(super) fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[cfg(test)]
mod tests {
    use super::{modules_named, preprocess_rust_source};

    #[test]
    fn modules_in_files_of_their_own_are_named() {
        let source = "//! mod no;\nmod a;\npub(crate) mod b;\n#[cfg(test)]\n#[path = \"t.rs\"]\nmod c;\nmod d { mod e; }\nconst F: &str = \"mod g;\";";
        assert_eq!(modules_named(source), ["a", "b", "e"]);
    }

    fn stripped(source: &str) -> String {
        let out = preprocess_rust_source(source).expect("something relevant");
        assert_eq!(out.len(), source.len());
        assert_eq!(out.matches('\n').count(), source.matches('\n').count());
        syn::parse_file(&out).expect("still Rust");
        out
    }

    #[test]
    fn an_impl_without_attributes_loses_its_body() {
        let out = stripped("mod a;\n/// Docs.\nimpl<T: Fn() -> u8> A<T> {\n    const HIDDEN: u8 = 1;\n    fn f() {}\n}\nconst KEPT: u8 = 2;");
        assert!(!out.contains("HIDDEN") && out.contains("KEPT") && out.contains("mod a;"));
        assert!(!stripped("fn f() {}\nunsafe impl Send for A {}\nimpl A { const HIDDEN: u8 = 1; }\nmod a;")
            .contains("HIDDEN"));
    }

    #[test]
    fn an_impl_with_an_attribute_keeps_what_it_declares() {
        for attribute in ["#[rexc::module]", "#[rexc::object]\n/// Docs.", "#[cfg(unix)] // why\n#[module]"] {
            assert!(stripped(&format!("{attribute}\nimpl A {{ fn kept(&self) -> u8 {{ 1 }} }}")).contains("fn kept"));
        }
    }

    #[test]
    fn an_impl_that_is_a_type_is_left_alone() {
        let source =
            "mod a { #[rexc::start] pub fn f(x: impl Fn(u8) -> u8) -> impl Copy { x(1) } pub const KEPT: u8 = 1; }";
        assert!(stripped(source).contains("-> impl Copy {") && stripped(source).contains("KEPT"));
    }

    #[test]
    fn a_header_with_const_arguments_is_followed_or_its_body_kept() {
        let out = stripped("mod a;\nimpl A<{ 1 + 1 }> { const X: u8 = 1; }\nconst KEPT: u8 = 2;");
        assert!(out.contains("KEPT"));
        assert!(!stripped("mod a;\nimpl A for [u8; { 2 }] { const HIDDEN: u8 = 1; }").contains("HIDDEN"));
    }
}
