//! Where the program reads the SSH config and keeps its state. Tests point both
//! somewhere else, so they never touch the real `~/.ssh`.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Paths {
    /// `None` leaves the choice to ssh, which then reads the user's own config.
    pub ssh_config: Option<PathBuf>,
    pub state_dir: PathBuf,
}

impl Paths {
    /// The given values, else the defaults. Fails only when no state folder can be known.
    pub fn new(ssh_config: Option<PathBuf>, state_dir: Option<PathBuf>) -> Result<Self, String> {
        let state_dir = match state_dir {
            Some(dir) => dir,
            None => std::env::var_os("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".local/state").join(crate::NAME))
                .ok_or("HOME is not set")?,
        };
        Ok(Self {
            ssh_config,
            state_dir,
        })
    }
}
