//! rexc-codegen generate|check [--manifest-path <Cargo.toml>]... [--declared-manifest <Cargo.toml>]... [--workspace-rexc <Cargo.toml>]... [--package <name>] [--declared-only] [--tests] [--jobs <N>]
//! rexc-codegen explain <REXCnnnn>
//!
//! `generate` writes the crate's `generated/` folder from its declarations (REXC.md section 7); `check` writes nothing
//! and fails naming the files that differ and the declarations that changed them. `--package` picks a member of the
//! workspace `--manifest-path` names. With `--declared-only`, a crate with no library or nothing declared in it is
//! passed over without a word, as `rexc generate --all` does for the crates it finds in the app's Cargo workspace.
//! With `--tests` it does the same for the clients of what only a crate's tests declare, and for nothing else.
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
        "rexc-codegen generate|check [--manifest-path <Cargo.toml>]... [--declared-manifest <Cargo.toml>]... [--workspace-rexc <Cargo.toml>]... [--package <name>] [--declared-only] [--tests] [--jobs <N>]"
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
        let (mut declared_only, mut tests) = (false, false);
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
                "--tests" => tests = true,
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
            if tests {
                return rexc_codegen::project::plan_tests(&task.path, check).map(Some);
            }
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

/// Puts the calling thread ahead of those at the default priority, such as a build's. It needs no privileges, and no
/// process started from here gets it.
///
/// The priority is fixed: macOS lowers that of any other thread that has used some CPU, the user-interactive class
/// included, until it waits behind the builds again. After a second every thread that asked for it shares its time
/// again, from the same priority, so that a long run doesn't keep the cores to itself.
#[cfg(target_os = "macos")]
fn become_interactive() {
    use std::sync::{Mutex, Once, OnceLock};
    use std::time::{Duration, Instant};
    const FIXED_FOR: Duration = Duration::from_secs(1);
    static STARTED: OnceLock<Instant> = OnceLock::new();
    /// The threads that asked, by the names the kernel knows them by. One that has ended is refused, which does nothing.
    static ASKED: Mutex<Vec<libc::mach_port_t>> = Mutex::new(Vec::new());
    static GIVE_UP: Once = Once::new();
    // By then the run is a long one.
    if STARTED.get_or_init(Instant::now).elapsed() >= FIXED_FOR {
        return;
    }
    let set = |thread, policy: libc::c_int, mut value: libc::integer_t| {
        // SAFETY: both policies are one number, which outlives the call. It changes nothing but that thread's
        // scheduling, and where macOS refuses it the thread runs as it did.
        unsafe { libc::thread_policy_set(thread, policy as _, &mut value, 1) }
    };
    // SAFETY: the calling thread is running, so it has a port.
    let thread = unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) };
    // From the usual 31 to 47, the priority of the user-interactive class.
    set(thread, libc::THREAD_PRECEDENCE_POLICY, 16);
    set(thread, libc::THREAD_EXTENDED_POLICY, 0);
    ASKED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(thread);
    GIVE_UP.call_once(|| {
        // Without this thread, macOS still takes the priority from one that computes for longer without a pause.
        let _ = std::thread::Builder::new().spawn(move || {
            std::thread::sleep(FIXED_FOR);
            for &thread in ASKED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter() {
                set(thread, libc::THREAD_EXTENDED_POLICY, 1);
            }
        });
    });
}

/// Nothing outside macOS, where nobody has needed it.
#[cfg(not(target_os = "macos"))]
fn become_interactive() {}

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
