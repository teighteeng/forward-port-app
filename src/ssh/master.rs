//! The shared connection of one host: one long-running ssh process, called the master. Scans
//! and tunnels go through its socket.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::run::{Output, RunError, run};
use crate::paths::Paths;
use crate::proto::ForeignText;
use crate::proto::state::ConnectFailure;

/// From the start of ssh to a login. Long enough to confirm a key in the window of a key agent.
const CONNECT_LIMIT: Duration = Duration::from_secs(30);

/// For an answer of the master itself, which does not need the server.
const CONTROL_LIMIT: Duration = Duration::from_secs(5);

/// For a master to end by itself before it is killed.
const END_LIMIT: Duration = Duration::from_secs(2);

/// For the system to clean up after a kill.
const KILL_LIMIT: Duration = Duration::from_secs(1);

/// The user's config can set all of these; it must not push the master into the background,
/// open its own tunnels, or hide why a login failed. `BatchMode` makes ssh fail where it would
/// ask.
const OPTIONS: [&str; 11] = [
    "ControlMaster=yes",
    "ControlPersist=no",
    "ForkAfterAuthentication=no",
    "ClearAllForwardings=yes",
    "RemoteCommand=none",
    "ForwardAgent=no",
    "ForwardX11=no",
    "ServerAliveInterval=15",
    "ServerAliveCountMax=3",
    "BatchMode=yes",
    "LogLevel=INFO",
];

/// Why there is no connection.
#[derive(Debug, PartialEq)]
pub enum Failure {
    /// Closed while it was starting.
    Cancelled,
    /// No usable key, or ssh would have to ask something.
    NeedsLogin(ForeignText),
    Failed(ConnectFailure, ForeignText),
}

impl Failure {
    fn other(text: impl std::fmt::Display) -> Self {
        Self::Failed(ConnectFailure::Other, ForeignText::new(&text.to_string()))
    }
}

pub struct Master {
    paths: Paths,
    host: String,
    socket: PathBuf,
    log: PathBuf,
    process: Mutex<Process>,
    changed: Condvar,
}

struct Process {
    phase: Phase,
    /// The login worked, so from now on an end is a drop.
    ready: bool,
    /// Somebody asked for the end.
    closing: bool,
}

enum Phase {
    NotStarted,
    /// Making room for the socket. Nobody else may use its path until this is over.
    Preparing,
    Running(Child),
    Ended,
}

impl Master {
    /// The host is a name from the SSH config. Nothing starts yet.
    pub fn new(paths: &Paths, host: &str) -> Arc<Self> {
        let id = short_hash(host);
        Arc::new(Self {
            paths: paths.clone(),
            host: host.to_string(),
            socket: paths.state_dir.join("s").join(&id),
            log: paths.state_dir.join("log").join(format!("ssh-{id}.log")),
            process: Mutex::new(Process {
                phase: Phase::NotStarted,
                ready: false,
                closing: false,
            }),
            changed: Condvar::new(),
        })
    }

    /// The process number while it runs.
    pub fn pid(&self) -> Option<u32> {
        match &self.lock().phase {
            Phase::Running(child) => Some(child.id()),
            _ => None,
        }
    }

