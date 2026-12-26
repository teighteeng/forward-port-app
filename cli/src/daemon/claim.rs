//! Being the one daemon of a state folder: the lock, the socket, and leaving the terminal.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use crate::paths::Paths;

/// For a daemon that is just ending to let go of the lock.
const LOCK_WAIT: Duration = Duration::from_secs(10);

/// The log starts again at the next start of a daemon when it is larger.
const LOG_LIMIT: u64 = 1024 * 1024;

/// Held for the whole life of the daemon. The system frees the lock however it ends. No
/// child process gets it: Rust opens files close-on-exec.
pub struct Claim {
    lock: File,
    lock_path: PathBuf,
    socket_path: PathBuf,
    socket_id: (u64, u64),
}

impl Claim {
    /// `None` when another daemon runs and answers.
    pub fn take(paths: &Paths) -> Result<Option<(Self, UnixListener)>, String> {
        let (lock_path, socket_path) = (paths.lock(), paths.socket());
        let fail = |path: &PathBuf, e: io::Error| format!("{}: {e}", path.display());
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&lock_path)
            .map_err(|e| fail(&lock_path, e))?;
        let deadline = Instant::now() + LOCK_WAIT;
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(e)) => return Err(fail(&lock_path, e)),
                Err(TryLockError::WouldBlock) => {}
            }
            // A daemon that ends removes its socket first, so one that answers stays.
            if UnixStream::connect(&socket_path).is_ok() {
                return Ok(None);
            }
            if Instant::now() > deadline {
                return Err("another daemon runs, but it does not answer".into());
            }
            thread::sleep(Duration::from_millis(20));
        }

        // Only the holder of the lock may do this.
        match fs::remove_file(&socket_path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(fail(&socket_path, e)),
            _ => {}
        }
        let listener = UnixListener::bind(&socket_path).map_err(|e| fail(&socket_path, e))?;
        // The folder keeps others out. This is for a folder whose rights somebody changes later.
        fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))
            .map_err(|e| fail(&socket_path, e))?;
        let socket_id = file_id(&socket_path).map_err(|e| fail(&socket_path, e))?;
        let claim = Self {
            lock,
            lock_path,
            socket_path,
            socket_id,
        };
        Ok(Some((claim, listener)))
    }

    /// Whether clients still find this daemon. Not when someone deleted the socket or the
    /// whole folder; then a new daemon has to start, and two must not run.
    pub fn holds(&self) -> bool {
        self.owns_socket() && self.holds_lock()
    }

    /// Else the folder can belong to another daemon by now.
    pub fn holds_lock(&self) -> bool {
        let lock_id = self.lock.metadata().map(|m| (m.dev(), m.ino()));
        matches!((lock_id, file_id(&self.lock_path)), (Ok(ours), Ok(there)) if ours == there)
    }

    /// From now on clients find no daemon. The lock stays until the process ends.
    pub fn remove_socket(&self) {
        if self.owns_socket() {
            let _ = fs::remove_file(&self.socket_path);
        }
    }

    fn owns_socket(&self) -> bool {
        file_id(&self.socket_path).is_ok_and(|id| id == self.socket_id)
    }
}

fn file_id(path: &PathBuf) -> io::Result<(u64, u64)> {
    fs::symlink_metadata(path).map(|m| (m.dev(), m.ino()))
}

/// `None` when a daemon runs. As long as the file is open, none starts.
pub fn lock_if_free(paths: &Paths) -> Option<File> {
    let lock = OpenOptions::new().write(true).open(paths.lock()).ok()?;
    lock.try_lock().is_ok().then_some(lock)
}

/// However the daemon ends, a panic included.
impl Drop for Claim {
    fn drop(&mut self) {
        self.remove_socket();
    }
}

/// Lets go of every file the caller had open, which would stay open for as long as the daemon
/// runs: a lock of a script, for example. Only for the very start, when no file is ours yet.
pub fn close_inherited_files() {
    let open: Vec<i32> = match fs::read_dir("/dev/fd") {
        Ok(entries) => (entries.flatten())
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .collect(),
        Err(_) => (3..1024).collect(),
    };
    for number in open.into_iter().filter(|&number| number > 2) {
        // SAFETY: nothing in this process has opened a file that is still in use. One of the
        // numbers was the listing itself; closing it again only fails.
        unsafe { libc::close(number) };
    }
}

/// Closing the terminal must not end the daemon. This fails for a process that leads its own
/// group, which is one that a shell started by hand; then it stays in the terminal.
pub fn leave_terminal() {
    // SAFETY: takes no arguments and touches no memory of ours.
    unsafe { libc::setsid() };
    // Do not keep a folder in use.
    let _ = std::env::set_current_dir("/");
}

/// Sends stderr, and with it the text of a panic, to the log. Until this the client that
/// started the daemon reads it, and takes its end as "started".
pub fn log_to_file(paths: &Paths) -> Result<(), String> {
    let path = paths.daemon_log();
    let open = || {
        let dir = path.parent().expect("the log is in a folder");
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let log = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&path)?;
        if log.metadata()?.len() > LOG_LIMIT {
            log.set_len(0)?;
        }
        let null = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/null")?;
        for (file, number) in [(&null, 0), (&null, 1), (&log, 2)] {
            // SAFETY: both numbers are open files, and 0 to 2 belong to nobody in Rust.
            if unsafe { libc::dup2(file.as_raw_fd(), number) } < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    };
    open().map_err(|e: io::Error| format!("{}: {e}", path.display()))
}
