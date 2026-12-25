//! A state folder of its own for one test, and the end of every daemon that uses it.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use app::paths::Paths;

pub struct StateDir {
    /// Short, because of the socket path limit. The state folder is `state` in it.
    pub dir: PathBuf,
    /// Cleans up when its stdin closes: on drop, or when the test process dies.
    watcher: Child,
}

impl StateDir {
    pub fn new() -> StateDir {
        Self::with_config("")
    }

    /// The text of the SSH config. There always is one: without it, the daemon would read the
    /// real one.
    pub fn with_config(ssh_config: &str) -> StateDir {
        Self::with_files(ssh_config, &[])
    }

    /// Also with files for `Include`, in the `.ssh` of the throwaway home folder.
    pub fn with_files(ssh_config: &str, files: &[(&str, &str)]) -> StateDir {
        let dir = super::new_dir();
        let ssh = dir.join("home/.ssh");
        std::fs::create_dir_all(&ssh).expect("make the home folder");
        for (name, text) in files {
            super::write_private(&ssh.join(name), text);
        }
        super::write_ssh_config(&dir.join("ssh_config"), ssh_config);
        let watcher = Command::new("/bin/sh")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rig/watch-state.sh"))
            .arg(&dir)
            // Its own group, so Ctrl-C on the tests leaves it alive to clean up.
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start tests/rig/watch-state.sh");
        StateDir { dir, watcher }
    }

    pub fn paths(&self) -> Paths {
        Paths {
            ssh_config: Some(self.dir.join("ssh_config")),
            state_dir: self.dir.join("state"),
        }
    }

    /// The program with this state folder.
    pub fn fwd(&self, args: &[&str]) -> Command {
        super::fwd(&self.paths(), args)
    }

    /// The process numbers of the daemons in this folder.
    pub fn daemons(&self) -> Vec<u32> {
        let wanted = format!("--state-dir {} ", self.paths().state_dir.display());
        Self::processes(|line| line.contains(&wanted) && line.ends_with(" daemon"))
    }

    /// The process numbers of the terminal screens that use this folder.
    pub fn clients(&self) -> Vec<u32> {
        let wanted = format!("--state-dir {}", self.paths().state_dir.display());
        Self::processes(|line| line.contains("/fwd ") && line.ends_with(&wanted))
    }

    /// The process numbers of the shared ssh connections with a socket in this folder.
    pub fn masters(&self) -> Vec<u32> {
        let wanted = format!("-S {}/s/", self.paths().state_dir.display());
        Self::processes(|line| line.contains(&wanted) && line.contains(" ControlMaster=yes "))
    }

    fn processes(wanted: impl Fn(&str) -> bool) -> Vec<u32> {
        let ps = Command::new("ps")
            .args(["-A", "-o", "pid=", "-o", "args="])
            .output()
            .expect("run ps");
        String::from_utf8_lossy(&ps.stdout)
            .lines()
            .filter(|line| wanted(line))
            .map(|line| line.split_whitespace().next().unwrap().parse().unwrap())
            .collect()
    }
}

impl Drop for StateDir {
    fn drop(&mut self) {
        drop(self.watcher.stdin.take());
        let _ = self.watcher.wait();
    }
}
