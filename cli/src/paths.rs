//! Where the program reads the SSH config and keeps its state. Tests point both
//! somewhere else, so they never touch the real `~/.ssh`.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf, absolute};
use std::sync::atomic::{AtomicU32, Ordering};

/// The file name of [`Paths::login_ssh_config`]. It also tells our own ssh programs from others.
pub const LOGIN_SSH_CONFIG: &str = "ssh_config_login";

#[derive(Debug, Clone)]
pub struct Paths {
    /// `None` leaves the choice to ssh, which then reads the user's own config.
    pub ssh_config: Option<PathBuf>,
    pub state_dir: PathBuf,
}

impl Paths {
    /// The given values, else the defaults. Absolute, because the daemon works in `/`.
    pub fn new(ssh_config: Option<PathBuf>, state_dir: Option<PathBuf>) -> Result<Self, String> {
        let state_dir = match state_dir {
            Some(dir) => dir,
            None => std::env::var_os("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".local/state").join(crate::NAME))
                .ok_or("HOME is not set")?,
        };
        let full = |path: &Path| absolute(path).map_err(|e| format!("{}: {e}", path.display()));
        Ok(Self {
            ssh_config: ssh_config.as_deref().map(full).transpose()?,
            state_dir: full(&state_dir)?,
        })
    }

    /// Creates the state folder. Being readable by the user only is all that protects the
    /// socket in it, so a folder that others can open is refused.
    pub fn make_state_dir(&self) -> Result<(), String> {
        let dir = &self.state_dir;
        let fail = |e: io::Error| format!("{}: {e}", dir.display());
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent).map_err(fail)?;
        }
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(fail(e)),
            _ => {}
        }
        let mode = fs::metadata(dir).map_err(fail)?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(format!(
                "{}: others can read it, run chmod 700 on it",
                dir.display()
            ));
        }
        Ok(())
    }

    /// Where clients connect.
    pub fn socket(&self) -> PathBuf {
        self.state_dir.join("daemon.sock")
    }

    /// Locked by the one running daemon for its whole life. Never deleted.
    pub fn lock(&self) -> PathBuf {
        self.state_dir.join("daemon.lock")
    }

    /// What every ssh that connects reads, see [`crate::ssh::command`].
    pub fn own_ssh_config(&self) -> PathBuf {
        self.state_dir.join("ssh_config")
    }

    /// The same for a login that can ask the user something.
    pub fn login_ssh_config(&self) -> PathBuf {
        self.state_dir.join(LOGIN_SSH_CONFIG)
    }

    /// The hosts added by hand and the hidden ones, see [`crate::ssh::added`].
    pub fn hosts_file(&self) -> PathBuf {
        self.state_dir.join("hosts.json")
    }

    /// What is open right now, for the next daemon after a crash, see [`crate::daemon`].
    pub fn session_file(&self) -> PathBuf {
        self.state_dir.join("session.json")
    }

    /// One control socket for each host.
    pub fn sockets(&self) -> PathBuf {
        self.state_dir.join("s")
    }

    pub fn daemon_log(&self) -> PathBuf {
        self.state_dir.join("log/daemon.log")
    }
}

/// In one step, so that nobody ever reads half of it and a crash leaves the old one.
pub fn replace_file(file: &Path, text: &[u8]) -> io::Result<()> {
    replace(file, text, true)
}

/// The same without waiting for the disk: the new one is there after a crash of this program, but
/// maybe not after one of the system.
pub fn replace_file_fast(file: &Path, text: &[u8]) -> io::Result<()> {
    replace(file, text, false)
}

fn replace(file: &Path, text: &[u8], safely: bool) -> io::Result<()> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let new = file.with_extension(format!("{}.{number}", std::process::id()));
    let written = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)
        .and_then(|mut new| {
            new.write_all(text)?;
            match safely {
                true => new.sync_all(),
                false => Ok(()),
            }
        })
        .and_then(|()| fs::rename(&new, file));
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}
