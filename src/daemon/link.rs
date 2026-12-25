//! The thread behind one connection. It runs the ssh calls of its host one after the other and
//! tells the daemon how each one ended.

use std::collections::BTreeMap;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel};
use std::thread;

use super::Event;
use crate::proto::state::{ConnectFailure, Connection, Refusal, Scan};
use crate::proto::{ForeignText, HostId, TunnelId};
use crate::scan;
use crate::scan::local::is_held;
use crate::ssh::master::{Failure, Master};
use crate::ssh::run::{Output, RunError};
use crate::ssh::way::Way;
use crate::ssh::{changed, environment};

/// Every job gets one answer, unless the connection ends first.
pub enum Job {
    Open { tunnel: TunnelId, spec: Spec },
    Close { tunnel: TunnelId },
}

#[derive(Clone)]
pub struct Spec {
    pub local_port: u16,
    /// As the server sees it, in brackets if it is an IPv6 address.
    pub target: String,
    pub server_port: u16,
}

impl Spec {
    /// Opening and closing need exactly the same text.
    fn argument(&self) -> String {
        let (local, server) = (self.local_port, self.server_port);
        format!("127.0.0.1:{local}:{}:{server}", self.target)
    }
}

pub enum Report {
    Connected {
        response_ms: u32,
    },
    /// Which ssh programs log in. Comes before any of them asks something.
    Way(Way),
    NotConnected {
        failure: Failure,
        /// What the host shows when its key is not the saved one, if ssh said it all.
        changed: Option<Connection>,
    },
    /// The connection ended by itself.
    Dropped,
    Opened(TunnelId),
    Refused {
        tunnel: TunnelId,
        reason: Refusal,
        ssh_text: ForeignText,
        /// The connection had to be closed, see [`Report::Closed`].
        connection_ended: bool,
    },
    Closed {
        tunnel: TunnelId,
        /// ssh did not close the port, so the whole connection is closed, and with it the other
        /// tunnels. The port is closed in any case.
        connection_ended: bool,
    },
    Scanned(Scan),
}

/// Sends reports about one connection. The number tells it from earlier ones of the same host.
#[derive(Clone)]
pub struct Reporter {
    pub events: SyncSender<Event>,
    pub host_id: HostId,
    pub number: u64,
}

impl Reporter {
    pub fn send(&self, report: Report) {
        // Fails only when the daemon ends.
        let _ = self.events.send(Event::Link {
            host_id: self.host_id.clone(),
            number: self.number,
            report,
        });
    }
}

/// Connects, after the `earlier` connections of the host are closed. The thread ends when the
/// returned sender is gone.
pub fn start(
    master: Arc<Master>,
    earlier: Vec<Arc<Master>>,
    reporter: Reporter,
) -> io::Result<Sender<Job>> {
    let (sender, jobs) = channel();
    thread::Builder::new().spawn(move || {
        let work = || work(&master, earlier, &jobs, &reporter);
        if catch_unwind(AssertUnwindSafe(work)).is_err() {
            master.close();
            reporter.send(Report::Dropped);
        }
    })?;
    Ok(sender)
}

fn work(
    master: &Arc<Master>,
    earlier: Vec<Arc<Master>>,
    jobs: &Receiver<Job>,
    reporter: &Reporter,
) {
    for master in &earlier {
        // It has the same socket.
        while !master.is_ended() {
            master.close();
        }
    }
    // The settings are read with the same values as the connection.
    environment::wait();
    let way = master.asks().then(|| master.way());
    let mut options = Vec::new();
    if let Some(way) = &way {
        reporter.send(Report::Way(way.clone()));
        // The user's own limit, where no other ssh has to be waited for.
        if let Some(leg) = way.legs.first().filter(|leg| leg.settings.is_direct()) {
            options.push(format!("ConnectTimeout={}", leg.settings.connect_timeout));
        }
    }
    let on_drop = reporter.clone();
    if let Err(failure) = master.start(&options, move || on_drop.send(Report::Dropped)) {
        let is_changed = matches!(failure, Failure::Failed(ConnectFailure::HostKeyChanged, _));
        let changed = is_changed.then(|| {
            let way = way.unwrap_or_else(|| master.way());
            changed::read(&master.text(), &way)
        });
        let changed = changed.flatten();
        return reporter.send(Report::NotConnected { failure, changed });
    }
    let response_ms = master.response_time().as_millis() as u32;
    reporter.send(Report::Connected { response_ms });

    let mut open = BTreeMap::new();
    for job in jobs {
        let (report, connection_ended) = match job {
            Job::Open { tunnel, spec } => match forward(master, &spec) {
                Ok(()) => {
                    open.insert(tunnel.clone(), spec);
                    (Report::Opened(tunnel), false)
                }
                Err(refused) => {
                    let report = Report::Refused {
                        tunnel,
                        reason: refused.reason,
                        ssh_text: refused.ssh_text,
                        connection_ended: refused.connection_ended,
                    };
                    (report, refused.connection_ended)
                }
            },
            Job::Close { tunnel } => {
                let closed = match open.remove(&tunnel) {
                    Some(spec) => cancel(master, &spec),
                    None => true,
                };
                if !closed {
                    master.close();
                }
                let report = Report::Closed {
                    tunnel,
                    connection_ended: !closed,
                };
                (report, !closed)
            }
        };
        reporter.send(report);
        if connection_ended {
            return;
        }
    }
}

struct Refused {
    reason: Refusal,
    ssh_text: ForeignText,
    connection_ended: bool,
}

fn forward(master: &Master, spec: &Spec) -> Result<(), Refused> {
    let refused = |reason, ssh_text: &str| Refused {
        reason,
        ssh_text: ForeignText::new(ssh_text),
        connection_ended: false,
    };
    // Before, because ssh may get a port that another program has on all addresses.
    if let Some(reason) = scan::local::refusal(spec.local_port) {
        return Err(refused(reason, ""));
    }
    match master.control(&["-O", "forward", "-L", &spec.argument()]) {
        Ok(output) if output.status.success() => Ok(()),
        // And after, because another program can be faster.
        Ok(output) => Err(match scan::local::refusal(spec.local_port) {
            Some(reason) => refused(reason, ""),
            None => refused(Refusal::Other, &text(&output)),
        }),
        Err(RunError::CannotRun(e)) => Err(refused(Refusal::Other, &e.to_string())),
        Err(RunError::TimedOut | RunError::TooMuchOutput) => {
            // It may still open the port later, when nobody knows about it any more.
            master.close();
            Err(Refused {
                connection_ended: true,
                ..refused(Refusal::Other, "")
            })
        }
    }
}

/// Whether the port is closed for certain. ssh can fail here and still exit with 0 (tested), so
/// anything it says counts as a failure, and the port itself is tried too.
fn cancel(master: &Master, spec: &Spec) -> bool {
    match master.control(&["-O", "cancel", "-L", &spec.argument()]) {
        Ok(output) => {
            output.status.success() && text(&output).trim().is_empty() && !is_held(spec.local_port)
        }
        Err(_) => false,
    }
}

fn text(output: &Output) -> String {
    let (stderr, stdout) = (&output.stderr, &output.stdout);
    format!(
        "{}\n{}",
        String::from_utf8_lossy(stderr),
        String::from_utf8_lossy(stdout)
    )
}
