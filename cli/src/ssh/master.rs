//! The shared connection of one host: one long-running ssh process, called the master. Scans
//! and tunnels go through its socket.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use super::Askpass;
use super::exit::Exit;
use super::processes::{self, Folder};
use super::run::{Output, RunError, run};
use super::way::{self, Leg, Way};
use crate::paths::Paths;
use crate::proto::ForeignText;
use crate::proto::state::ConnectFailure;

/// From the start of ssh to a login, or from the last answer of the user. Long enough to confirm a
/// key in the window of a key agent.
const CONNECT_LIMIT: Duration = Duration::from_secs(30);

/// For a server to show its key when nobody is asked, in seconds: less than [`CONNECT_LIMIT`], so
/// that a silence after that is not the server's. Behind a jump host it is more than
/// [`JUMP_HOST_MOST`], which each jump host gets at most.
const DIRECT_LIMIT: u64 = 20;
const BEHIND_LIMIT: u64 = 25;
const JUMP_HOST_MOST: u64 = 20;

/// For an answer of the master itself, which does not need the server.
const CONTROL_LIMIT: Duration = Duration::from_secs(5);

/// For an answer that the server gives, as for a port that it has to open.
const SERVER_LIMIT: Duration = Duration::from_secs(10);

/// For a master of an earlier daemon to say that it is there.
const ADOPT_LIMIT: Duration = Duration::from_secs(3);

/// For a jump host to show its key.
const GREETING_LIMIT: Duration = Duration::from_secs(10);

/// For a master to end by itself before it is killed.
const END_LIMIT: Duration = Duration::from_secs(2);

/// For the system to clean up after a kill.
const KILL_LIMIT: Duration = Duration::from_secs(1);

/// A server can send a banner of any length, and a forward writes a line for every connection
/// that its program refuses. Only the last part of the log is ever read.
const LOG_READ: u64 = 64 * 1024;
const LOG_LIMIT: u64 = 1024 * 1024;

/// The user's config can set all of these; it must not push the master into the background,
/// open its own tunnels, or hide why a login failed.
const OPTIONS: [&str; 10] = [
    "ControlMaster=yes",
    "ControlPersist=no",
    "ForkAfterAuthentication=no",
    "ClearAllForwardings=yes",
    "RemoteCommand=none",
    "ForwardAgent=no",
    "ForwardX11=no",
    "ServerAliveInterval=15",
    "ServerAliveCountMax=3",
    "LogLevel=INFO",
];

/// Why there is no connection.
#[derive(Debug, PartialEq)]
pub enum Failure {
    /// Closed while it was starting.
    Cancelled,
    /// No usable key, or ssh would have to ask something.
    NeedsLogin(ForeignText),
    /// The server was there, but the login did not go on, most likely because something on this
    /// machine waits for a person, as the window of a key agent does. Only without questions.
    WaitsHere(ForeignText),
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
    /// The name of its socket.
    id: String,
    /// Else it fails where it would ask.
    askpass: Option<Askpass>,
    socket: PathBuf,
    log: PathBuf,
    process: Mutex<Process>,
    changed: Condvar,
    /// Held for reading by every ssh that talks to the socket, see [`Master::call`].
    calls: RwLock<()>,
}

struct Process {
    phase: Phase,
    /// The login worked, so from now on an end is a drop.
    ready: bool,
    /// Somebody asked for the end.
    closing: bool,
    /// It has ended without being asked. What it started may still have to go.
    died: bool,
    /// Since when the time for the login counts. None while a question is open.
    counts_since: Option<Instant>,
}

enum Phase {
    NotStarted,
    /// Making room for the socket. Nobody else may use its path until this is over.
    Preparing,
    Running(Child),
    /// The daemon before this one has started it, so nobody here reaps it, and its number can
    /// belong to another process after its end.
    Adopted(u32),
    Ended,
}

impl Master {
    /// The host is a name from the SSH config. Nothing starts yet.
    pub fn new(paths: &Paths, host: &str) -> Arc<Self> {
        Self::make(paths, host, None)
    }

    /// One that can ask the user something.
    pub fn that_asks(paths: &Paths, host: &str, askpass: Askpass) -> Arc<Self> {
        Self::make(paths, host, Some(askpass))
    }

