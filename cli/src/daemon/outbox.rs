//! What still has to go to one client. The daemon only puts messages in and never waits; a
//! thread per client writes them, so a client that does not read holds up nobody else.

use std::collections::VecDeque;
use std::io::Write;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::proto::frame::{TooLong, to_line};
use crate::proto::{ClosingReason, DaemonMessage, State};

/// With this many unsent lines, no more messages are read from the client.
const MANY: usize = 100;

/// How long the daemon waits at its end for clients to take their last messages, all of them
/// together.
pub const LAST_WORDS: Duration = Duration::from_secs(1);

/// A `state` as it goes on the wire, made once for all clients.
pub type StateLine = Result<Arc<Vec<u8>>, TooLong>;

pub fn state_line(state: &State) -> StateLine {
    to_line(&DaemonMessage::State(state.clone())).map(Arc::new)
}

enum Line {
    State(Arc<Vec<u8>>),
    Other(Vec<u8>),
}

#[derive(PartialEq)]
enum Phase {
    Open,
    /// Takes nothing new; what is in it still goes out.
    Closing,
    /// Everything is written, or the client is gone.
    Done,
}

struct Queue {
    lines: VecDeque<Line>,
    phase: Phase,
}

pub struct Outbox {
    queue: Mutex<Queue>,
    changed: Condvar,
}

impl Outbox {
    pub fn new() -> Self {
        Self {
            queue: Mutex::new(Queue {
                lines: VecDeque::new(),
                phase: Phase::Open,
            }),
            changed: Condvar::new(),
        }
    }

    /// Goes out after everything sent before it.
    pub fn send(&self, message: &DaemonMessage) {
        match to_line(message) {
            Ok(line) => self.push(Line::Other(line)),
            // Only a reply can get here: it repeats the id, which came in a line that was
            // almost too long itself.
            Err(TooLong) => self.end(ClosingReason::LineTooLong),
        }
    }

    /// Takes the place of a state that is still unsent. So the client gets only the newest
    /// one, and a reply still comes after a state that shows its result.
    pub fn send_state(&self, state: &StateLine) {
        match state {
            Ok(line) => self.push(Line::State(line.clone())),
            Err(TooLong) => self.end(ClosingReason::StateTooLong),
        }
    }

    /// Says why, then closes the connection.
    pub fn end(&self, reason: ClosingReason) {
        self.send(&DaemonMessage::Closing { reason });
        self.close();
    }

    /// Closes the connection once everything is written.
    pub fn close(&self) {
        let mut queue = self.lock();
        if queue.phase == Phase::Open {
            queue.phase = Phase::Closing;
            self.changed.notify_all();
        }
    }

    fn push(&self, line: Line) {
        let mut queue = self.lock();
        if queue.phase != Phase::Open {
            return;
        }
        let unsent = match line {
            Line::State(_) => (queue.lines.iter_mut()).find(|l| matches!(l, Line::State(_))),
            Line::Other(_) => None,
        };
        match unsent {
            Some(old) => *old = line,
            None => queue.lines.push_back(line),
        }
        self.changed.notify_all();
    }

    /// Waits until the client has read enough of what it asked for. Only for the thread that
    /// reads from this client.
    pub fn wait_for_room(&self) {
        let full = |queue: &mut Queue| queue.phase != Phase::Done && queue.lines.len() >= MANY;
        drop(self.changed.wait_while(self.lock(), full));
    }

    /// Waits until everything is written, but not past the deadline.
    pub fn wait_done(&self, deadline: Instant) {
        let left = deadline.saturating_duration_since(Instant::now());
        let busy = |queue: &mut Queue| queue.phase != Phase::Done;
        drop(self.changed.wait_timeout_while(self.lock(), left, busy));
    }

    /// The thread that writes to the client. Ends with the connection.
    pub fn write_to(&self, mut stream: UnixStream) {
        while let Some(line) = self.next() {
            let bytes = match &line {
                Line::State(bytes) => bytes.as_slice(),
                Line::Other(bytes) => bytes,
            };
            if stream.write_all(bytes).is_err() {
                break;
            }
        }
        let _ = stream.shutdown(Shutdown::Both);
        let mut queue = self.lock();
        queue.phase = Phase::Done;
        queue.lines.clear();
        self.changed.notify_all();
    }

