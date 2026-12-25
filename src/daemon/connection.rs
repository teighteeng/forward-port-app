//! One client's side of the socket: threads that turn lines into events for the daemon.

use std::io::{self, BufReader, Read};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde::de::IgnoredAny;

use super::Event;
use super::helper::{Asked, Helper, processes_behind};
use super::outbox::Outbox;
use crate::proto::askpass::AskpassRequest;
use crate::proto::frame::{LineReader, ReadError};
use crate::proto::{ClientId, ClientMessage, ClosingReason, Hello};

/// For the whole `hello`, from the moment the client connects.
const HELLO_LIMIT: Duration = Duration::from_secs(5);

/// The first line says who is there.
#[derive(Deserialize)]
#[serde(untagged)]
enum First {
    Client(ClientMessage),
    Helper(AskpassRequest),
}

/// The thread that takes new connections, for as long as the daemon runs.
pub fn accept(listener: UnixListener, events: SyncSender<Event>) {
    for number in 1..=u64::MAX {
        let started = listener.accept().and_then(|(stream, _)| {
            let events = events.clone();
            thread::Builder::new().spawn(move || serve(stream, number, events))
        });
        if let Err(e) = started {
            super::log(&format!("cannot take a connection: {e}"));
            // Out of files or threads: that does not get better by trying at once.
            thread::sleep(Duration::from_millis(200));
        }
    }
}

type Reader = LineReader<BufReader<TimedStream>>;

/// Reads until the other side leaves or its connection is closed.
fn serve(stream: UnixStream, number: u64, events: SyncSender<Event>) {
    let Ok(write_half) = stream.try_clone() else {
        return;
    };
    let mut reader = LineReader::new(BufReader::new(TimedStream {
        stream,
        deadline: Some(Instant::now() + HELLO_LIMIT),
    }));
    let first = reader.read();
    if reader.get_mut().get_mut().no_deadline().is_err() {
        return;
    }
    let first = match first {
        Ok(Some(First::Helper(request))) => {
            return serve_helper(reader, write_half, number, request, events);
        }
        Ok(None) | Err(ReadError::Io(_)) => return,
        Ok(Some(First::Client(ClientMessage::Hello(hello)))) => Ok(hello),
        Ok(Some(First::Client(_))) | Err(ReadError::BadMessage) => Err(ClosingReason::BadMessage),
        Err(ReadError::TooLong) => Err(ClosingReason::LineTooLong),
    };
    let outbox = Arc::new(Outbox::new());
    let writer = outbox.clone();
    if (thread::Builder::new().spawn(move || writer.write_to(write_half))).is_err() {
        return;
    }
    match first {
        Ok(hello) => serve_client(reader, outbox, number, hello, events),
        Err(reason) => outbox.end(reason),
    }
}

/// The daemon's own thread writes the answer. This one only waits for the end.
fn serve_helper(
    mut reader: Reader,
    stream: UnixStream,
    number: u64,
    request: AskpassRequest,
    events: SyncSender<Event>,
) {
    let AskpassRequest::Askpass { token, text, kind } = request;
    let asked = Asked {
        token,
        text,
        kind,
        processes: processes_behind(&stream),
    };
    let asked = Event::Asked {
        number,
        asked,
        helper: Helper::new(stream),
    };
    if events.send(asked).is_err() {
        return;
    }
    while let Ok(Some(IgnoredAny)) = reader.read() {}
    let _ = events.send(Event::HelperGone { number });
}

fn serve_client(
    mut reader: Reader,
    outbox: Arc<Outbox>,
    number: u64,
    hello: Hello,
    events: SyncSender<Event>,
) {
    let id = ClientId(format!("c{number}"));
    let hello = Event::Hello {
        id: id.clone(),
        hello,
        outbox: outbox.clone(),
    };
    if events.send(hello).is_err() {
        return outbox.close();
    }
    loop {
        outbox.wait_for_room();
        let event = match reader.read() {
            Ok(Some(message)) => Event::Message {
                id: id.clone(),
                message,
            },
            Ok(None) | Err(ReadError::Io(_)) => break,
            Err(ReadError::BadMessage) => {
                outbox.end(ClosingReason::BadMessage);
                break;
            }
            Err(ReadError::TooLong) => {
                outbox.end(ClosingReason::LineTooLong);
                break;
            }
        };
        if events.send(event).is_err() {
            break;
        }
    }
    outbox.close();
    let _ = events.send(Event::Gone { id });
}

/// A timeout on the socket alone starts again with every byte, so a client that sends its
/// `hello` byte by byte could stay for ever.
struct TimedStream {
    stream: UnixStream,
    deadline: Option<Instant>,
}

impl TimedStream {
    fn no_deadline(&mut self) -> io::Result<()> {
        self.deadline = None;
        self.stream.set_read_timeout(None)
    }
}

impl Read for TimedStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(deadline) = self.deadline {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.stream.set_read_timeout(Some(left))?;
        }
        self.stream.read(buf)
    }
}
