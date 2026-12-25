//! rexc-codegen generate|check [--manifest-path <Cargo.toml>]... [--declared-manifest <Cargo.toml>]... [--workspace-rexc <Cargo.toml>]... [--package <name>] [--declared-only] [--jobs <N>]
//! rexc-codegen explain <REXCnnnn>
//!
//! `generate` writes the crate's `generated/` folder from its declarations (REXC.md section 7); `check` writes nothing
//! and fails naming the files that differ and the declarations that changed them. `--package` picks a member of the
//! workspace `--manifest-path` names. With `--declared-only`, a crate with no library or nothing declared in it is
//! passed over without a word, as `rexc generate --all` does for the crates it finds in the app's Cargo workspace.
//! Several `--manifest-path`s are done in one process, which runs `cargo metadata` once per workspace: their crates are
//! read and rendered in parallel, on every core unless `--jobs` or `REXC_CODEGEN_JOBS` says how many threads, then
//! written and reported in the order given. Each written file is then named from
//! the crate's directory, and every crate that fails is reported before the exit.
//! With `REXC_CODEGEN_INTERACTIVE=1` it runs ahead of other work on a busy Mac, for a run that someone waits for.
//! `REXC_CARGO_METADATA` names a file with what `cargo metadata --no-deps` prints, for a caller that has it: Cargo does
//! not run then.
//! A Flatcap package is a crate here: its manifest is its `package.json`, and its name is its module's.
//! `explain` prints what an error code means and how to fix it.
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::PathBuf;

macro_rules! generate_usage {
    () => {
        "rexc-codegen generate|check [--manifest-path <Cargo.toml>]... [--declared-manifest <Cargo.toml>]... [--workspace-rexc <Cargo.toml>]... [--package <name>] [--declared-only] [--jobs <N>]"
    };
}

#[derive(Clone)]
struct ManifestTask {
    path: PathBuf,
    declared_only: bool,
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(command @ ("generate" | "check")) = arguments.first().map(String::as_str) {
        let usage = concat!("usage: ", generate_usage!());
        let mut manifests = Vec::<PathBuf>::new();
        let mut declared_manifests = Vec::<PathBuf>::new();
        let mut workspace_rexc = Vec::<PathBuf>::new();
        let mut package = None;
        let mut declared_only = false;
        let interactive = std::env::var_os("REXC_CODEGEN_INTERACTIVE").is_some_and(|value| value == "1");
        let mut jobs: Option<usize> = std::env::var("REXC_CODEGEN_JOBS").ok().and_then(|v| v.parse().ok());
        let mut rest = arguments.iter().skip(1);
        while let Some(argument) = rest.next() {
            match argument.as_str() {
                "--manifest-path" => manifests.push(rest.next().unwrap_or_else(|| fail(2, usage)).into()),
                "--declared-manifest" => declared_manifests.push(rest.next().unwrap_or_else(|| fail(2, usage)).into()),
                "--workspace-rexc" => workspace_rexc.push(rest.next().unwrap_or_else(|| fail(2, usage)).into()),
                "--package" | "-p" => package = Some(rest.next().unwrap_or_else(|| fail(2, usage))),
                "--declared-only" => declared_only = true,
                "--jobs" | "-j" => {
                    let val = rest.next().unwrap_or_else(|| fail(2, usage));
                    jobs = Some(val.parse().unwrap_or_else(|_| fail(2, usage)));
                }
                _ => fail(2, usage),
            }
        }
        if manifests.is_empty() && declared_manifests.is_empty() && workspace_rexc.is_empty() {
            manifests.push(rexc_codegen::project::manifest_in("".as_ref()));
        }
        if interactive {
            become_interactive();
        }
        rexc_codegen::project::share_metadata();
        if let Some(package) = package {
            let [manifest] = manifests.as_mut_slice() else { fail(2, "--package picks a member of one workspace") };
            *manifest = rexc_codegen::project::manifest_of(manifest, package).unwrap_or_else(|error| fail(1, &error));
        }
        let mut tasks: Vec<ManifestTask> =
            manifests.into_iter().map(|path| ManifestTask { path, declared_only }).collect();
        for path in declared_manifests {
            tasks.push(ManifestTask { path, declared_only: true });
        }
        for ws in workspace_rexc {
            let found = rexc_codegen::project::workspace_rexc_manifests(&ws).unwrap_or_else(|error| fail(1, &error));
            for path in found {
                tasks.push(ManifestTask { path, declared_only: true });
            }
        }
        let (check, several) = (command == "check", tasks.len() > 1);
        let cores = || std::thread::available_parallelism().map_or(1, |cores| cores.get());
        let jobs = jobs.unwrap_or_else(cores).min(tasks.len());
        if several {
            let manifests = tasks.iter().map(|task| task.path.clone()).collect();
            let prepare = if interactive { become_interactive } else { || {} };
            rexc_codegen::project::read_ahead(manifests, jobs, prepare);
        }
        let run_task = |task: &ManifestTask| {
            rexc_codegen::project::share_metadata();
            match task.declared_only {
                true => rexc_codegen::project::plan_declared(&task.path, check),
                false => rexc_codegen::project::plan(&task.path, check).map(Some),
            }
        };
        let plans: Vec<_> = if jobs > 1 {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(jobs)
                .stack_size(8 << 20)
                .start_handler(move |_| {
                    if interactive {
                        become_interactive();
                    }
                })
                .build()
                .unwrap_or_else(|e| fail(1, &e.to_string()));
            let plans = pool.install(|| tasks.par_iter().map(run_task).collect());
            // The process ends once the files are written. Ending the threads would first free every crate they read.
            std::mem::forget(pool);
            plans
        } else {
            tasks.iter().map(run_task).collect()
        };
        let (mut failed, mut written) = (false, BTreeMap::new());
        for (task, plan) in tasks.iter().zip(plans) {
            let generated = plan.and_then(|plan| plan.map_or(Ok(Vec::new()), |plan| plan.apply(&mut written)));
            match generated {
                Ok(changed) if several => {
                    let crate_dir = task.path.parent().unwrap_or(&task.path);
                    for path in changed {
                        println!("wrote {}", crate_dir.join(path).display());
                    }
                }
                Ok(changed) => {
                    for path in changed {
                        println!("wrote {path}");
                    }
                }
                Err(error) => {
                    report(&error);
                    failed = true;
                }
            }
        }
        std::process::exit(i32::from(failed));
    }
    if arguments.first().map(String::as_str) == Some("explain") {
        let [_, code] = arguments.as_slice() else { fail(2, "usage: rexc-codegen explain <REXCnnnn>") };
        match rexc_decl::codes::describe(&code.to_uppercase()) {
            Some(description) => println!("{}: {description}", code.to_uppercase()),
            None => fail(1, &format!("{code} is not a Rexc error code: they run REXC0100 to REXC0403")),
        }
        return;
    }
    fail(2, concat!("usage: ", generate_usage!(), " | explain <REXCnnnn>"))
}

/// Puts the calling thread ahead of those at the default priority, such as a build's. It needs no privileges.
fn become_interactive() {
    #[cfg(target_os = "macos")]
    // SAFETY: it changes nothing but the calling thread's scheduling. It fails only for a thread that opted out of
    // QoS, which then runs as it did.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
}

fn report(message: &str) {
    // An error with a code is already in rustc's form.
    match message.contains("error[REXC") {
        true => eprintln!("{message}"),
        false => eprintln!("rexc-codegen: {message}"),
    }
}

fn fail(code: i32, message: &str) -> ! {
    report(message);
    std::process::exit(code)
}
