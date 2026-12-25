//! Where the program reads the SSH config and keeps its state. Tests point both
//! somewhere else, so they never touch the real `~/.ssh`.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf, absolute};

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

    pub fn daemon_log(&self) -> PathBuf {
        self.state_dir.join("log/daemon.log")
    }
}
