//! A client's connection to the daemon, and the one place that starts a daemon.

use std::io::{self, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::paths::Paths;
use crate::proto::action::Action;
use crate::proto::frame::{LineReader, ReadError, to_line};
use crate::proto::{
    ActionId, Answer, ClientId, ClientKind, ClientMessage, ClosingReason, DaemonMessage, Hello,
    PROTOCOL, PromptId, Verdict,
};

/// For a daemon to start, or to come back after a handover.
const START_LIMIT: Duration = Duration::from_secs(10);

/// For a running daemon to answer a `hello`.
const WELCOME_LIMIT: Duration = Duration::from_secs(5);

/// An accepted connection. The two halves can go to different threads.
pub struct Connection {
    pub reader: Reader,
    pub writer: Writer,
    /// Who this client is in the state.
    pub client_id: ClientId,
}

pub struct Reader(LineReader<BufReader<UnixStream>>);

pub struct Writer {
    stream: UnixStream,
    last_action: u64,
}

/// Whether to start a daemon if none runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    IfNeeded,
    /// After a handover: the client that got `handing_over` does it.
    Never,
}

#[derive(Debug)]
pub enum Error {
    /// The protocols differ and this build may not take over.
    UpdateNeeded(Update),
    Failed(String),
}

/// What ends an "update needed".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    /// This build is the older one.
    UseTheNewerOne,
    /// The daemon belongs to the menu bar app, which is older.
    InstallApp,
    /// The daemon is older, and a build without a number never replaces one.
    BuildWithScript,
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

/// Waits up to [`START_LIMIT`] for a daemon that is just starting. While a login is open in an
/// older one that this build is to replace, it waits for as long as that takes; `on_wait` hears
/// of it.
pub fn connect(
    paths: &Paths,
    client: ClientKind,
    start_one: Start,
    mut on_wait: impl FnMut(),
) -> Result<Connection, Error> {
    let mut deadline = Instant::now() + START_LIMIT;
    let mut may_start = start_one == Start::IfNeeded;
    let mut starting: Option<Receiver<io::Result<Output>>> = None;
    loop {
        match greet(paths, client, &mut on_wait)? {
            Greeting::Accepted(connection) => return Ok(connection),
            Greeting::HandingOver => {
                may_start = true;
                deadline = Instant::now() + START_LIMIT;
            }
            Greeting::HandoverToOther => {
                may_start = false;
                deadline = Instant::now() + START_LIMIT;
            }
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
    let mut command = Command::new(crate::program()?);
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

fn greet(paths: &Paths, client: ClientKind, on_wait: &mut impl FnMut()) -> Result<Greeting, Error> {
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
    let mut reader = Reader(reader);
    let mut writer = Writer {
        stream,
        last_action: 0,
    };
    // An error here shows up as an end when reading.
    let _ = writer.send(&ClientMessage::Hello(hello(client, app_is_installed())));
    loop {
        let welcome = match reader.read() {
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
                match writer.stream.set_read_timeout(None) {
                    Err(e) if is_closed(&e) => return Ok(Greeting::NoDaemon),
                    result => result.map_err(broken)?,
                }
                let _ = writer.act(environment());
                Ok(Greeting::Accepted(Connection {
                    reader,
                    writer,
                    client_id: welcome.client_id,
                }))
            }
            Verdict::HandingOver => Ok(Greeting::HandingOver),
            Verdict::HandoverWaiting => {
                on_wait();
                match writer.stream.set_read_timeout(None) {
                    Err(e) if is_closed(&e) => return Ok(Greeting::NoDaemon),
                    result => result.map_err(broken)?,
                }
                continue;
            }
            Verdict::UpdateNeeded => Err(Error::UpdateNeeded(update(
                welcome.protocol,
                app_is_installed(),
            ))),
        };
    }
}

/// macOS says "invalid argument" for a timeout on a socket that the other side has closed
/// (from memory of Apple's source). Linux never does.
fn is_closed(e: &io::Error) -> bool {
    e.kind() == ErrorKind::InvalidInput
}

fn hello(client: ClientKind, app_is_installed: bool) -> Hello {
    Hello {
        protocol: PROTOCOL,
        build: crate::build_number(),
        client,
        // With the app, only its copy of this program may be the daemon: macOS then asks for
        // permissions in the name of the app.
        can_take_over: !app_is_installed,
    }
}

/// A later protocol always has the higher number.
fn update(daemon: u32, app_is_installed: bool) -> Update {
    match (daemon < PROTOCOL, app_is_installed) {
        (false, _) => Update::UseTheNewerOne,
        (true, true) => Update::InstallApp,
        (true, false) => Update::BuildWithScript,
    }
}

/// Whether the menu bar app is there, which has its own daemon. The one place that decides this.
fn app_is_installed() -> bool {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    cfg!(target_os = "macos") && has_app(home.as_deref(), Path::new("/"))
}

/// `macos/fwd-install-app` puts it into the first folder, and people move apps to the second one.
fn has_app(home: Option<&Path>, root: &Path) -> bool {
    let folders = home.into_iter().chain([root]);
    folders
        .map(|folder| folder.join("Applications/Forward Port.app/Contents/Info.plist"))
        .any(|file| file.is_file())
}

fn environment() -> Action {
    let value = |name| std::env::var(name).ok();
    Action::ReportEnvironment {
        path: value("PATH"),
        ssh_auth_sock: value("SSH_AUTH_SOCK"),
    }
}

impl Reader {
    /// The next message, or `None` when the connection is over.
    pub fn read(&mut self) -> Result<Option<DaemonMessage>, ReadError> {
        self.0.read()
    }
}

impl Writer {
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

    pub fn answer(&mut self, prompt_id: PromptId, answer: Answer) -> io::Result<()> {
        self.send(&ClientMessage::Answer { prompt_id, answer })
    }

    fn send(&mut self, message: &ClientMessage) -> io::Result<()> {
        let line = to_line(message).map_err(|_| io::Error::from(ErrorKind::InvalidInput))?;
        self.stream.write_all(&line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_the_app_this_program_takes_over_nothing() {
        let folder = std::env::temp_dir().join(format!("fwd-app-{}", std::process::id()));
        let (home, root) = (folder.join("home"), folder.join("root"));
        let put_app = |folder: &Path| {
            let app = folder.join("Applications/Forward Port.app/Contents");
            std::fs::create_dir_all(&app).unwrap();
            std::fs::write(app.join("Info.plist"), "").unwrap();
        };
        assert!(!has_app(Some(&home), &root));
        assert!(!has_app(None, &root));
        put_app(&home);
        let in_home = (has_app(Some(&home), &root), has_app(None, &root));
        put_app(&root);
        let in_both = has_app(None, &root);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!((in_home, in_both), ((true, false), true));

        assert!(!hello(ClientKind::Tui, true).can_take_over);
        assert!(hello(ClientKind::Tui, false).can_take_over);
        // It carries on with the same protocol, and else says what helps.
        assert_eq!(update(PROTOCOL - 1, true), Update::InstallApp);
        assert_eq!(update(PROTOCOL - 1, false), Update::BuildWithScript);
        for app_is_installed in [true, false] {
            let newer = update(PROTOCOL + 1, app_is_installed);
            assert_eq!(newer, Update::UseTheNewerOne);
        }
    }
}
