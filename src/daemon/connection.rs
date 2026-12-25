//! One client's side of the socket: threads that turn lines into events for the daemon.

use std::io::{self, BufReader, Read};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::{Duration, Instant};

use super::Event;
use super::outbox::Outbox;
use crate::proto::frame::{LineReader, ReadError};
use crate::proto::{ClientId, ClientMessage, ClosingReason};

/// For the whole `hello`, from the moment the client connects.
const HELLO_LIMIT: Duration = Duration::from_secs(5);

/// The thread that takes new connections, for as long as the daemon runs.
pub fn accept(listener: UnixListener, events: SyncSender<Event>) {
    for number in 1..=u64::MAX {
        let started = listener.accept().and_then(|(stream, _)| {
            let events = events.clone();
            let id = ClientId(format!("c{number}"));
            thread::Builder::new().spawn(move || serve(stream, id, events))
        });
        if let Err(e) = started {
            super::log(&format!("cannot take a connection: {e}"));
            // Out of files or threads: that does not get better by trying at once.
            thread::sleep(Duration::from_millis(200));
        }
    }
}

/// Reads until the client leaves or its connection is closed.
fn serve(stream: UnixStream, id: ClientId, events: SyncSender<Event>) {
    let outbox = Arc::new(Outbox::new());
    let Ok(write_half) = stream.try_clone() else {
        return;
    };
    let writer = outbox.clone();
    if (thread::Builder::new().spawn(move || writer.write_to(write_half))).is_err() {
        return;
    }
    let mut reader = LineReader::new(BufReader::new(TimedStream {
        stream,
        deadline: Some(Instant::now() + HELLO_LIMIT),
    }));

    let hello = match reader.read() {
        Ok(Some(ClientMessage::Hello(hello))) => hello,
        Ok(None) | Err(ReadError::Io(_)) => return outbox.close(),
        Ok(Some(_)) | Err(ReadError::BadMessage) => return outbox.end(ClosingReason::BadMessage),
        Err(ReadError::TooLong) => return outbox.end(ClosingReason::LineTooLong),
    };
    if reader.get_mut().get_mut().no_deadline().is_err() {
        return outbox.close();
    }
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
