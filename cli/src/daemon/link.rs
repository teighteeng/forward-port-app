//! The thread behind one connection. It runs the ssh calls of its host one after the other and
//! tells the daemon how each one ended.

use std::collections::BTreeMap;
use std::io;
use std::net::IpAddr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel};
use std::thread;
use std::time::{Duration, Instant};

use super::Event;
use super::journal::{Entry, Journal, Phase};
use super::probe::{self, Expose, Forwarded, Here, Why};
use crate::proto::state::{ClosedReason, ConnectFailure, Connection, Refusal, Scan, WhoCanConnect};
use crate::proto::{ForeignText, HostId, Label, TunnelId};
use crate::scan;
use crate::scan::local::is_held;
use crate::ssh::master::{Failure, Master};
use crate::ssh::run::{Output, RunError};
use crate::ssh::way::Way;
use crate::ssh::{changed, environment};

/// How often ssh is asked again when it refuses a forward.
const REFUSED_TRIES: usize = 3;
const REFUSED_PAUSE: Duration = Duration::from_millis(100);

/// Every job gets one answer, unless the connection ends first.
pub enum Job {
    Open { tunnel: TunnelId, spec: Spec },
    Close { tunnel: TunnelId },
}

#[derive(Clone)]
pub enum Spec {
    Forward(Forward),
    Expose(Expose),
}

#[derive(Clone)]
pub struct Forward {
    pub local_port: u16,
    /// Where it leads, as the server sees it. Missing when no scan had the port: then it is
    /// `localhost`.
    pub address: Option<IpAddr>,
    pub server_port: u16,
}

impl Forward {
    /// Opening and closing need exactly the same text.
    fn argument(&self) -> String {
        let target = scan::target(self.address, self.server_port);
        format!("127.0.0.1:{}:{target}", self.local_port)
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
        /// The key is not the saved one, as far as ssh knows. Trying again does not help.
        has_other_key: bool,
        /// The user's config starts a program on the way there.
        has_proxy_command: bool,
    },
    /// The connection ended by itself.
    Dropped,
    Opened(TunnelId),
    /// The probe of an expose is open at this port of the server.
    Probe(u16),
    ProbeClosed,
    /// The port of an expose is open, and nobody knows yet who can connect.
    Unchecked(TunnelId, Arc<Forwarded>),
    /// It stays open.
    Exposed {
        tunnel: TunnelId,
        who: WhoCanConnect,
        here: Here,
        /// See [`probe::Open::ours`].
        ours: Vec<Label>,
        /// Scans that started before this moment say nothing about the port.
        since: Instant,
    },
    /// The port of an expose is closed until the user chooses.
    KeptClosed {
        tunnel: TunnelId,
        reason: ClosedReason,
        here: Here,
        /// See [`Report::Closed`].
        connection_ended: bool,
    },
    Refused {
        tunnel: TunnelId,
        reason: Refusal,
        ssh_text: ForeignText,
        /// The connection had to be closed, see [`Report::Closed`].
        connection_ended: bool,
    },
    /// Nothing opened, because no scan could tell which program has the local port of an expose.
    Blind(TunnelId),
    Closed {
        tunnel: TunnelId,
        /// ssh did not close the port, so the whole connection is closed, and with it the other
        /// tunnels. The port is closed in any case.
        connection_ended: bool,
    },
    Scanned(Scan),
    /// Whether the server answers at all, see [`super::check`].
    Tested {
        number: u64,
        answers: bool,
    },
}

/// Sends reports about one connection. The number tells it from earlier ones of the same host.
#[derive(Clone)]
pub struct Reporter {
    pub events: SyncSender<Event>,
    pub host_id: HostId,
    pub number: u64,
    pub journal: Arc<Journal>,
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

    /// Before ssh is asked. Without this, a port could be open and nobody would know it.
    pub fn opens(&self, entry: Entry) -> Result<(), String> {
        let written = self.journal.opens(self.number, entry);
        written.map_err(cannot_write)
    }

    pub fn probes(&self, argument: Option<&str>) -> Result<(), String> {
        let written = self.journal.probes(&self.host_id, self.number, argument);
        written.map_err(cannot_write)
    }
}