    fn next(&self) -> Option<Line> {
        let idle = |queue: &mut Queue| queue.phase == Phase::Open && queue.lines.is_empty();
        let waited = self.changed.wait_while(self.lock(), idle);
        let mut queue = waited.unwrap_or_else(PoisonError::into_inner);
        let line = queue.lines.pop_front();
        // There is room again.
        self.changed.notify_all();
        line
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufReader;
    use std::thread;

    use super::*;
    use crate::proto::Outcome;
    use crate::proto::frame::LineReader;
    use crate::proto::state::{Scan, Settings};

    /// About 35 KB, recognized by the scan interval.
    fn state(number: u32) -> StateLine {
        let ports = (1..=400).map(|port| crate::proto::state::ListeningPort {
            port,
            addresses: vec!["127.0.0.1".into()],
            program: Some("a-program-with-a-name".into()),
            usually: None,
            system: false,
            not_reached: false,
        });
        state_line(&State {
            hosts: vec![],
            tunnels: vec![],
            local_scan: Scan::done(0, ports.collect()),
            settings: Settings {
                scan_every_seconds: number,
                auto_reconnect: true,
            },
            warnings: vec![],
            hosts_file_problem: None,
            saved_file_problem: None,
            settings_file_problem: None,
        })
    }

    fn reply(id: &str) -> DaemonMessage {
        DaemonMessage::Reply {
            id: id.into(),
            outcome: Outcome::Done {
                tunnel_id: None,
                host_id: None,
            },
        }
    }

    fn client() -> (Arc<Outbox>, LineReader<BufReader<UnixStream>>) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let outbox = Arc::new(Outbox::new());
        let writer = outbox.clone();
        thread::spawn(move || writer.write_to(ours));
        (outbox, LineReader::new(BufReader::new(theirs)))
    }

    /// Everything until the connection ends: the number of a state, the id of a reply.
    fn read_all(mut reader: LineReader<BufReader<UnixStream>>) -> Vec<String> {
        let mut seen = Vec::new();
        while let Some(message) = reader.read().unwrap() {
            seen.push(match message {
                DaemonMessage::State(state) => state.settings.scan_every_seconds.to_string(),
                DaemonMessage::Reply { id, .. } => id.0,
                DaemonMessage::Closing { reason } => format!("{reason:?}"),
                other => panic!("{other:?}"),
            });
        }
        seen
    }

    #[test]
    fn a_client_that_does_not_read_gets_the_newest_state_and_every_reply() {
        let (outbox, reader) = client();
        let started = Instant::now();
        for number in 1..=300 {
            outbox.send_state(&state(number));
            if number % 100 == 0 {
                outbox.send(&reply(&format!("a{number}")));
            }
        }
        assert!(started.elapsed() < Duration::from_secs(20));
        outbox.end(ClosingReason::Stopping);

        let seen = read_all(reader);
        // Some states were written before the socket was full, then only the last one.
        assert!(seen.len() < 60, "{} messages", seen.len());
        let place = |what: &str| seen.iter().position(|s| s == what).expect(what);
        assert!(place("300") < place("a300"));
        assert!(place("a100") < place("a200") && place("a200") < place("a300"));
        assert_eq!(seen.last().unwrap(), "Stopping");
    }

    #[test]
    fn a_client_that_leaves_ends_its_writer() {
        let (outbox, reader) = client();
        // Far more than fits in the socket, so the writer is stuck in the middle of it.
        (0..50).for_each(|n| outbox.send(&reply(&"a".repeat(100_000 + n))));
        thread::sleep(Duration::from_millis(50));
        drop(reader);
        outbox.wait_done(Instant::now() + Duration::from_secs(5));
        assert!(outbox.lock().phase == Phase::Done);
        outbox.wait_for_room();
    }

    #[test]
    fn a_full_outbox_has_room_again_once_the_client_reads() {
        let (outbox, reader) = client();
        (0..MANY * 2).for_each(|n| outbox.send(&reply(&format!("{n:0>10000}"))));
        assert!(outbox.lock().lines.len() >= MANY);
        let waiting = outbox.clone();
        let waiting = thread::spawn(move || waiting.wait_for_room());
        thread::sleep(Duration::from_millis(100));
        assert!(!waiting.is_finished());
        let reading = thread::spawn(move || read_all(reader).len());
        waiting.join().unwrap();
        outbox.close();
        assert_eq!(reading.join().unwrap(), MANY * 2);
    }

    #[test]
    fn a_state_that_is_too_long_ends_the_connection() {
        let (outbox, reader) = client();
        outbox.send_state(&Err(TooLong));
        assert_eq!(read_all(reader), ["StateTooLong"]);
    }

    #[test]
    fn waiting_for_a_client_that_does_not_read_has_an_end() {
        let (outbox, _reader) = client();
        (0..50).for_each(|n| outbox.send(&reply(&"a".repeat(100_000 + n))));
        outbox.close();
        let started = Instant::now();
        outbox.wait_done(started + Duration::from_millis(200));
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(200) && took < Duration::from_secs(2));
    }
}