    /// Returns when the login is done. `on_drop` runs when the connection ends after that
    /// without [`Master::close`].
    pub fn start(self: &Arc<Self>, on_drop: impl FnOnce() + Send + 'static) -> Result<(), Failure> {
        let deadline = Instant::now() + CONNECT_LIMIT;
        {
            let mut process = self.lock();
            if process.closing {
                return Err(Failure::Cancelled);
            }
            process.phase = Phase::Preparing;
        }
        let cleared = self.clear_the_place().map_err(Failure::other);
        if let Err(failure) = cleared.and_then(|()| self.spawn(on_drop)) {
            self.reap();
            return Err(failure);
        }
        let mut process = self.lock();
        loop {
            if process.closing {
                return Err(Failure::Cancelled);
            }
            if matches!(process.phase, Phase::Ended) {
                drop(process);
                return Err(self.why());
            }
            // ssh makes it right after the login, already open for connections.
            if self.socket.exists() {
                process.ready = true;
                return Ok(());
            }
            if Instant::now() > deadline {
                drop(process);
                self.close();
                return Err(match self.why() {
                    // It said nothing: whatever it talked to did not answer.
                    Failure::Failed(ConnectFailure::Other, text) => {
                        Failure::Failed(ConnectFailure::Unreachable, text)
                    }
                    failure => failure,
                });
            }
            let waited = (self.changed).wait_timeout(process, Duration::from_millis(20));
            process = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// A master of a daemon that was killed can still have the socket. With the socket there,
    /// ssh would connect without sharing the connection.
    fn clear_the_place(&self) -> io::Result<()> {
        for file in [&self.socket, &self.log] {
            let folder = file.parent().expect("both are in a folder");
            match fs::DirBuilder::new().mode(0o700).create(folder) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
        }
        if self.socket.symlink_metadata().is_ok() {
            let _ = self.control(&["-O", "exit"]);
            // It answers before it closes its ports, and the new one may want the same.
            let deadline = Instant::now() + KILL_LIMIT;
            while UnixStream::connect(&self.socket).is_ok() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            match fs::remove_file(&self.socket) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    fn spawn(self: &Arc<Self>, on_drop: impl FnOnce() + Send + 'static) -> Result<(), Failure> {
        let log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&self.log)
            .and_then(|log| log.set_len(0).map(|()| log))
            .map_err(Failure::other)?;
        let mut command = super::command(&self.paths).map_err(Failure::other)?;
        command.args(["-N", "-T", "-S"]);
        command.arg(super::socket_argument(&self.socket));
        OPTIONS.iter().for_each(|option| {
            command.args(["-o", option]);
        });
        // The log and stderr are the same file: the ssh of a jump host writes to stderr.
        command.arg("-E").arg(&self.log).arg("--").arg(&self.host);
        command.stdin(Stdio::null()).stdout(Stdio::null());
        // Its own group, to end what it started (`ProxyCommand`) together with it.
        command.stderr(log).process_group(0);

        // Under the lock, so that a close either sees the process or stops it from starting.
        let mut process = self.lock();
        if process.closing {
            return Err(Failure::Cancelled);
        }
        let child = command.spawn().map_err(Failure::other)?;
        let pid = child.id();
        process.phase = Phase::Running(child);
        drop(process);
        let master = self.clone();
        let watcher = thread::Builder::new().spawn(move || master.watch(pid, on_drop));
        if let Err(e) = watcher {
            // Nobody would notice its end.
            self.signal(libc::SIGKILL);
            return Err(Failure::other(e));
        }
        Ok(())
    }

    /// The only one that reaps the process, so everybody else may signal it: its number cannot
    /// belong to another process yet.
    fn watch(&self, pid: u32, on_drop: impl FnOnce()) {
        wait_without_reaping(pid);
        self.signal(libc::SIGTERM);
        self.reap();
        let process = self.lock();
        let dropped = process.ready && !process.closing;
        drop(process);
        if dropped {
            on_drop();
        }
    }

    /// For a process that has ended or was killed, or that never started.
    fn reap(&self) {
        let mut process = self.lock();
        if let Phase::Running(child) = &mut process.phase {
            let _ = child.wait();
        }
        process.phase = Phase::Ended;
        self.changed.notify_all();
    }

    /// To the process and what it started.
    fn signal(&self, signal: i32) {
        if let Phase::Running(child) = &self.lock().phase {
            // SAFETY: touches no memory. The process is not reaped, so the group is its own.
            unsafe { libc::kill(-(child.id() as i32), signal) };
        }
    }

    /// Asks it to end and does not wait. It will not start any more if it has not yet.
    pub fn begin_close(&self) {
        let mut process = self.lock();
        process.closing = true;
        if matches!(process.phase, Phase::NotStarted) {
            process.phase = Phase::Ended;
        }
        self.changed.notify_all();
        drop(process);
        self.signal(libc::SIGTERM);
    }

    /// When this returns, the process is gone and its ports are closed.
    pub fn close(&self) {
        close_all(std::slice::from_ref(&self), END_LIMIT);
    }

    pub fn is_ended(&self) -> bool {
        matches!(self.lock().phase, Phase::Ended)
    }

    fn wait_ended(&self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        let runs = |process: &mut Process| !matches!(process.phase, Phase::Ended);
        let waited = (self.changed).wait_timeout_while(self.lock(), left, runs);
        !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
    }

    /// `ssh -O ...`: the master itself answers.
    pub fn control(&self, arguments: &[&str]) -> Result<Output, RunError> {
        let mut command = super::control(&self.socket);
        command.args(arguments).args(super::ANY_HOST);
        run(command, b"", CONTROL_LIMIT)
    }

    /// Runs a command on the server.
    pub fn on_server(
        &self,
        command_line: &str,
        input: &[u8],
        limit: Duration,
    ) -> Result<Output, RunError> {
        let mut command = super::control(&self.socket);
        command.arg("-T").args(super::ANY_HOST).arg(command_line);
        run(command, input, limit)
    }

    /// How long the server takes to answer. Asks for a subsystem that does not exist: the
    /// server says no without starting a shell. It takes two answers, one for the session and
    /// one for the subsystem.
    pub fn response_time(&self) -> Duration {
        let mut command = super::control(&self.socket);
        command.arg("-s").args(super::ANY_HOST).arg("response-time");
        let started = Instant::now();
        let _ = run(command, b"", CONTROL_LIMIT);
        started.elapsed() / 2
    }

    /// From what ssh wrote.
    fn why(&self) -> Failure {
        let text = fs::read(&self.log).unwrap_or_default();
        // Only the end: a server can send a banner of any length.
        let end = &text[text.len().saturating_sub(64 * 1024)..];
        why(&String::from_utf8_lossy(end))
    }

    fn lock(&self) -> MutexGuard<'_, Process> {
        self.process.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The last line that says something known counts: what comes after it only repeats that the
/// connection is closed, and what comes before it can be a server's banner.
fn why(text: &str) -> Failure {
    use ConnectFailure::*;
    const BAD_HOST_KEY: &str = "Host key verification failed";
    let known = [
        ("Permission denied (", None),
        ("Too many authentication failures", None),
        (BAD_HOST_KEY, None),
        ("Could not resolve hostname", Some(NameNotFound)),
        ("Connection refused", Some(PortClosed)),
        ("timed out", Some(Unreachable)),
        ("No route to host", Some(Unreachable)),
        ("Network is unreachable", Some(Unreachable)),
        ("Host is down", Some(Unreachable)),
    ];
    let (words, reason) = (text.lines().rev())
        .find_map(|line| known.iter().find(|(words, _)| line.contains(words)))
        .unwrap_or(&("", Some(Other)));
    let foreign = ForeignText::new(text);
    match reason {
        // Else the key is only unknown.
        None if *words == BAD_HOST_KEY
            && text.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") =>
        {
            Failure::Failed(HostKeyChanged, foreign)
        }
        None => Failure::NeedsLogin(foreign),
        Some(reason) => Failure::Failed(*reason, foreign),
    }
}

/// Closes them all at the same time. After `limit` the rest is killed.
pub fn close_all<M: AsRef<Master>>(masters: &[M], limit: Duration) {
    masters.iter().for_each(|m| m.as_ref().begin_close());
    let deadline = Instant::now() + limit;
    let late: Vec<_> = (masters.iter())
        .filter(|m| !m.as_ref().wait_ended(deadline))
        .collect();
    (late.iter()).for_each(|m| m.as_ref().signal(libc::SIGKILL));
    let deadline = Instant::now() + KILL_LIMIT;
    late.iter().for_each(|m| {
        m.as_ref().wait_ended(deadline);
    });
}

impl AsRef<Master> for Master {
    fn as_ref(&self) -> &Master {
        self
    }
}

/// Every master that may still run. Dropping it closes them, so a panic closes them too.
#[derive(Default)]
pub struct Masters(Vec<Arc<Master>>);

impl Masters {
    pub fn add(&mut self, master: Arc<Master>) {
        self.0.retain(|master| !master.is_ended());
        self.0.push(master);
    }

    /// The ones of this host that are not gone yet. Two of them cannot have the socket.
    pub fn of(&self, host: &str) -> Vec<Arc<Master>> {
        let running = |m: &&Arc<Master>| m.host == host && !m.is_ended();
        self.0.iter().filter(running).cloned().collect()
    }

    pub fn begin_close(&self) {
        self.0.iter().for_each(|master| master.begin_close());
    }

    pub fn close(&mut self, limit: Duration) {
        close_all(&std::mem::take(&mut self.0), limit);
    }
}

impl Drop for Masters {
    fn drop(&mut self) {
        self.close(END_LIMIT);
    }
}

fn wait_without_reaping(pid: u32) {
    loop {
        // SAFETY: an all-zero `siginfo_t` is valid, and the call only writes into it.
        let result = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        if result == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return;
        }
    }
}

/// Ten characters, the same in every build, because a later daemon has to find the socket
/// again. FNV-1a, folded to 40 bits.
fn short_hash(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{:010x}", (hash ^ (hash >> 40)) & 0xff_ffff_ffff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_socket_never_changes() {
        assert_eq!(short_hash("atlas-staging"), "b6fc7c73fc");
        assert_eq!(short_hash("").len(), 10);
        assert_ne!(short_hash("a"), short_hash("b"));
        let hashes: std::collections::BTreeSet<_> = (0..5000)
            .map(|n| short_hash(&format!("host-{n}")))
            .collect();
        assert_eq!(hashes.len(), 5000);
    }

    #[test]
    fn ssh_text_becomes_a_reason() {
        use ConnectFailure::*;
        let reason = |text: &str| match why(text) {
            Failure::Failed(reason, _) => Some(reason),
            Failure::NeedsLogin(_) => None,
            Failure::Cancelled => panic!("never from a text"),
        };
        for (text, expected) in [
            ("me@192.0.2.1: Permission denied (publickey).\r\n", None),
            ("Host key verification failed.\n", None),
            (
                "ssh: Could not resolve hostname atlas: Name or service not known",
                Some(NameNotFound),
            ),
            (
                "ssh: connect to host 192.0.2.1 port 22: Connection refused",
                Some(PortClosed),
            ),
            (
                "ssh: connect to host 192.0.2.1 port 22: Connection timed out",
                Some(Unreachable),
            ),
            (
                "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key verification failed.",
                Some(HostKeyChanged),
            ),
            ("Bad configuration option: x", Some(Other)),
            ("", Some(Other)),
            // The jump host said no; the outer ssh only sees a closed connection.
            (
                "me@jump: Permission denied (publickey).\nConnection closed by UNKNOWN port 65535",
                None,
            ),
            // A banner cannot change the reason.
            (
                "REMOTE HOST IDENTIFICATION HAS CHANGED\nConnection refused\nme@a: Permission denied (publickey).",
                None,
            ),
        ] {
            assert_eq!(reason(text), expected, "{text}");
        }
    }
}