fn cannot_write(e: io::Error) -> String {
    format!("cannot write session.json: {e}")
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

/// Goes on with a connection of an earlier daemon and the ports that it has open. The thread is
/// the same as the one of [`start`].
pub fn adopt(
    master: Arc<Master>,
    open: Vec<(TunnelId, Opened)>,
    reporter: Reporter,
) -> io::Result<Sender<Job>> {
    let (sender, jobs) = channel();
    let on_drop = reporter.clone();
    master.watch_adopted(move || on_drop.send(Report::Dropped))?;
    thread::Builder::new().spawn(move || {
        let open = open.into_iter().collect();
        let work = || serve(&master, open, &jobs, &reporter);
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
    // They have the same socket.
    earlier.iter().for_each(|master| master.make_room());
    // The settings are read with the same values as the connection.
    environment::wait();
    let way = master.way();
    if master.asks() {
        reporter.send(Report::Way(way.clone()));
    }
    let on_drop = reporter.clone();
    if let Err(failure) = master.start(&way, move || on_drop.send(Report::Dropped)) {
        return reporter.send(not_connected(master, way, failure));
    }
    if let Some(pid) = master.pid() {
        (reporter.journal).connected(&reporter.host_id, reporter.number, pid);
    }
    serve(master, BTreeMap::new(), jobs, reporter);
}

/// With what is `open` already.
fn serve(
    master: &Arc<Master>,
    mut open: BTreeMap<TunnelId, Opened>,
    jobs: &Receiver<Job>,
    reporter: &Reporter,
) {
    let response_ms = master.response_time().as_millis() as u32;
    reporter.send(Report::Connected { response_ms });
    for job in jobs {
        let (report, connection_ended) = match job {
            Job::Open {
                tunnel,
                spec: Spec::Forward(spec),
            } => match forward(master, &tunnel, &spec, reporter) {
                Ok(opened) => {
                    open.insert(tunnel.clone(), Opened::Forward(opened));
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
            Job::Open {
                tunnel,
                spec: Spec::Expose(spec),
            } => match probe::open(master, &tunnel, &spec, reporter) {
                Ok(it) => {
                    open.insert(tunnel.clone(), Opened::Expose(it.opened));
                    let report = Report::Exposed {
                        tunnel,
                        who: it.who,
                        here: it.here,
                        ours: it.ours,
                        since: it.since,
                    };
                    (report, false)
                }
                Err(probe::NotOpen {
                    why,
                    connection_ended,
                }) => {
                    let report = match why {
                        Why::Refused(reason, ssh_text) => Report::Refused {
                            tunnel,
                            reason,
                            ssh_text,
                            connection_ended,
                        },
                        Why::Closed(reason, here) => Report::KeptClosed {
                            tunnel,
                            reason,
                            here,
                            connection_ended,
                        },
                        Why::Blind => Report::Blind(tunnel),
                        Why::Stopped => Report::Closed {
                            tunnel,
                            connection_ended,
                        },
                    };
                    (report, connection_ended)
                }
            },
            Job::Close { tunnel } => {
                let closed = match open.remove(&tunnel) {
                    Some(Opened::Forward(opened)) => cancel(master, &opened),
                    Some(Opened::Expose(opened)) => probe::close(master, &opened),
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

/// What the host shows when its key is not the saved one comes from ssh's text, which a server
/// can imitate.
fn not_connected(master: &Master, way: Way, failure: Failure) -> Report {
    let has_proxy_command = (way.legs.iter()).any(|leg| leg.settings.has_proxy_command);
    let has_other_key = matches!(failure, Failure::Failed(ConnectFailure::HostKeyChanged, _));
    let (failure, changed) = match failure {
        Failure::Failed(ConnectFailure::HostKeyChanged, text) => {
            match changed::read(&master.text(), &way, |leg| master.greeting_of(leg)) {
                Ok(changed) => {
                    let failure = Failure::Failed(ConnectFailure::HostKeyChanged, text);
                    (failure, changed)
                }
                Err(changed::NotConfirmed) => (Failure::Failed(ConnectFailure::Other, text), None),
            }
        }
        failure => (failure, None),
    };
    Report::NotConnected {
        failure,
        changed,
        has_other_key,
        has_proxy_command,
    }
}

/// What is needed to close a port again.
pub enum Opened {
    Forward(OpenForward),
    Expose(probe::Opened),
}

struct Refused {
    reason: Refusal,
    ssh_text: ForeignText,
    connection_ended: bool,
}

pub struct OpenForward {
    pub argument: String,
    pub local_port: u16,
}

fn forward(
    master: &Master,
    tunnel: &TunnelId,
    spec: &Forward,
    reporter: &Reporter,
) -> Result<OpenForward, Refused> {
    let refused = |reason, ssh_text: &str| Refused {
        reason,
        ssh_text: ForeignText::new(ssh_text),
        connection_ended: false,
    };
    // Before, because ssh may get a port that another program has on all addresses.
    if let Some(reason) = scan::local::refusal(spec.local_port) {
        return Err(refused(reason, ""));
    }
    let argument = spec.argument();
    let written = reporter.opens(Entry {
        id: tunnel.clone(),
        host_id: reporter.host_id.clone(),
        phase: Phase::Opening,
        was_open: false,
        local_port: spec.local_port,
        server_port: spec.server_port,
        argument: argument.clone(),
        address: spec.address,
        expose: None,
        auto_reconnect: None,
        starting: false,
    });
    written.map_err(|text| refused(Refusal::Other, &text))?;
    let ask = || master.control(&["-O", "forward", "-L", &argument]);
    let mut result = ask();
    // For a moment, ssh can find our own look at the port there: a program that another thread
    // started just then has a copy of that socket until its exec closes it.
    for _ in 0..REFUSED_TRIES {
        if !result.as_ref().is_ok_and(is_refusal) {
            break;
        }
        thread::sleep(REFUSED_PAUSE);
        result = ask();
    }
    match result {
        Ok(output) if output.status.success() => Ok(OpenForward {
            argument,
            local_port: spec.local_port,
        }),
        // And after, because another program can be faster.
        Ok(output) if is_refusal(&output) => Err(match scan::local::refusal(spec.local_port) {
            Some(reason) => refused(reason, ""),
            None => refused(Refusal::Other, &text(&output)),
        }),
        result => {
            // It may have opened the port, or do that later, when nobody knows about it any more.
            master.close();
            Err(Refused {
                connection_ended: true,
                ..refused(Refusal::Other, &why_unknown(result))
            })
        }
    }
}

/// Whether the master has said no to a port, so that nothing opened. After every other end of
/// the command that asked for it, nobody knows: it can be killed when the master has the request
/// already.
pub fn is_refusal(output: &Output) -> bool {
    // The same words in the source of OpenSSH 8.6, 9.0 and 10.2.
    let words = [
        "forwarding request failed: ",
        "Master refused forwarding request: ",
    ];
    let stderr = String::from_utf8_lossy(&output.stderr);
    output.status.code() == Some(255) && words.iter().any(|words| stderr.contains(words))
}

/// What there is to say about a request with an unknown end.
pub fn why_unknown(result: Result<Output, RunError>) -> String {
    match result {
        Ok(output) => text(&output),
        Err(RunError::CannotRun(e)) => e.to_string(),
        Err(RunError::TimedOut | RunError::TooMuchOutput) => String::new(),
    }
}

/// Whether the port is closed for certain. ssh can fail here and still exit with 0 (tested), so
/// anything it says counts as a failure, and the port itself is tried too.
fn cancel(master: &Master, open: &OpenForward) -> bool {
    match master.control(&["-O", "cancel", "-L", &open.argument]) {
        Ok(output) => {
            output.status.success() && text(&output).trim().is_empty() && !is_held(open.local_port)
        }
        Err(_) => false,
    }
}

pub fn text(output: &Output) -> String {
    let (stderr, stdout) = (&output.stderr, &output.stdout);
    format!(
        "{}\n{}",
        String::from_utf8_lossy(stderr),
        String::from_utf8_lossy(stdout)
    )
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    use super::*;

    #[test]
    fn only_the_words_of_the_master_are_a_refusal() {
        let failed = "mux_client_forward: forwarding request failed: Port forwarding failed\r\n\
                      muxclient: master forward request failed\r\n";
        let refused = "Master refused forwarding request: Permission denied\r\n";
        let (no, killed) = (255 << 8, libc::SIGKILL);
        for (status, stderr, expected) in [
            (no, failed, true),
            (no, refused, true),
            (1 << 8, failed, false),
            (killed, failed, false),
            (killed, "", false),
            (no, "", false),
            (
                no,
                "mux_client_forward: read from master failed: Broken pipe",
                false,
            ),
            (no, "Control socket connect(/x): Connection refused", false),
        ] {
            let output = Output {
                status: ExitStatus::from_raw(status),
                stdout: vec![],
                stderr: stderr.into(),
            };
            assert_eq!(is_refusal(&output), expected, "{status} {stderr}");
        }
    }
}