    fn make(paths: &Paths, host: &str, askpass: Option<Askpass>) -> Arc<Self> {
        let id = short_hash(host);
        Arc::new(Self {
            paths: paths.clone(),
            host: host.to_string(),
            askpass,
            socket: paths.sockets().join(&id),
            log: paths.state_dir.join("log").join(format!("ssh-{id}.log")),
            id,
            process: Mutex::new(Process {
                phase: Phase::NotStarted,
                ready: false,
                closing: false,
                died: false,
                counts_since: None,
            }),
            changed: Condvar::new(),
            calls: RwLock::new(()),
        })
    }

    /// The process number while it runs.
    pub fn pid(&self) -> Option<u32> {
        match &self.lock().phase {
            Phase::Running(child) => Some(child.id()),
            Phase::Adopted(pid) => Some(*pid),
            _ => None,
        }
    }

    /// The master that an earlier daemon has started for this host, when `rows` say that the
    /// process is it and it answers. Everything in its group stays as it is, and so does its log.
    pub fn adopt(
        paths: &Paths,
        host: &str,
        pid: u32,
        rows: &[processes::Row],
    ) -> Option<Arc<Self>> {
        let master = Self::make(paths, host, None);
        if !Folder::new(&paths.state_dir).is_master(rows, pid, &master.id) {
            return None;
        }
        {
            let mut process = master.lock();
            process.phase = Phase::Adopted(pid);
            process.ready = true;
        }
        let command = master.control_command(&["-O", "check"]);
        let output = master.call(command, b"", ADOPT_LIMIT).ok()?;
        // The socket can belong to another one.
        names(&output, pid).then_some(master)
    }

    /// The name of its socket.
    pub fn socket_name(&self) -> &str {
        &self.id
    }

    /// The login has worked, and nothing has ended it since.
    pub fn is_connected(&self) -> bool {
        let process = self.lock();
        let runs = matches!(process.phase, Phase::Running(_) | Phase::Adopted(_));
        runs && process.ready && !process.closing && !process.died
    }

    /// `on_drop` as in [`Master::start`]. Until this, nobody notices the end of an adopted one.
    pub fn watch_adopted(
        self: &Arc<Self>,
        on_drop: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        let master = self.clone();
        let exit = match self.pid() {
            Some(pid) => Exit::of(pid)?,
            None => None,
        };
        thread::Builder::new().spawn(move || {
            master.wait_for_adopted(exit);
            master.has_ended(on_drop);
        })?;
        Ok(())
    }

    /// For an adopted one that nobody can watch.
    pub fn give_up(&self) {
        self.kill();
        self.reap();
    }

    /// Its number can have become another process before `exit` had a hold of it, so the command
    /// line is checked once more. After that it cannot.
    fn wait_for_adopted(&self, exit: Option<Exit>) {
        let (Some(exit), Some(pid)) = (exit, self.pid()) else {
            return;
        };
        let folder = Folder::new(&self.paths.state_dir);
        let is_other = |rows: Vec<_>| !folder.is_master(&rows, pid, &self.id);
        if processes::list().is_some_and(is_other) {
            return;
        }
        let _ = exit.wait();
    }

    /// Which ssh programs log in on the way to the host.
    pub fn way(&self) -> Way {
        way::read(|| super::command(&self.paths), &self.host)
    }

    /// What ssh says when it goes only as far as this jump host. It never asks, and it sends that
    /// host no key and no password. The ones before it on the way are logged in to as always.
    pub fn greeting_of(&self, leg: &Leg) -> Option<String> {
        let mut command = super::command(&self.paths).ok()?;
        command.args(["-N", "-T", "-S", "none", "-l", &leg.settings.user]);
        command.args(["-p", &leg.settings.port.to_string()]);
        if let Some(jumps) = &leg.through {
            command.args(["-J", jumps]);
        }
        for option in [
            "ControlMaster=no",
            "ForkAfterAuthentication=no",
            "ClearAllForwardings=yes",
            "RemoteCommand=none",
            "LogLevel=INFO",
            "PreferredAuthentications=none",
        ] {
            command.args(["-o", option]);
        }
        command.arg("--").arg(&leg.name);
        let output = run(command, b"", GREETING_LIMIT).ok()?;
        Some(String::from_utf8_lossy(&output.stderr).into_owned())
    }

