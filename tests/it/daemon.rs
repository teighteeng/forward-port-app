//! The daemon as a real process: one instance, the handshake, and clients that misbehave.

use std::fs;
use std::io::{BufReader, ErrorKind, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::Action;
use app::proto::frame::{LineReader, MAX_LINE, to_line};
use app::proto::reply::Error;
use app::proto::{
    ActionId, ClientKind, ClientMessage, ClosingReason, DaemonMessage, Hello, Outcome, PROTOCOL,
    State, Verdict, Welcome,
};

use crate::rig::StateDir;

const SOON: Duration = Duration::from_secs(5);

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + SOON;
    while !done() {
        assert!(Instant::now() < deadline, "not within {SOON:?}: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn status(home: &StateDir) -> Output {
    home.fwd(&["status"]).output().expect("run fwd status")
}

fn assert_works(output: &Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout, "0 hosts connected, 0 tunnels open\n");
}

/// Starts the daemon and returns its process number.
fn start(home: &StateDir) -> u32 {
    assert_works(&status(home));
    let daemons = home.daemons();
    assert_eq!(daemons.len(), 1, "{daemons:?}");
    daemons[0]
}

fn signal(pid: u32, signal: &str) {
    let status = Command::new("kill")
        .args([signal, &pid.to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

fn log(home: &StateDir) -> String {
    fs::read_to_string(home.paths().daemon_log()).unwrap_or_default()
}

/// A client that talks line by line, so it can also do what a real one never does.
struct Raw {
    stream: UnixStream,
    reader: LineReader<BufReader<UnixStream>>,
}

impl Raw {
    fn connect(home: &StateDir) -> Raw {
        Self::over(UnixStream::connect(home.paths().socket()).expect("connect"))
    }

    fn over(stream: UnixStream) -> Raw {
        stream.set_read_timeout(Some(SOON * 2)).unwrap();
        let reader = LineReader::new(BufReader::new(stream.try_clone().unwrap()));
        Raw { stream, reader }
    }

    fn send(&mut self, message: &ClientMessage) {
        self.stream.write_all(&to_line(message).unwrap()).unwrap();
    }

    fn read(&mut self) -> Option<DaemonMessage> {
        self.reader.read().expect("read from the daemon")
    }

    fn hello(&mut self, protocol: u32, build: u64, can_take_over: bool) -> Welcome {
        self.send(&ClientMessage::Hello(Hello {
            protocol,
            build,
            client: ClientKind::Tui,
            can_take_over,
        }));
        match self.read() {
            Some(DaemonMessage::Welcome(welcome)) => welcome,
            other => panic!("not a welcome: {other:?}"),
        }
    }

    /// Accepted, with the first state already read.
    fn join(home: &StateDir) -> Raw {
        let mut raw = Raw::connect(home);
        assert_eq!(raw.hello(PROTOCOL, 0, true).verdict, Verdict::Accepted);
        let state = raw.read();
        assert!(matches!(state, Some(DaemonMessage::State(_))), "{state:?}");
        raw
    }

    fn act(&mut self, id: &str, action: Action) -> Outcome {
        self.send(&ClientMessage::Action {
            id: id.into(),
            action,
        });
        match self.read() {
            Some(DaemonMessage::Reply { id: got, outcome }) if got == id.into() => outcome,
            other => panic!("not the reply to {id}: {other:?}"),
        }
    }

    fn assert_closed(&mut self, reason: ClosingReason) {
        assert_eq!(self.read(), Some(DaemonMessage::Closing { reason }));
        self.assert_end();
    }

    fn assert_end(&mut self) {
        // The system says "reset" when the daemon left something unread.
        match self.reader.read::<DaemonMessage>() {
            Ok(None) => {}
            Err(app::proto::frame::ReadError::Io(e)) if e.kind() == ErrorKind::ConnectionReset => {}
            other => panic!("not the end: {other:?}"),
        }
    }
}

fn environment() -> Action {
    Action::ReportEnvironment {
        path: Some("/usr/bin:/bin".into()),
        ssh_auth_sock: None,
    }
}

fn is_done(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Done { .. })
}

#[test]
fn status_starts_the_daemon_and_the_next_one_uses_it() {
    let home = StateDir::new();
    let pid = start(&home);
    assert_works(&status(&home));
    let output = home.fwd(&["status", "--json"]).output().unwrap();
    let state: State = serde_json::from_slice(&output.stdout).unwrap();
    assert!(state.hosts.is_empty() && state.tunnels.is_empty());
    assert_eq!(home.daemons(), [pid]);
    assert_eq!(log(&home).matches("started").count(), 1);
}

#[test]
fn ten_clients_at_once_start_one_daemon() {
    let home = StateDir::new();
    let clients: Vec<_> = (0..10)
        .map(|_| {
            let mut client = home.fwd(&["status"]);
            client.stdout(Stdio::piped()).stderr(Stdio::piped());
            client.spawn().unwrap()
        })
        .collect();
    for client in clients {
        assert_works(&client.wait_with_output().unwrap());
    }
    wait_until("the slower daemons end", || home.daemons().len() == 1);
    // None of the others ever got as far as this.
    assert_eq!(log(&home).matches("started").count(), 1, "{}", log(&home));
    assert_works(&status(&home));
}

#[test]
fn the_daemon_leaves_the_session_of_its_starter() {
    let home = StateDir::new();
    let pid = start(&home);
    let ps = Command::new("ps")
        .args(["-o", "sid=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let session = String::from_utf8_lossy(&ps.stdout);
    assert_eq!(session.trim(), pid.to_string());
}

#[test]
fn a_killed_daemon_is_replaced() {
    let home = StateDir::new();
    let pid = start(&home);
    signal(pid, "-KILL");
    wait_until("it is gone", || home.daemons().is_empty());
    assert!(home.paths().socket().exists(), "nobody removed the old one");
    assert_ne!(start(&home), pid);
}

#[test]
fn a_daemon_told_to_end_says_so_and_removes_its_socket() {
    let home = StateDir::new();
    let pid = start(&home);
    let mut client = Raw::join(&home);
    signal(pid, "-TERM");
    client.assert_closed(ClosingReason::Stopping);
    wait_until("it is gone", || home.daemons().is_empty());
    assert!(!home.paths().socket().exists());
}

/// Else no client would ever find it again, and none could start a new one.
#[test]
fn a_daemon_without_its_socket_file_makes_room() {
    let home = StateDir::new();
    let pid = start(&home);
    fs::remove_file(home.paths().socket()).unwrap();
    assert_ne!(start(&home), pid);
}

#[test]
fn a_newer_client_takes_over() {
    let home = StateDir::new();
    let old = start(&home);
    let mut other = Raw::join(&home);
    let mut newer = Raw::connect(&home);
    let welcome = newer.hello(PROTOCOL + 1, u64::MAX, true);
    assert_eq!(welcome.verdict, Verdict::HandingOver);
    assert!(!home.paths().socket().exists(), "it could be found again");
    // The next daemon may start at once: it waits for the lock.
    assert_ne!(start_again(&home, old), old);
    newer.assert_end();
    other.assert_closed(ClosingReason::Handover);
}

fn start_again(home: &StateDir, old: u32) -> u32 {
    assert_works(&status(home));
    wait_until("the old daemon ends", || !home.daemons().contains(&old));
    start(home)
}

#[test]
fn who_cannot_take_over_carries_on_or_needs_the_update() {
    let home = StateDir::new();
    let pid = start(&home);
    let ask = |protocol, build, can_take_over| {
        let mut client = Raw::connect(&home);
        let verdict = client.hello(protocol, build, can_take_over).verdict;
        (verdict, client)
    };
    assert_eq!(ask(PROTOCOL, u64::MAX, false).0, Verdict::Accepted);
    for (protocol, build, can_take_over) in
        [(PROTOCOL + 1, u64::MAX, false), (PROTOCOL + 1, 0, true)]
    {
        let (verdict, mut client) = ask(protocol, build, can_take_over);
        assert_eq!(verdict, Verdict::UpdateNeeded);
        client.assert_end();
    }
    assert_eq!(home.daemons(), [pid]);
}

#[test]
fn a_connection_without_a_hello_is_closed_after_5_seconds() {
    let home = StateDir::new();
    start(&home);
    let started = Instant::now();
    let mut silent = Raw::connect(&home);
    // One byte a second: each one alone is in time.
    let slow = Raw::connect(&home);
    let mut writer = slow.stream.try_clone().unwrap();
    thread::spawn(move || {
        for byte in br#"{"type":"hello","protocol""# {
            if writer.write_all(&[*byte]).is_err() {
                return;
            }
            thread::sleep(Duration::from_secs(1));
        }
    });
    let mut slow = slow;
    for client in [&mut silent, &mut slow] {
        client.assert_end();
        let took = started.elapsed();
        assert!(took > Duration::from_millis(4500) && took < Duration::from_secs(8));
    }
}

#[test]
fn a_connection_with_a_hello_may_be_silent() {
    let home = StateDir::new();
    start(&home);
    let mut client = Raw::join(&home);
    thread::sleep(Duration::from_secs(6));
    assert!(is_done(&client.act("a1", environment())));
}

#[test]
fn actions_get_one_reply_each() {
    let home = StateDir::new();
    start(&home);
    let mut client = Raw::join(&home);
    assert!(is_done(&client.act("a1", environment())));
    let outcome = client.act(
        "a2",
        Action::Connect {
            host_id: "h1".into(),
        },
    );
    let Outcome::Failed { error, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(error, Error::NotFound);
}

#[test]
fn bad_lines_end_only_their_own_connection() {
    let home = StateDir::new();
    start(&home);
    let mut good = Raw::join(&home);

    let mut not_json = Raw::connect(&home);
    not_json
        .stream
        .write_all(b"GET / HTTP/1.1\r\n\r\n")
        .unwrap();
    not_json.assert_closed(ClosingReason::BadMessage);

    let mut no_hello = Raw::connect(&home);
    no_hello.send(&ClientMessage::Action {
        id: "a1".into(),
        action: environment(),
    });
    no_hello.assert_closed(ClosingReason::BadMessage);

    let mut twice = Raw::join(&home);
    twice.send(&ClientMessage::Hello(Hello {
        protocol: PROTOCOL,
        build: 0,
        client: ClientKind::Tui,
        can_take_over: true,
    }));
    twice.assert_closed(ClosingReason::BadMessage);

    let mut endless = Raw::join(&home);
    let _ = endless.stream.write_all(&vec![b'a'; MAX_LINE + 1]);
    endless.assert_closed(ClosingReason::LineTooLong);

    assert!(is_done(&good.act("a1", environment())));
}

/// As with Ctrl-Z: it is connected and reads nothing.
#[test]
fn a_paused_client_blocks_nobody_and_misses_no_reply() {
    let home = StateDir::new();
    let pid = start(&home);
    let mut paused = Raw::join(&home);
    let mut sent = 0;
    let mut half_sent = Vec::new();
    paused.stream.set_nonblocking(true).unwrap();
    // Until the daemon stops reading from it: then both directions are full.
    let mut full_since = Instant::now();
    while full_since.elapsed() < Duration::from_secs(1) {
        let line = to_line(&ClientMessage::Action {
            id: ActionId(format!("{sent}-{}", "x".repeat(5000))),
            action: environment(),
        })
        .unwrap();
        let rest = if half_sent.is_empty() {
            line
        } else {
            half_sent
        };
        half_sent = match paused.stream.write(&rest) {
            Ok(bytes) => {
                full_since = Instant::now();
                rest[bytes..].to_vec()
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
                rest
            }
            Err(e) => panic!("{e}"),
        };
        if half_sent.is_empty() {
            sent += 1;
        }
        assert!(sent < 100_000, "the daemon takes everything");
    }
    assert!(sent > 10);

    let started = Instant::now();
    let mut other = Raw::join(&home);
    for n in 0..50 {
        assert!(is_done(&other.act(&format!("a{n}"), environment())));
    }
    assert_works(&status(&home));
    assert!(started.elapsed() < SOON);

    // It goes on, and finds every reply in order.
    paused.stream.set_nonblocking(false).unwrap();
    for n in 0..sent {
        match paused.read() {
            Some(DaemonMessage::Reply { id, .. }) => {
                assert_eq!(id.0.split('-').next(), Some(n.to_string().as_str()));
            }
            other => panic!("{other:?}"),
        }
    }

    // Paused again, it does not hold up the end either.
    signal(pid, "-TERM");
    wait_until("it is gone", || home.daemons().is_empty());
}

/// A daemon of another build, played by the test.
fn fake_daemon(home: &StateDir) -> UnixListener {
    home.paths().make_state_dir().unwrap();
    UnixListener::bind(home.paths().socket()).unwrap()
}

fn answer(listener: &UnixListener, message: DaemonMessage) {
    let mut client = Raw::over(listener.accept().unwrap().0);
    let hello: Option<ClientMessage> = client.reader.read().unwrap();
    assert!(matches!(hello, Some(ClientMessage::Hello(_))));
    client
        .stream
        .write_all(&to_line(&message).unwrap())
        .unwrap();
}

fn welcome(protocol: u32, verdict: Verdict) -> DaemonMessage {
    DaemonMessage::Welcome(Welcome {
        protocol,
        build: 1,
        client_id: "c1".into(),
        verdict,
    })
}

#[test]
fn status_says_who_needs_the_update() {
    for (protocol, text) in [
        (PROTOCOL + 1, "this fwd is older"),
        (PROTOCOL - 1, "the running daemon is older"),
    ] {
        let home = StateDir::new();
        let listener = fake_daemon(&home);
        let client = home.fwd(&["status"]).stderr(Stdio::piped()).spawn();
        answer(&listener, welcome(protocol, Verdict::UpdateNeeded));
        let output = client.unwrap().wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("Update needed: ") && stderr.contains(text));
        assert!(home.daemons().is_empty());
    }
}

#[test]
fn the_client_that_takes_over_starts_the_next_daemon() {
    let home = StateDir::new();
    let listener = fake_daemon(&home);
    let mut client = home.fwd(&["status"]);
    client.stdout(Stdio::piped()).stderr(Stdio::piped());
    let client = client.spawn().unwrap();
    // The order of the real one: the socket is gone before the client hears of it.
    let (stream, _) = listener.accept().unwrap();
    fs::remove_file(home.paths().socket()).unwrap();
    let mut old = Raw::over(stream);
    let _: Option<ClientMessage> = old.reader.read().unwrap();
    let handing_over = to_line(&welcome(PROTOCOL, Verdict::HandingOver)).unwrap();
    old.stream.write_all(&handing_over).unwrap();
    drop((old, listener));
    assert_works(&client.wait_with_output().unwrap());
    assert_eq!(home.daemons().len(), 1);
}

#[test]
fn other_clients_wait_for_the_next_daemon_and_start_none() {
    let home = StateDir::new();
    let listener = fake_daemon(&home);
    let mut client = home.fwd(&["status"]);
    client.stdout(Stdio::piped()).stderr(Stdio::piped());
    let client = client.spawn().unwrap();
    let reason = ClosingReason::Handover;
    answer(&listener, DaemonMessage::Closing { reason });
    fs::remove_file(home.paths().socket()).unwrap();
    drop(listener);
    thread::sleep(Duration::from_secs(1));
    assert!(home.daemons().is_empty());
    // Someone else starts it, and it goes on by itself.
    start(&home);
    assert_works(&client.wait_with_output().unwrap());
    assert_eq!(home.daemons().len(), 1);
}

#[test]
fn a_daemon_that_cannot_start_says_why() {
    use std::os::unix::fs::PermissionsExt;
    let home = StateDir::new();
    let dir = home.paths().state_dir;
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    let output = status(&home);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("others can read it"), "{stderr}");
}

/// In a shell first, because a limit or an open file of the test itself would hit the other
/// tests.
fn from_shell(home: &StateDir, script: &str) -> Command {
    let mut shell = Command::new("/bin/sh");
    let fwd = home.fwd(&[]);
    shell
        .args(["-c", script, "sh"])
        .arg(fwd.get_program())
        .args(fwd.get_args())
        .stdin(Stdio::null());
    shell
}

/// No byte can be written: neither the first line nor the last ones.
#[test]
fn a_log_that_cannot_be_written_does_not_end_the_daemon() {
    for ignore_signal in ["", "trap '' XFSZ;"] {
        let home = StateDir::new();
        let script = format!("{ignore_signal} ulimit -f 0; exec \"$@\" status");
        let output = from_shell(&home, &script).output().unwrap();
        assert_works(&output);
        assert_eq!(log(&home), "");
        let mut client = Raw::join(&home);
        signal(home.daemons()[0], "-TERM");
        client.assert_closed(ClosingReason::Stopping);
        wait_until("it is gone", || home.daemons().is_empty());
        assert!(!home.paths().socket().exists());
    }
}

#[test]
fn a_daemon_that_ends_while_starting_leads_to_its_log() {
    let home = StateDir::new();
    home.paths().make_state_dir().unwrap();
    // It waits for the lock, so it is still starting when it is killed.
    let lock = fs::File::create(home.paths().lock()).unwrap();
    lock.lock().unwrap();
    let client = home.fwd(&["status"]).stderr(Stdio::piped()).spawn();
    wait_until("it starts", || !home.daemons().is_empty());
    signal(home.daemons()[0], "-KILL");
    let output = client.unwrap().wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("signal: 9"), "{stderr}");
    assert!(stderr.contains("daemon.log"), "{stderr}");
}

#[test]
fn the_daemon_lets_go_of_the_files_of_its_caller() {
    let home = StateDir::new();
    let mut script = from_shell(&home, "exec 9>&1 >&2; \"$@\" status");
    script.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut script = script.spawn().unwrap();
    let mut pipe = script.stdout.take().unwrap();
    assert!(script.wait().unwrap().success());
    assert_eq!(home.daemons().len(), 1);
    // The pipe ends when nobody holds its other end any more.
    let reader = thread::spawn(move || std::io::copy(&mut pipe, &mut std::io::sink()));
    wait_until("the pipe ends", || reader.is_finished());
}

/// Takes more than a minute: `cargo test -- --ignored`.
#[test]
#[ignore = "takes more than a minute"]
fn an_idle_daemon_ends_after_a_minute() {
    let home = StateDir::new();
    let pid = start(&home);
    let client = Raw::join(&home);
    thread::sleep(Duration::from_secs(5));
    drop(client);
    let left = Instant::now();
    thread::sleep(Duration::from_secs(55));
    assert_eq!(home.daemons(), [pid]);
    while !home.daemons().is_empty() {
        assert!(left.elapsed() < Duration::from_secs(66));
        thread::sleep(Duration::from_millis(200));
    }
    assert!(left.elapsed() > Duration::from_secs(59));
    assert!(!home.paths().socket().exists());
}

#[test]
fn the_end_of_a_test_ends_its_daemon() {
    let home = StateDir::new();
    let pid = start(&home);
    let dir = home.dir.clone();
    drop(home);
    assert!(!dir.exists());
    let ps = Command::new("ps")
        .args(["-o", "args=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let left = String::from_utf8_lossy(&ps.stdout);
    assert!(!left.contains("fwd-rig"), "{left}");
}
