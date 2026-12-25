//! A client's connection to the daemon, and the one place that starts a daemon.

use std::io::{self, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::paths::Paths;
use crate::proto::action::Action;
use crate::proto::frame::{LineReader, ReadError, to_line};
use crate::proto::{
    ActionId, ClientKind, ClientMessage, ClosingReason, DaemonMessage, Hello, PROTOCOL, Verdict,
    Welcome,
};

/// For a daemon to start, or to come back after a handover.
const START_LIMIT: Duration = Duration::from_secs(10);

/// For a running daemon to answer a `hello`.
const WELCOME_LIMIT: Duration = Duration::from_secs(5);

/// An accepted connection.
pub struct Connection {
    stream: UnixStream,
    reader: LineReader<BufReader<UnixStream>>,
    last_action: u64,
}

#[derive(Debug)]
pub enum Error {
    /// The protocols differ and this build may not take over.
    UpdateNeeded {
        /// Else this build is the older one.
        daemon_is_older: bool,
    },
    Failed(String),
}

fn failed(what: &str, e: impl std::fmt::Display) -> Error {
    Error::Failed(format!("{what}: {e}"))
}

/// What came of one try.
enum Greeting {
    Accepted(Connection),
    /// The daemon ends for this client, which starts the next one.
    HandingOver,
    /// The daemon ends for another client, which starts the next one.
    HandoverToOther,
    NoDaemon,
}

/// Starts the daemon if none runs.
pub fn connect(paths: &Paths, client: ClientKind) -> Result<Connection, Error> {
    let deadline = Instant::now() + START_LIMIT;
    let mut may_start = true;
    let mut starting: Option<Receiver<io::Result<Output>>> = None;
    loop {
        match greet(paths, client)? {
            Greeting::Accepted(connection) => return Ok(connection),
            Greeting::HandingOver => may_start = true,
            Greeting::HandoverToOther => may_start = false,
            Greeting::NoDaemon if !may_start => {}
            Greeting::NoDaemon => match starting.as_ref().map(Receiver::try_recv) {
                None => starting = Some(start(paths).map_err(|e| failed("cannot start", e))?),
                Some(Err(TryRecvError::Empty)) => {}
                // Another daemon was faster, and that one is gone again too.
                Some(Ok(Ok(output))) if output.status.success() => starting = None,
                Some(Ok(Ok(output))) => {
                    let text = String::from_utf8_lossy(&output.stderr);
                    let reason = match text.trim() {
                        // From here on it writes to its log.
                        "" => format!("{}, see {}", output.status, paths.daemon_log().display()),
                        text => text.to_string(),
                    };
                    return Err(failed("the daemon did not start", reason));
                }
                Some(Ok(Err(e))) => return Err(failed("the daemon did not start", e)),
                Some(Err(e)) => return Err(failed("the daemon did not start", e)),
            },
        }
        if Instant::now() > deadline {
            return Err(Error::Failed(format!(
                "no daemon answered within {} seconds",
                START_LIMIT.as_secs()
            )));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// The daemon detaches itself from the terminal. The receiver gets its end, with what it
/// wrote before it was ready.
fn start(paths: &Paths) -> io::Result<Receiver<io::Result<Output>>> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg("--state-dir").arg(&paths.state_dir);
    if let Some(config) = &paths.ssh_config {
        command.arg("--ssh-config").arg(config);
    }
    let daemon = command
        .arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let (sender, receiver) = channel();
    // Waits for as long as this process runs, so an ended daemon is never left as a zombie.
    thread::spawn(move || sender.send(daemon.wait_with_output()));
    Ok(receiver)
}

fn greet(paths: &Paths, client: ClientKind) -> Result<Greeting, Error> {
    let socket = paths.socket();
    let stream = match UnixStream::connect(&socket) {
        Ok(stream) => stream,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
            return Ok(Greeting::NoDaemon);
        }
        Err(e) => return Err(failed(&socket.display().to_string(), e)),
    };
    let broken = |e| failed("cannot talk to the daemon", e);
    match stream.set_read_timeout(Some(WELCOME_LIMIT)) {
        Err(e) if is_closed(&e) => return Ok(Greeting::NoDaemon),
        result => result.map_err(broken)?,
    }
    let reader = LineReader::new(BufReader::new(stream.try_clone().map_err(broken)?));
    let mut connection = Connection {
        stream,
        reader,
        last_action: 0,
    };
    // An error here shows up as an end when reading.
    let _ = connection.send(&ClientMessage::Hello(Hello {
        protocol: PROTOCOL,
        build: crate::build_number(),
        client,
        // Must become false on a Mac where the app is installed (see `Hello`), together with
        // asking the app to start the daemon.
        can_take_over: true,
    }));
    loop {
        let welcome = match connection.reader.read() {
            Ok(Some(DaemonMessage::Welcome(welcome))) => welcome,
            Ok(Some(DaemonMessage::Closing {
                reason: ClosingReason::Handover,
            })) => return Ok(Greeting::HandoverToOther),
            // It ended just now.
            Ok(None | Some(DaemonMessage::Closing { .. })) => return Ok(Greeting::NoDaemon),
            Ok(Some(_)) => return Err(broken(io::ErrorKind::InvalidData.into())),
            Err(ReadError::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                return Err(Error::Failed(format!(
                    "the daemon runs but gave no answer in {} seconds",
                    WELCOME_LIMIT.as_secs()
                )));
            }
            Err(ReadError::Io(_)) => return Ok(Greeting::NoDaemon),
            Err(e) => return Err(failed("cannot talk to the daemon", e)),
        };
        return match welcome.verdict {
            Verdict::Accepted => {
                match connection.stream.set_read_timeout(None) {
                    Err(e) if is_closed(&e) => return Ok(Greeting::NoDaemon),
                    result => result.map_err(broken)?,
                }
                let _ = connection.act(environment());
                Ok(Greeting::Accepted(connection))
            }
            Verdict::HandingOver => Ok(Greeting::HandingOver),
            Verdict::HandoverWaiting => continue,
            Verdict::UpdateNeeded => Err(update_needed(&welcome)),
        };
    }
}

/// macOS says "invalid argument" for a timeout on a socket that the other side has closed
/// (from memory of Apple's source). Linux never does.
fn is_closed(e: &io::Error) -> bool {
    e.kind() == ErrorKind::InvalidInput
}

/// A later protocol always has the higher number.
fn update_needed(welcome: &Welcome) -> Error {
    Error::UpdateNeeded {
        daemon_is_older: welcome.protocol < PROTOCOL,
    }
}

fn environment() -> Action {
    let value = |name| std::env::var(name).ok();
    Action::ReportEnvironment {
        path: value("PATH"),
        ssh_auth_sock: value("SSH_AUTH_SOCK"),
    }
}

impl Connection {
    /// The next message, or `None` when the connection is over.
    pub fn read(&mut self) -> Result<Option<DaemonMessage>, ReadError> {
        self.reader.read()
    }

    /// The reply will have the id this returns.
    pub fn act(&mut self, action: Action) -> io::Result<ActionId> {
        self.last_action += 1;
        let id = ActionId(format!("a{}", self.last_action));
        self.send(&ClientMessage::Action {
            id: id.clone(),
            action,
        })?;
        Ok(id)
    }

    fn send(&mut self, message: &ClientMessage) -> io::Result<()> {
        let line = to_line(message).map_err(|_| io::Error::from(ErrorKind::InvalidInput))?;
        self.stream.write_all(&line)
    }
}