    pub fn asks(&self) -> bool {
        self.askpass.is_some()
    }

    /// The time for the login stops while a question is open, and starts again after it.
    pub fn stop_the_clock(&self, stopped: bool) {
        self.lock().counts_since = (!stopped).then(Instant::now);
    }

    /// Returns when the login is done. `on_drop` runs when the connection ends after that
    /// without [`Master::close`]. The way can be empty when it is not known.
    pub fn start(
        self: &Arc<Self>,
        way: &Way,
        on_drop: impl FnOnce() + Send + 'static,
    ) -> Result<(), Failure> {
        {
            let mut process = self.lock();
            if process.closing {
                return Err(Failure::Cancelled);
            }
            process.phase = Phase::Preparing;
            process.counts_since = Some(Instant::now());
        }
        let cleared = self.clear_the_place().map_err(Failure::other);
        if let Err(failure) = cleared.and_then(|()| self.spawn(way, on_drop)) {
            self.reap();
            return Err(failure);
        }
        let started = Instant::now();
        let mut process = self.lock();
        loop {
            if process.closing {
                return Err(Failure::Cancelled);
            }
            if matches!(process.phase, Phase::Ended) {
                drop(process);
                return Err(match self.why() {
                    Failure::Failed(ConnectFailure::Unreachable, text)
                        if started.elapsed() >= Duration::from_secs(BEHIND_LIMIT)
                            && self.waits_before_the_end(way) =>
                    {
                        Failure::WaitsHere(text)
                    }
                    failure => failure,
                });
            }
            self.limit_log();
            // ssh makes it right after the login, already open for connections.
            if self.socket.exists() {
                drop(process);
                let is_ours = self.has_the_socket();
                process = self.lock();
                let runs = matches!(process.phase, Phase::Running(_)) && !process.died;
                match is_ours {
                    // Its end is on the way.
                    _ if !runs || process.closing => {}
                    Some(true) => {
                        process.ready = true;
                        return Ok(());
                    }
                    Some(false) => {
                        drop(process);
                        self.close();
                        return Err(Failure::other("another ssh has the socket"));
                    }
                    None => {}
                }
            }
            if (process.counts_since).is_some_and(|since| since.elapsed() > CONNECT_LIMIT) {
                drop(process);
                self.close();
                return Err(match self.why() {
                    // It said nothing. With a time limit of its own, it would have if the server
                    // had not answered.
                    Failure::Failed(ConnectFailure::Other, text) => {
                        match self.asks() || way.legs.is_empty() {
                            true => Failure::Failed(ConnectFailure::Unreachable, text),
                            false => Failure::WaitsHere(text),
                        }
                    }
                    failure => failure,
                });
            }
            let waited = (self.changed).wait_timeout(process, Duration::from_millis(20));
            process = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// In seconds, as for `ConnectTimeout`.
    fn time_limit(&self, way: &Way) -> Option<String> {
        let settings = &way.legs.first()?.settings;
        if self.asks() {
            // The user's own limit, where no other ssh has to be waited for.
            return (settings.is_direct()).then(|| settings.connect_timeout.clone());
        }
        let own = settings.connect_timeout.parse().ok().filter(|own| *own > 0);
        let limit = match settings.is_direct() {
            true => DIRECT_LIMIT,
            false => BEHIND_LIMIT,
        };
        // The limit of the user can be too short to tell who has not answered.
        let own = own.filter(|_| settings.jump_host.is_none());
        Some(own.map_or(limit, |own: u64| own.min(limit)).to_string())
    }

    /// Whether the time was over at a jump host that is there, given that the ssh for the host
    /// itself had no answer for [`BEHIND_LIMIT`]. A jump host that does not answer would have
    /// ended it before that.
    fn waits_before_the_end(&self, way: &Way) -> bool {
        let Some((first, jumps)) = way.legs.split_first() else {
            return false;
        };
        let has_said_all = |leg: &Leg| {
            let settings = &leg.settings;
            let limit = settings.connect_timeout.parse::<u64>();
            // Without a limit it is ours.
            let is_short = limit.map_or(true, |limit| (1..=JUMP_HOST_MOST).contains(&limit));
            is_short && !settings.shares_connection
        };
        let text = self.text();
        let through = text.lines().filter(|line| line.starts_with(IS_THROUGH));
        !self.asks()
            && first.settings.jump_host.is_some()
            && jumps.iter().all(has_said_all)
            && through.count() < jumps.len()
    }

    /// An ssh of an earlier daemon that nobody could end yet can finish its login first. Then this
    /// one goes on without a socket, and what is asked for would open in the other one, which is
    /// ended a moment later. `None` when it does not answer in time.
    fn has_the_socket(&self) -> Option<bool> {
        let pid = self.pid()?;
        match self.control(&["-O", "check"]) {
            Ok(output) => Some(names(&output, pid)),
            Err(_) => None,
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
            // Not through `call`: this is about the master before this one.
            let _ = run(self.control_command(&["-O", "exit"]), b"", CONTROL_LIMIT);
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

    fn spawn(
        self: &Arc<Self>,
        way: &Way,
        on_drop: impl FnOnce() + Send + 'static,
    ) -> Result<(), Failure> {
        let log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&self.log)
            .and_then(|log| log.set_len(0).map(|()| log))
            .map_err(Failure::other)?;
        let command = match &self.askpass {
            Some(askpass) => super::login_command(&self.paths, askpass),
            None => super::unasked_command(&self.paths),
        };
        let mut command = command.map_err(Failure::other)?;
        command.args(["-N", "-T", "-S"]);
        command.arg(super::socket_argument(&self.socket));
        for option in OPTIONS {
            command.args(["-o", option]);
        }
        if let Some(limit) = self.time_limit(way) {
            command.arg("-o").arg(format!("ConnectTimeout={limit}"));
        }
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
            self.kill();
            return Err(Failure::other(e));
        }
        Ok(())
    }

    /// The only one that reaps the process, so everybody else may signal it: its number cannot
    /// belong to another process yet.
    fn watch(&self, pid: u32, on_drop: impl FnOnce()) {
        wait_without_reaping(pid);
        self.has_ended(on_drop);
    }

    fn has_ended(&self, on_drop: impl FnOnce()) {
        {
            // Before the rest is killed: the end of a helper makes the daemon close the login,
            // which must not count as the reason then.
            let mut process = self.lock();
            process.died = !process.closing;
        }
        // The ssh for a jump host can still be there, with a question open.
        self.end_group();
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
    fn signal(&self, signals: &[i32]) {
        let adopted = match &self.lock().phase {
            Phase::Running(child) => {
                for &signal in signals {
                    // SAFETY: touches no memory. The process is not reaped, so the group is its
                    // own.
                    unsafe { libc::kill(-(child.id() as i32), signal) };
                }
                return;
            }
            Phase::Adopted(pid) => *pid,
            _ => return,
        };
        Folder::new(&self.paths.state_dir).signal(adopted, &self.id, signals);
    }

    /// During a login, an ssh that loses its question sends an empty password, up to three
    /// times, and servers block an address for that. So none of them may run on when the first
    /// one, or a helper, is gone: they are all stopped before they are all killed.
    fn kill(&self) {
        self.signal(&[libc::SIGSTOP, libc::SIGKILL]);
    }

    fn end_group(&self) {
        let ready = self.lock().ready;
        match ready {
            true => self.signal(&[libc::SIGTERM]),
            false => self.kill(),
        }
    }

    /// Asks it to end, or kills it during a login, and does not wait. It will not start any more
    /// if it has not yet. After this returns, a login sends nothing more to a server.
    pub fn begin_close(&self) {
        let mut process = self.lock();
        match process.phase {
            Phase::Ended => return,
            Phase::NotStarted => process.phase = Phase::Ended,
            Phase::Preparing | Phase::Running(_) | Phase::Adopted(_) => {}
        }
        // Why it ended counts, not that it would have been closed.
        process.closing |= !process.died;
        self.changed.notify_all();
        drop(process);
        self.end_group();
    }

    /// When this returns, the process is gone and its ports are closed.
    pub fn close(&self) {
        close_all(std::slice::from_ref(&self), END_LIMIT);
    }

    pub fn is_ended(&self) -> bool {
        matches!(self.lock().phase, Phase::Ended)
    }

    /// Also every ssh that went through it, see [`Master::call`].
    fn is_gone(&self) -> bool {
        let free = !matches!(self.calls.try_write(), Err(TryLockError::WouldBlock));
        self.is_ended() && free
    }

    /// Closes it and waits until nothing talks to its socket any more.
    pub fn make_room(&self) {
        while !self.is_ended() {
            self.close();
        }
        drop(self.calls.write());
    }

    fn wait_ended(&self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        let runs = |process: &mut Process| !matches!(process.phase, Phase::Ended);
        let waited = (self.changed).wait_timeout_while(self.lock(), left, runs);
        !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
    }

    /// The next master of this host has the same socket. So nothing starts here once this one
    /// ends, and the next one waits for what still runs: a port that was asked for here must
    /// never open there, where nobody knows about it.
    fn call(&self, command: Command, input: &[u8], limit: Duration) -> Result<Output, RunError> {
        let _call = self.calls.read().unwrap_or_else(PoisonError::into_inner);
        let is_over = {
            let process = self.lock();
            process.closing || process.died || matches!(process.phase, Phase::Ended)
        };
        if is_over {
            return Err(RunError::CannotRun(io::ErrorKind::NotConnected.into()));
        }
        self.limit_log();
        run(command, input, limit)
    }

    /// Empties the log when it is too long. Both of its writers, `-E` and stderr, append, so
    /// they go on at the new end. What they write at this very moment can be lost.
    fn limit_log(&self) {
        let is_long = fs::metadata(&self.log).is_ok_and(|log| log.len() > LOG_LIMIT);
        if is_long && let Ok(log) = fs::OpenOptions::new().write(true).open(&self.log) {
            let _ = log.set_len(0);
        }
    }

    fn control_command(&self, arguments: &[&str]) -> Command {
        let mut command = super::control(&self.socket);
        command.args(arguments).args(super::ANY_HOST);
        command
    }

    /// `ssh -O ...`: the master itself answers.
    pub fn control(&self, arguments: &[&str]) -> Result<Output, RunError> {
        self.call(self.control_command(arguments), b"", CONTROL_LIMIT)
    }

    /// The same for what the master has to ask the server.
    pub fn control_server(&self, arguments: &[&str]) -> Result<Output, RunError> {
        self.call(self.control_command(arguments), b"", SERVER_LIMIT)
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
        self.call(command, input, limit)
    }

    /// How long the server takes to answer. Asks for a subsystem that does not exist: the
    /// server says no without starting a shell. It takes two answers, one for the session and
    /// one for the subsystem.
    pub fn response_time(&self) -> Duration {
        let started = Instant::now();
        self.answers();
        started.elapsed() / 2
    }

    /// Whether the server answers within a few seconds, whatever it says. An ssh that has ended
    /// counts too: its end is noticed anyway.
    pub fn answers(&self) -> bool {
        let mut command = super::control(&self.socket);
        command.arg("-s").args(super::ANY_HOST).arg("response-time");
        let result = self.call(command, b"", CONTROL_LIMIT);
        !matches!(result, Err(RunError::TimedOut))
    }

    /// The end of what ssh wrote.
    pub fn text(&self) -> String {
        let read = || {
            let mut log = fs::File::open(&self.log)?;
            let start = log.metadata()?.len().saturating_sub(LOG_READ);
            log.seek(SeekFrom::Start(start))?;
            let mut text = Vec::new();
            log.take(LOG_READ).read_to_end(&mut text)?;
            io::Result::Ok(text)
        };
        String::from_utf8_lossy(&read().unwrap_or_default()).into_owned()
    }

    fn why(&self) -> Failure {
        let text = without_notes(&self.text());
        match why(&text) {
            // The user was there for every question, so it is not for lack of an answer.
            Failure::NeedsLogin(foreign) if self.asks() => {
                let reason = match is_about_host_key(&text) {
                    true => ConnectFailure::Other,
                    false => ConnectFailure::LoginRefused,
                };
                Failure::Failed(reason, foreign)
            }
            failure => failure,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Process> {
        self.process.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whether this answer to `-O check` comes from the master with this number.
fn names(output: &Output, pid: u32) -> bool {
    let says = String::from_utf8_lossy(&output.stderr);
    output.status.success() && says.contains(&format!("(pid={pid})"))
}

/// Without what the ssh of a jump host only says because we make it tell more, see
/// [`super::unasked_command`].
fn without_notes(text: &str) -> String {
    let notes = [
        IS_THROUGH,
        "Transferred: ",
        "Bytes per second: ",
        "Killed by signal ",
    ];
    let is_note = |line: &&str| notes.iter().any(|note| line.starts_with(note));
    text.split_inclusive('\n')
        .filter(|line| !is_note(line))
        .collect()
}

/// What the ssh of a jump host says when its login has worked.
const IS_THROUGH: &str = "Authenticated to ";

const BAD_HOST_KEY: &str = "Host key verification failed";

/// Whether the last word is that the host key is not trusted, and not that the login failed.
fn is_about_host_key(text: &str) -> bool {
    let refused = ["Permission denied (", "Too many authentication failures"];
    let last = (text.lines().rev()).find(|line| {
        line.contains(BAD_HOST_KEY) || refused.iter().any(|words| line.contains(words))
    });
    last.is_some_and(|line| line.contains(BAD_HOST_KEY))
}

/// The last line that says something known counts: what comes after it only repeats that the
/// connection is closed, and what comes before it can be a server's banner.
fn why(text: &str) -> Failure {
    use ConnectFailure::*;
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
    (late.iter()).for_each(|m| m.as_ref().kill());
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
        self.0.retain(|master| !master.is_gone());
        self.0.push(master);
    }

    /// The ones of this host that are not gone yet. Two of them cannot have the socket.
    pub fn of(&self, host: &str) -> Vec<Arc<Master>> {
        let running = |m: &&Arc<Master>| m.host == host && !m.is_gone();
        self.0.iter().filter(running).cloned().collect()
    }

    pub fn begin_close(&self) {
        self.0.iter().for_each(|master| master.begin_close());
    }

    /// Lets go of these, so that they outlive this daemon.
    pub fn leave(&mut self, kept: &[Arc<Master>]) {
        (self.0).retain(|master| !kept.iter().any(|kept| Arc::ptr_eq(kept, master)));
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

/// Returns when a child of this process has ended.
pub fn wait_without_reaping(pid: u32) {
    // There, `waitid` also returns for a child that was only stopped (tested on macOS 27.3). Who
    // reaps it next would wait for ever.
    #[cfg(target_os = "macos")]
    if Exit::of(pid).is_ok_and(|exit| exit.is_none_or(|exit| exit.wait().is_ok())) {
        return;
    }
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
    fn a_stopped_process_has_not_ended() {
        let mut child = Command::new("sleep").arg("60").spawn().unwrap();
        let pid = child.id();
        let (sender, ended) = std::sync::mpsc::channel();
        thread::spawn(move || {
            wait_without_reaping(pid);
            sender.send(()).unwrap();
        });
        // SAFETY: a signal to a child that is not reaped yet.
        assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGSTOP) }, 0);
        assert!(ended.recv_timeout(Duration::from_millis(500)).is_err());
        child.kill().unwrap();
        assert_eq!(ended.recv_timeout(Duration::from_secs(10)), Ok(()));
        child.wait().unwrap();
    }

    #[test]
    fn a_failure_does_not_show_what_only_we_wanted_to_know() {
        let text = "Authenticated to box ([192.0.2.1]:22) using \"publickey\".\r\n\
                    channel 0: open failed: connect failed: No route to host\r\n\
                    Transferred: sent 1, received 2 bytes, in 0.1 seconds\r\n\
                    Bytes per second: sent 1.0, received 2.0\r\nthe end";
        let expected = "channel 0: open failed: connect failed: No route to host\r\nthe end";
        assert_eq!(without_notes(text), expected);
    }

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
            Failure::Cancelled | Failure::WaitsHere(_) => panic!("never from a text"),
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
