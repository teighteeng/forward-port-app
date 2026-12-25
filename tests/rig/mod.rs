//! A throwaway sshd for tests: a normal user, 127.0.0.1, its own keys, config and known
//! hosts file, all in one folder under /tmp. Nothing here reads `~/.ssh`.

use std::fs;
use std::io;
use std::net::TcpListener;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use app::paths::Paths;

mod state;
pub use state::StateDir;

/// The host name in the test config.
pub const HOST: &str = "rig";

const SSHD: &str = "/usr/sbin/sshd";

pub struct Rig {
    /// Short, because of the socket path limit.
    pub dir: PathBuf,
    pub port: u16,
    /// Stops sshd when its stdin closes: on drop, or when the test process dies.
    watcher: Option<Child>,
}

impl Rig {
    pub fn start() -> Rig {
        Self::start_on(free_port)
    }

    /// With more lines for the sshd config.
    pub fn start_with(sshd_config: &str) -> Rig {
        Self::start_as(free_port, sshd_config)
    }

    /// Asks `next_port` again for every attempt.
    pub fn start_on(next_port: impl FnMut() -> u16) -> Rig {
        Self::start_as(next_port, "")
    }

    fn start_as(mut next_port: impl FnMut() -> u16, sshd_config: &str) -> Rig {
        assert!(
            Path::new(SSHD).exists(),
            "{SSHD} is missing: install the OpenSSH server to run these tests \
             (Ubuntu: sudo apt install openssh-server)"
        );
        // Another run can take the free port before sshd binds it, so try again. Stopping
        // sshd removes its folder, so every attempt is a whole new rig.
        let mut log = String::new();
        for _ in 0..5 {
            let mut rig = Rig {
                dir: new_dir(),
                port: next_port(),
                watcher: None,
            };
            rig.make_keys();
            match rig.start_sshd(sshd_config) {
                Ok(()) => {
                    rig.write_client_config();
                    return rig;
                }
                Err(e) => log = e,
            }
        }
        panic!("sshd did not start:\n{log}");
    }

    /// The program's settings, pointed into the rig.
    pub fn paths(&self) -> Paths {
        Paths {
            ssh_config: Some(self.dir.join("ssh_config")),
            state_dir: self.dir.join("state"),
        }
    }

    /// `ssh rig`, always with `-F <test config>`.
    pub fn ssh(&self) -> Command {
        let mut command = app::ssh::command(&self.paths());
        command.arg(HOST).stdin(Stdio::null());
        command
    }

    fn make_keys(&self) {
        keygen(&self.dir.join("host_key"));
        keygen(&self.dir.join("client_key"));
        fs::copy(
            self.dir.join("client_key.pub"),
            self.dir.join("authorized_keys"),
        )
        .expect("copy the public key");
    }

    fn start_sshd(&mut self, more_config: &str) -> Result<(), String> {
        // Sessions run the real login shell. With another home it does not read the files of
        // the person who runs the tests, which can be slow or print something.
        fs::create_dir(self.dir.join("home")).expect("make the home folder");
        let dir = self.dir.display();
        // Without penalties: after a few refused logins, sshd drops new connections unanswered.
        write_private(
            &self.dir.join("sshd_config"),
            &format!(
                "Port {port}
ListenAddress 127.0.0.1
HostKey {dir}/host_key
AuthorizedKeysFile {dir}/authorized_keys
PidFile none
StrictModes no
UsePAM no
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitUserRC no
PermitUserEnvironment no
PerSourcePenalties no
SetEnv HOME={dir}/home ZDOTDIR={dir}/home
{more_config}
",
                port = self.port
            ),
        );
        let log = self.dir.join("sshd.log");
        let watcher = Command::new("/bin/sh")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rig/watch.sh"))
            .args([Path::new(SSHD), &self.dir.join("sshd_config"), &log])
            .arg(&self.dir)
            // Its own group, so Ctrl-C on the tests leaves it alive to clean up.
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start tests/rig/watch.sh");
        self.watcher = Some(watcher);

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let text = fs::read_to_string(&log).unwrap_or_default();
            if text.contains("Cannot bind any address") || text.contains("fatal:") {
                return Err(text);
            }
            if text.contains("Server listening on") {
                return Ok(());
            }
            if Instant::now() > deadline {
                return Err(format!("no answer in 10 s\n{text}"));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn write_client_config(&self) {
        let dir = self.dir.display();
        let port = self.port;
        let host_key = fs::read_to_string(self.dir.join("host_key.pub")).expect("read host key");
        write_private(
            &self.dir.join("known_hosts"),
            &format!("[127.0.0.1]:{port} {host_key}"),
        );
        write_private(
            &self.dir.join("ssh_config"),
            &format!(
                "Host {HOST}
  HostName 127.0.0.1
  Port {port}
  User {user}
  IdentityFile {dir}/client_key
  IdentitiesOnly yes
  IdentityAgent none
  UserKnownHostsFile {dir}/known_hosts
  GlobalKnownHostsFile /dev/null
  StrictHostKeyChecking yes
  BatchMode yes
  ConnectTimeout 5
",
                user = user()
            ),
        );
    }

    fn stop_sshd(&mut self) {
        if let Some(mut watcher) = self.watcher.take() {
            drop(watcher.stdin.take());
            let _ = watcher.wait();
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        // The watcher removes the folder; this covers a start that failed before it ran.
        self.stop_sshd();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn new_dir() -> PathBuf {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    loop {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock before 1970")
            .subsec_nanos();
        let dir = PathBuf::from(format!(
            "/tmp/fwd-rig.{}.{}.{nanos}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return dir,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => panic!("create {}: {e}", dir.display()),
        }
    }
}

fn keygen(path: &Path) {
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "rig", "-f"])
        .arg(path)
        .stdin(Stdio::null())
        .status()
        .expect("run ssh-keygen");
    assert!(status.success(), "ssh-keygen failed");
}

pub fn write_private(path: &Path, text: &str) {
    use std::io::Write;
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

/// The program with this config and state folder.
pub fn fwd(paths: &Paths, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fwd"));
    command
        .arg("--ssh-config")
        .arg(
            paths
                .ssh_config
                .as_ref()
                .expect("a test has its own config"),
        )
        .arg("--state-dir")
        .arg(&paths.state_dir)
        .args(args)
        .stdin(Stdio::null());
    command
}

pub fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("find a free port")
        .port()
}

fn user() -> String {
    let output = Command::new("id").arg("-un").output().expect("run id");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}
