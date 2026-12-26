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

mod relay;
mod state;
pub use relay::Relay;
pub use state::StateDir;

/// The host name in the test config.
pub const HOST: &str = "rig";

/// The end of every config, for hosts that do not say it themselves. Else ssh takes the key,
/// the agent and the known hosts of the person who runs the tests, and the daemon checks which
/// hosts answer: a name without an address must not be looked up.
const EVERY_HOST: &str = "
Host *
  HostName 127.0.0.1
  IdentityFile none
  IdentityAgent none
  UserKnownHostsFile /dev/null
  GlobalKnownHostsFile /dev/null
";

const SSHD: &str = "/usr/sbin/sshd";

pub struct Rig {
    /// Short, because of the socket path limit.
    pub dir: PathBuf,
    pub port: u16,
    /// Stops sshd when its stdin closes: on drop, or when the test process dies.
    watcher: Option<Child>,
    more_config: String,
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
                more_config: sshd_config.into(),
            };
            rig.make_keys();
            // Sessions run the real login shell. With another home it does not read the files of
            // the person who runs the tests, which can be slow or print something.
            fs::create_dir(rig.dir.join("home")).expect("make the home folder");
            match rig.start_sshd() {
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

    /// `ssh rig`, always with the test config.
    pub fn ssh(&self) -> Command {
        let paths = self.paths();
        paths.make_state_dir().expect("make the state folder");
        let mut command = app::ssh::command(&paths).expect("write our own ssh config");
        command.env("HOME", home_of(&paths.state_dir));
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

    fn start_sshd(&mut self) -> Result<(), String> {
        let dir = self.dir.display();
        let more_config = &self.more_config;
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
        let _ = fs::rename(&log, self.dir.join("sshd.log.before"));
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

    /// The block of the host `rig`, to build other configs from.
    pub fn client_config(&self) -> String {
        let dir = self.dir.display();
        format!(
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
            port = self.port,
            user = user()
        )
    }

    fn write_client_config(&self) {
        let host_key = fs::read_to_string(self.dir.join("host_key.pub")).expect("read host key");
        write_private(
            &self.dir.join("known_hosts"),
            &format!("[127.0.0.1]:{} {host_key}", self.port),
        );
        write_ssh_config(&self.dir.join("ssh_config"), &self.client_config());
    }

    /// sshd and every connection to it end, and the folder stays.
    #[cfg(target_os = "linux")]
    pub fn stop_server(&mut self) {
        let keep = self.dir.join("keep");
        fs::write(&keep, "").expect("keep the folder");
        self.stop_sshd();
        fs::remove_file(keep).expect("the folder is still there");
    }

    /// At the same port, with these lines in its config in place of the ones from before. Its log
    /// starts again.
    #[cfg(target_os = "linux")]
    pub fn start_server_again(&mut self, sshd_config: &str) {
        self.more_config = sshd_config.into();
        let deadline = Instant::now() + Duration::from_secs(10);
        // While it was down, another program can have the port for a moment.
        while let Err(text) = self.start_sshd() {
            let is_in_use = text.contains("Address already in use");
            assert!(
                is_in_use && Instant::now() < deadline,
                "start sshd again: {text}"
            );
            self.stop_server();
            thread::sleep(Duration::from_millis(100));
        }
    }

    #[cfg(target_os = "linux")]
    pub fn new_host_key(&self) {
        for name in ["host_key", "host_key.pub"] {
            fs::remove_file(self.dir.join(name)).expect("remove the old host key");
        }
        keygen(&self.dir.join("host_key"));
    }

    /// Since sshd has started.
    #[cfg(target_os = "linux")]
    pub fn log(&self) -> String {
        fs::read_to_string(self.dir.join("sshd.log")).expect("read the log of sshd")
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
    locked_key(path, "");
}

/// A key with a passphrase.
pub fn locked_key(path: &Path, passphrase: &str) {
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", passphrase, "-C", "rig", "-f"])
        .arg(path)
        .stdin(Stdio::null())
        .status()
        .expect("run ssh-keygen");
    assert!(status.success(), "ssh-keygen failed");
}

/// The only way a test writes an SSH config. Every host in it is checked: none may use a file in
/// the `~/.ssh` of the person who runs the tests. `ssh -G` prints the final settings and opens
/// none of the files. `Include` starts in the folder `home` next to the config, so files for it
/// have to be there already: they are checked along with the config.
pub fn write_ssh_config(path: &Path, text: &str) {
    write_private(path, &format!("{text}{EVERY_HOST}"));
    let paths = Paths {
        ssh_config: Some(path.to_path_buf()),
        state_dir: PathBuf::new(),
    };
    let home = home_of(path);
    let mut names = app::ssh::hosts::read_with_home(&paths, Some(&home)).names;
    // One test has thousands of hosts that are all alike.
    names.retain(|name| !name.starts_with("another-host-"));
    names.extend(["another-host-0".into(), "any-other".into()]);
    for name in names {
        let output = Command::new("ssh")
            .arg("-F")
            .arg(path)
            .args(["-G", "--", &name])
            .env("HOME", &home)
            .stdin(Stdio::null())
            .output()
            .expect("run ssh -G");
        let settings = String::from_utf8_lossy(&output.stdout);
        let problem = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{name}: {problem}");
        let own = settings.lines().find(|line| line.contains("/.ssh"));
        assert_eq!(own, None, "the test host {name} would use the real ~/.ssh");
        // A name in `.invalid` never has an address.
        let mut lines = settings.lines();
        let address = lines.find_map(|line| line.strip_prefix("hostname "));
        let is_here = address
            .is_some_and(|address| address.starts_with("127.") || address.ends_with(".invalid"));
        assert!(is_here, "the test host {name} is not on this machine");
    }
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

/// The throwaway home folder next to a config or a state folder.
fn home_of(path: &Path) -> PathBuf {
    path.with_file_name("home")
}

/// The program with this config and state folder, and with a home folder and a login shell of its
/// own. The daemon that it starts has the same. Nobody's key agent is there.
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
        .env("HOME", home_of(&paths.state_dir))
        .env(
            "SHELL",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rig/shell.sh"),
        )
        .env_remove("SSH_AUTH_SOCK")
        .stdin(Stdio::null());
    command
}

/// Not one of those that the system gives out by itself: there another test can get it before it
/// is used. Another one at every call.
pub fn free_port() -> u16 {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    loop {
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let port = 10_000 + (std::process::id().wrapping_mul(97).wrapping_add(count)) % 10_000;
        if TcpListener::bind(("127.0.0.1", port as u16)).is_ok() {
            return port as u16;
        }
    }
}

pub fn user() -> String {
    let output = Command::new("id").arg("-un").output().expect("run id");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}
