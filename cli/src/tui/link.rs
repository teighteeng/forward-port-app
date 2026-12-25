//! The thread that keeps the connection to the daemon, and starts the daemon if it may.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use super::Event;
use super::words::Down;
use crate::client::{self, Reader, Start};
use crate::paths::Paths;
use crate::proto::frame::ReadError;
use crate::proto::{ClientKind, ClosingReason, DaemonMessage};

/// A connection that ends sooner counts as failed, and so many in a row are enough.
const SHORT: Duration = Duration::from_secs(10);
const SHORT_IN_A_ROW: u32 = 3;

/// Until it gives up, which [`Down::is_final`] tells, or nobody listens any more.
pub fn run(paths: &Paths, events: &Sender<Event>) {
    let mut start = Start::IfNeeded;
    let mut short_in_a_row = 0;
    loop {
        let on_wait = || drop(events.send(Event::Down(Down::WaitingToTakeOver)));
        let connection = match client::connect(paths, ClientKind::Tui, start, on_wait) {
            Ok(connection) => connection,
            Err(e) => {
                let _ = events.send(Event::Down(match e {
                    client::Error::UpdateNeeded(update) => Down::UpdateNeeded(update),
                    client::Error::Failed(reason) => Down::Failed(reason),
                }));
                return;
            }
        };
        let since = Instant::now();
        let (writer, client_id) = (connection.writer, connection.client_id);
        if events.send(Event::Connected(writer, client_id)).is_err() {
            return;
        }
        let mut down = read(connection.reader, events);
        start = Start::IfNeeded;
        match down {
            Down::Handover => start = Start::Never,
            Down::Lost if since.elapsed() < SHORT => {
                short_in_a_row += 1;
                if short_in_a_row == SHORT_IN_A_ROW {
                    down = Down::KeepsEnding;
                }
            }
            _ => short_in_a_row = 0,
        }
        let ends = down.is_final();
        if events.send(Event::Down(down)).is_err() || ends {
            return;
        }
    }
}

/// Passes everything on until the connection is over, and says why it is.
fn read(mut reader: Reader, events: &Sender<Event>) -> Down {
    loop {
        match reader.read() {
            Ok(Some(DaemonMessage::Closing { reason })) => {
                return match reason {
                    ClosingReason::Handover => Down::Handover,
                    ClosingReason::Stopping => Down::Ended,
                    ClosingReason::BadMessage | ClosingReason::LineTooLong => Down::Unreadable,
                    ClosingReason::StateTooLong => Down::StateTooLong,
                };
            }
            Ok(Some(message)) => {
                if events.send(Event::Daemon(message)).is_err() {
                    return Down::Ended;
                }
            }
            Ok(None) | Err(ReadError::Io(_)) => return Down::Lost,
            Err(ReadError::BadMessage | ReadError::TooLong) => return Down::Unreadable,
        }
    }
}
