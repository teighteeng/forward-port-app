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
        let dir = super::new_dir();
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
            ssh_config: None,
            state_dir: self.dir.join("state"),
        }
    }

    /// The program with this state folder.
    pub fn fwd(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fwd"));
        command
            .arg("--state-dir")
            .arg(self.paths().state_dir)
            .args(args)
            .stdin(Stdio::null());
        command
    }

    /// The process numbers of the daemons in this folder.
    pub fn daemons(&self) -> Vec<u32> {
        let wanted = format!("--state-dir {} daemon", self.paths().state_dir.display());
        let ps = Command::new("ps")
            .args(["-A", "-o", "pid=", "-o", "args="])
            .output()
            .expect("run ps");
        String::from_utf8_lossy(&ps.stdout)
            .lines()
            .filter(|line| line.ends_with(&wanted))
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
