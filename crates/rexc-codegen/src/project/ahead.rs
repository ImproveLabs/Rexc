//! Reads ahead of the threads that generate. Each of those reads every crate it needs for itself, one file after another,
//! and on a busy machine it mostly waits for the file system. What other threads have asked for by then is there already.
//! Nothing depends on this: what it does not find is read when it is needed.

use super::read::{declaring_crates, share_metadata};
use super::walk::{module_file, modules_named, stripped_source};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Starts `threads` threads that read the crates `manifests` name and those below them, each after `prepare()`. They end
/// by themselves, or with the process. Only for one that called [`share_metadata()`].
pub fn read_ahead(manifests: Vec<PathBuf>, threads: usize, prepare: fn()) {
    let next = Arc::new(AtomicUsize::new(0));
    let crates = Arc::new(std::sync::OnceLock::new());
    let manifests = Arc::new(manifests);
    for _ in 0..threads {
        let (next, crates, manifests) = (next.clone(), crates.clone(), manifests.clone());
        // Without a thread, there is only less read ahead.
        let _ = std::thread::Builder::new().spawn(move || {
            prepare();
            share_metadata();
            let crates: &Vec<PathBuf> = crates.get_or_init(|| declaring_crates(&manifests));
            // The generating threads start with the crates named first, which need the last ones.
            while let Some(entry) = crates.iter().rev().nth(next.fetch_add(1, Ordering::Relaxed)) {
                read_file(entry, true);
            }
        });
    }
}

/// Reads `file` and the files of its modules, as [`super::walk::walk()`] will.
fn read_file(file: &Path, owns_directory: bool) {
    let Ok(Some(source)) = stripped_source(file) else { return };
    let Some(parent) = file.parent() else { return };
    let directory = if owns_directory { parent.to_path_buf() } else { file.with_extension("") };
    for name in modules_named(&source) {
        match module_file(&directory, name) {
            Ok((true, false)) => read_file(&directory.join(format!("{name}.rs")), false),
            Ok((false, true)) => read_file(&directory.join(name).join("mod.rs"), true),
            _ => {}
        }
    }
}
