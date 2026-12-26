//! A client of the daemon, and what the tests around it share.

use std::io::{ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::Action;
use app::proto::frame::{LineReader, to_line};
use app::proto::{
    ClientKind, ClientMessage, ClosingReason, DaemonMessage, Hello, Outcome, PROTOCOL, State,
    Verdict, Welcome,
};

use crate::rig::StateDir;

pub const SOON: Duration = Duration::from_secs(5);

pub fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + SOON;
    while !done() {
        assert!(Instant::now() < deadline, "not within {SOON:?}: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

pub fn signal(pid: u32, signal: &str) {
    let status = Command::new("kill")
        .args([signal, &pid.to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

/// A client that talks line by line, so it can also do what a real one never does.
pub struct Raw {
    pub stream: UnixStream,
    pub reader: LineReader<UnixStream>,
    /// The newest one that [`Raw::join`] or [`Raw::wait_for`] read.
    pub state: Option<State>,
}

impl Raw {
    pub fn connect(home: &StateDir) -> Raw {
        Self::over(UnixStream::connect(home.paths().socket()).expect("connect"))
    }

    pub fn over(stream: UnixStream) -> Raw {
        stream.set_read_timeout(Some(SOON * 2)).unwrap();
        let reader = LineReader::new(stream.try_clone().unwrap());
        Raw {
            stream,
            reader,
            state: None,
        }
    }

    pub fn send(&mut self, message: &ClientMessage) {
        self.stream.write_all(&to_line(message).unwrap()).unwrap();
    }

    pub fn read(&mut self) -> Option<DaemonMessage> {
        let message = self.reader.read();
        message.unwrap_or_else(|e| panic!("{e:?}, after {:?}", self.state))
    }

    pub fn hello(&mut self, protocol: u32, build: u64, can_take_over: bool) -> Welcome {
        self.send(&ClientMessage::Hello(Hello {
            protocol,
            build,
            // Nothing scans this machine for a command, so no state comes by itself.
            client: ClientKind::Command,
            can_take_over,
        }));
        match self.read() {
            Some(DaemonMessage::Welcome(welcome)) => welcome,
            other => panic!("not a welcome: {other:?}"),
        }
    }

    /// Accepted, with the first state already read.
    pub fn join(home: &StateDir) -> Raw {
        Self::join_as(home, ClientKind::Command)
    }

    pub fn join_as(home: &StateDir, client: ClientKind) -> Raw {
        let mut raw = Raw::connect(home);
        raw.send(&ClientMessage::Hello(Hello {
            protocol: PROTOCOL,
            build: 0,
            client,
            can_take_over: true,
        }));
        match raw.read() {
            Some(DaemonMessage::Welcome(welcome)) => {
                assert_eq!(welcome.verdict, Verdict::Accepted);
            }
            other => panic!("not a welcome: {other:?}"),
        }
        match raw.read() {
            Some(DaemonMessage::State(state)) => raw.state = Some(state),
            other => panic!("not a state: {other:?}"),
        }
        raw
    }

    pub fn act(&mut self, id: &str, action: Action) -> Outcome {
        self.start(id, action);
        self.wait_for(id)
    }

    pub fn start(&mut self, id: &str, action: Action) {
        self.send(&ClientMessage::Action {
            id: id.into(),
            action,
        });
    }

    /// Reads on until the reply to this action.
    pub fn wait_for(&mut self, id: &str) -> Outcome {
        loop {
            match self.read() {
                Some(DaemonMessage::State(state)) => self.state = Some(state),
                Some(DaemonMessage::Reply { id: got, outcome }) if got == id.into() => {
                    return outcome;
                }
                other => panic!("not the reply to {id}: {other:?}"),
            }
        }
    }

    /// Reads on until a state is as wanted.
    pub fn wait_for_state(&mut self, wanted: impl Fn(&State) -> bool) -> State {
        // States can come for ever, so the time limit for one read is not enough.
        let deadline = Instant::now() + SOON * 8;
        loop {
            if let Some(state) = self.state.as_ref().filter(|state| wanted(state)) {
                return state.clone();
            }
            assert!(Instant::now() < deadline, "never: {:?}", self.state);
            match self.read() {
                Some(DaemonMessage::State(state)) => self.state = Some(state),
                other => panic!("not a state: {other:?}"),
            }
        }
    }

    pub fn assert_closed(&mut self, reason: ClosingReason) {
        assert_eq!(self.read(), Some(DaemonMessage::Closing { reason }));
        self.assert_end();
    }

    /// The same after some states.
    #[cfg(target_os = "linux")]
    pub fn wait_closed(&mut self, reason: ClosingReason) {
        loop {
            match self.read() {
                Some(DaemonMessage::State(_)) => {}
                Some(DaemonMessage::Closing { reason: got }) if got == reason => break,
                other => panic!("not the end: {other:?}"),
            }
        }
        self.assert_end();
    }

    pub fn assert_end(&mut self) {
        // The system says "reset" when the daemon left something unread.
        match self.reader.read::<DaemonMessage>() {
            Ok(None) => {}
            Err(app::proto::frame::ReadError::Io(e)) if e.kind() == ErrorKind::ConnectionReset => {}
            other => panic!("not the end: {other:?}"),
        }
    }
}

pub fn environment() -> Action {
    Action::ReportEnvironment {
        path: Some("/usr/bin:/bin".into()),
        ssh_auth_sock: None,
    }
}

pub fn is_done(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Done { .. })
}
