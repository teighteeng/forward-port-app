//! `fwd daemon`: a small process that starts the real daemon, the worker, and starts it again
//! after a crash. Without it, an exposed port would stay open and nobody would see it.
//!
//! The two are tied by a pipe, the worker's standard input. When the parent is gone, the worker
//! reads its end, starts a new `fwd daemon` and hands over to that one.
//!
//! **Three things never change, because the two can be of different builds:** the word `worker`,
//! the pipe on its standard input, and the exit codes 0 and 1 (see [`PLANNED`]). After an update
//! of the program, a crash starts the new file under the old parent.

use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use super::{Event, claim, log, recovery};
use crate::NAME;
use crate::paths::Paths;
use crate::ssh::master::wait_without_reaping;

/// With so many crashes in this time, starting again does not help.
const MANY_CRASHES: usize = 3;
const CRASH_TIME: Duration = Duration::from_secs(60);

/// What the worker says when it ends because it was meant to. Every other end is a crash, except
/// a failure to start, which is 1.
const PLANNED: i32 = 0;
const NOT_STARTED: i32 = 1;

#[derive(Default)]
struct Worker {
    /// While it runs and is not reaped, so the number is its own.
    pid: Option<u32>,
    /// Somebody has told this process to end.
    ends: bool,
}

fn lock(worker: &Mutex<Worker>) -> MutexGuard<'_, Worker> {
    worker.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends with the worker, however that ends.
pub fn run(paths: &Paths) -> ExitCode {
    claim::close_inherited_files();
    claim::leave_terminal();
    crate::wipe::forbid_core_files();
    let fail = |message: String| {
        eprintln!("{NAME}: {message}");
        ExitCode::FAILURE
    };
    let program = match crate::program() {
        Ok(program) => program,
        Err(e) => return fail(format!("cannot find this program: {e}")),
    };
    let worker = Arc::new(Mutex::new(Worker::default()));
    if let Err(e) = pass_signals_on(worker.clone()) {
        return fail(format!("cannot catch signals: {e}"));
    }
    let mut crashes: Vec<Instant> = Vec::new();
    loop {
        let child = {
            let mut worker = lock(&worker);
            if worker.ends {
                drop(worker);
                return end_after_crash(paths, !crashes.is_empty());
            }
            let child = start_worker(&program, paths);
            worker.pid = child.as_ref().ok().map(Child::id);
            child
        };
        let code = match child {
            Ok(mut child) => {
                // The client that waits for the start hears from the worker, not from here.
                let_go_of_the_caller();
                wait_without_reaping(child.id());
                // Not after the wait below: then its number can be another process.
                lock(&worker).pid = None;
                child.wait().ok().and_then(|status| status.code())
            }
            Err(e) if crashes.is_empty() => return fail(format!("cannot start the daemon: {e}")),
            Err(_) => Some(NOT_STARTED),
        };
        match code {
            Some(PLANNED) => return ExitCode::SUCCESS,
            _ if lock(&worker).ends => return end_after_crash(paths, true),
            // Nothing was open yet.
            Some(NOT_STARTED) if crashes.is_empty() => return ExitCode::FAILURE,
            _ => {}
        }
        // From here on for its own words too.
        let _ = claim::log_to_file(paths);
        crashes.retain(|crash| crash.elapsed() < CRASH_TIME);
        crashes.push(Instant::now());
        if code == Some(NOT_STARTED) || crashes.len() >= MANY_CRASHES {
            log("the daemon cannot go on: closing every connection");
            recovery::close_everything(paths);
            return ExitCode::FAILURE;
        }
        log("the daemon has crashed: starting it again");
    }
}

/// Somebody has told the daemon to end, but the worker could not do its part.
fn end_after_crash(paths: &Paths, has_crashed: bool) -> ExitCode {
    if has_crashed {
        recovery::close_everything(paths);
    }
    ExitCode::SUCCESS
}

/// With the standard error of this process: at first the one of the client, later the log.
fn start_worker(program: &Path, paths: &Paths) -> io::Result<Child> {
    let mut command = with_paths(program, paths);
    command.arg("worker");
    command.stdin(Stdio::piped()).stdout(Stdio::null()).spawn()
}

fn with_paths(program: &Path, paths: &Paths) -> Command {
    let mut command = Command::new(program);
    if let Some(config) = &paths.ssh_config {
        command.arg("--ssh-config").arg(config);
    }
    command.arg("--state-dir").arg(&paths.state_dir);
    command
}

/// A new parent with a new worker. It detaches itself, and nobody hears its first words.
pub fn start_daemon(program: &Path, paths: &Paths) -> io::Result<()> {
    let mut command = with_paths(program, paths);
    command.arg("daemon").stdin(Stdio::null());
    command.stdout(Stdio::null()).stderr(Stdio::null());
    command.spawn().map(drop)
}

fn pass_signals_on(worker: Arc<Mutex<Worker>>) -> io::Result<()> {
    let mut signals = Signals::new([SIGTERM, SIGINT, SIGHUP])?;
    super::survive_file_limits()?;
    thread::Builder::new().spawn(move || {
        for _ in signals.forever() {
            let mut worker = lock(&worker);
            worker.ends = true;
            if let Some(pid) = worker.pid {
                // SAFETY: touches no memory. It is not reaped, so the number is its own.
                unsafe { libc::kill(pid as i32, libc::SIGTERM) };
            }
        }
    })?;
    Ok(())
}

/// Else the client that has started this process would wait for its last words for ever.
fn let_go_of_the_caller() {
    let null = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC)
        .open("/dev/null");
    if let Ok(null) = null {
        for number in 0..=2 {
            // SAFETY: both are open files, and 0 to 2 belong to nobody in Rust.
            unsafe { libc::dup2(null.as_raw_fd(), number) };
        }
    }
}

/// Tells the worker when its parent is gone. Before anything else takes the place of the pipe.
pub fn watch(events: SyncSender<Event>) -> io::Result<()> {
    let mut pipe = std::fs::File::from(io::stdin().as_fd().try_clone_to_owned()?);
    thread::Builder::new().spawn(move || {
        // Nobody ever writes to it.
        while let Ok(1..) = pipe.read(&mut [0; 64]) {}
        let _ = events.send(Event::ParentGone);
    })?;
    Ok(())
}
