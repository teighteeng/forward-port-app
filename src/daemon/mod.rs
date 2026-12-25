//! List of tunnels, reconnects, start and exit, crash recovery.
//!
//! One thread owns everything and handles one [`Event`] after the other. Other threads read
//! and write the sockets, so it never waits for a client.

mod claim;
mod connection;
mod outbox;

use std::collections::BTreeMap;
use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM, SIGXFSZ};
use signal_hook::iterator::Signals;

use crate::NAME;
use crate::paths::Paths;
use crate::proto::action::Action;
use crate::proto::reply::Error;
use crate::proto::state::{Scan, Settings};
use crate::proto::{
    ClientId, ClientMessage, ClosingReason, DaemonMessage, ForeignText, Hello, Outcome, PROTOCOL,
    State, Verdict, Welcome,
};
use claim::Claim;
use outbox::{LAST_WORDS, Outbox};

/// How often the daemon makes sure that clients can still find it.
const CHECK_EVERY: Duration = Duration::from_secs(2);

/// How long the daemon stays with no client and nothing open.
const IDLE_LIMIT: Duration = Duration::from_secs(60);

enum Event {
    Hello {
        id: ClientId,
        hello: Hello,
        outbox: Arc<Outbox>,
    },
    Message {
        id: ClientId,
        message: ClientMessage,
    },
    Gone {
        id: ClientId,
    },
    /// The system or the user ends the daemon.
    Signal(i32),
}

/// `fwd daemon`. Ends when it is told to, or at once when another daemon already runs.
pub fn run(paths: &Paths) -> ExitCode {
    claim::close_inherited_files();
    claim::leave_terminal();
    let started = paths
        .make_state_dir()
        .and_then(|()| Claim::take(paths))
        .and_then(|claimed| {
            let Some((claim, listener)) = claimed else {
                return Ok(None);
            };
            // A bounded channel, so that clients cannot fill the memory with messages.
            let (sender, events) = sync_channel(64);
            watch_signals(sender.clone())?;
            claim::log_to_file(paths)?;
            thread::spawn(move || connection::accept(listener, sender));
            Ok(Some((claim, events)))
        });
    match started {
        Ok(Some((claim, events))) => {
            log(&format!("started, build {}", crate::build_number()));
            let mut daemon = Daemon::new();
            let reason = daemon.handle_events(&claim, &events);
            daemon.end(&claim, &events, reason);
            ExitCode::SUCCESS
        }
        Ok(None) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{NAME}: {message}");
            ExitCode::FAILURE
        }
    }
}

fn watch_signals(events: SyncSender<Event>) -> Result<(), String> {
    let mut signals = Signals::new([SIGTERM, SIGINT, SIGHUP])
        .map_err(|e| format!("cannot catch signals: {e}"))?;
    // Writing past a file size limit then fails instead of ending the daemon.
    signal_hook::flag::register(SIGXFSZ, Arc::new(AtomicBool::new(false)))
        .map_err(|e| format!("cannot catch signals: {e}"))?;
    thread::spawn(move || {
        for signal in signals.forever() {
            let _ = events.send(Event::Signal(signal));
        }
    });
    Ok(())
}

/// To `log/daemon.log`. Never what a client sent: it can hold a typed answer. A log that cannot
/// be written, for example on a full disk, is no reason to end.
fn log(text: &str) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let line = format!("{} {text}\n", now.map_or(0, |time| time.as_secs()));
    let _ = std::io::stderr().write_all(line.as_bytes());
}

/// The rules of the update: see "Update" in the plan, section 2.
fn verdict(protocol: u32, build: u64, hello: &Hello) -> Verdict {
    if hello.can_take_over && hello.build > build {
        Verdict::HandingOver
    } else if hello.protocol == protocol {
        Verdict::Accepted
    } else {
        Verdict::UpdateNeeded
    }
}

struct Daemon {
    state: State,
    clients: BTreeMap<ClientId, Arc<Outbox>>,
}

impl Daemon {
    fn new() -> Self {
        Self {
            state: State {
                hosts: vec![],
                tunnels: vec![],
                local_scan: Scan::NotScanned,
                settings: Settings {
                    scan_every_seconds: 10,
                    auto_reconnect: true,
                },
                warnings: vec![],
            },
            clients: BTreeMap::new(),
        }
    }

    /// Until there is a reason to end.
    fn handle_events(&mut self, claim: &Claim, events: &Receiver<Event>) -> ClosingReason {
        let mut checked = Instant::now();
        let mut in_use = Instant::now();
        loop {
            match events.recv_timeout(CHECK_EVERY) {
                Ok(event) => {
                    if let Some(reason) = self.handle(claim, event) {
                        return reason;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return ClosingReason::Stopping,
            }
            if !self.is_idle() {
                in_use = Instant::now();
            } else if in_use.elapsed() >= IDLE_LIMIT {
                log("no client and nothing open");
                return ClosingReason::Stopping;
            }
            if checked.elapsed() >= CHECK_EVERY {
                checked = Instant::now();
                if !claim.holds() {
                    log("the socket or the lock file is gone, so a new daemon has to start");
                    return ClosingReason::Stopping;
                }
            }
        }
    }

    fn is_idle(&self) -> bool {
        self.clients.is_empty()
    }

    fn handle(&mut self, claim: &Claim, event: Event) -> Option<ClosingReason> {
        match event {
            Event::Hello { id, hello, outbox } => {
                let build = crate::build_number();
                let verdict = verdict(PROTOCOL, build, &hello);
                if verdict == Verdict::HandingOver {
                    // First, so that the client cannot find this daemon again.
                    claim.remove_socket();
                }
                outbox.send(&DaemonMessage::Welcome(Welcome {
                    protocol: PROTOCOL,
                    build,
                    client_id: id.clone(),
                    verdict,
                }));
                if verdict == Verdict::Accepted {
                    outbox.send_state(&outbox::state_line(&self.state));
                    self.clients.insert(id, outbox);
                    return None;
                }
                outbox.close();
                if verdict == Verdict::HandingOver {
                    log(&format!("handing over to build {}", hello.build));
                    outbox.wait_done(Instant::now() + LAST_WORDS);
                    return Some(ClosingReason::Handover);
                }
            }
            Event::Message { id, message } => {
                // A client that was not accepted, or that is being closed.
                let outbox = self.clients.get(&id)?.clone();
                match message {
                    ClientMessage::Hello(_) => {
                        self.clients.remove(&id);
                        outbox.end(ClosingReason::BadMessage);
                    }
                    ClientMessage::Action { id, action } => {
                        let outcome = self.act(action);
                        outbox.send(&DaemonMessage::Reply { id, outcome });
                    }
                    // No prompt is ever open yet, and an answer to a closed one is ignored.
                    ClientMessage::Answer { .. } => {}
                }
            }
            Event::Gone { id } => {
                self.clients.remove(&id);
            }
            Event::Signal(signal) => {
                log(&format!("ending on signal {signal}"));
                return Some(ClosingReason::Stopping);
            }
        }
        None
    }

    /// There are no hosts and tunnels yet, so an action can only find nothing to do.
    fn act(&mut self, action: Action) -> Outcome {
        let error = match action {
            Action::ShowHost { host_id: None }
            | Action::StopAll
            | Action::CheckConnections { .. }
            | Action::ReportEnvironment { .. } => {
                return Outcome::Done {
                    tunnel_id: None,
                    host_id: None,
                };
            }
            Action::Connect { .. }
            | Action::Disconnect { .. }
            | Action::ShowHost { host_id: Some(_) }
            | Action::Scan { host_id: Some(_) }
            | Action::Forward { .. }
            | Action::Expose { .. }
            | Action::Start { .. }
            | Action::Stop { .. }
            | Action::AllowAnyone { .. }
            | Action::ChangePort { .. }
            | Action::ChangeTunnel { .. }
            | Action::RemoveHost { .. }
            | Action::HideHost { .. } => Error::NotFound,
            // Not built yet.
            Action::Scan { host_id: None }
            | Action::AddHost { .. }
            | Action::ChangeSettings { .. } => Error::NotPossible,
        };
        Outcome::Failed {
            error,
            ssh_text: ForeignText::default(),
        }
    }

    /// The one way out. A daemon cannot adopt connections yet (plan, task 10), so the ones
    /// that are open have to be closed here, whatever the reason.
    fn end(&mut self, claim: &Claim, events: &Receiver<Event>, reason: ClosingReason) {
        claim.remove_socket();
        let mut leaving: Vec<_> = std::mem::take(&mut self.clients).into_values().collect();
        // Some connected just before the socket was gone.
        leaving.extend(events.try_iter().filter_map(|event| match event {
            Event::Hello { outbox, .. } => Some(outbox),
            _ => None,
        }));
        leaving.iter().for_each(|outbox| outbox.end(reason));
        let deadline = Instant::now() + LAST_WORDS;
        (leaving.iter()).for_each(|outbox| outbox.wait_done(deadline));
        log("ended");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::ClientKind;

    #[test]
    fn verdicts_follow_the_update_rules() {
        let ask = |protocol, build, can_take_over| {
            let hello = Hello {
                protocol,
                build,
                client: ClientKind::Tui,
                can_take_over,
            };
            verdict(5, 100, &hello)
        };
        // The same build, or an older one with the same protocol.
        assert_eq!(ask(5, 100, true), Verdict::Accepted);
        assert_eq!(ask(5, 99, true), Verdict::Accepted);
        // A plain `cargo build` never replaces a daemon.
        assert_eq!(ask(5, 0, true), Verdict::Accepted);
        assert_eq!(ask(6, 0, true), Verdict::UpdateNeeded);
        // Newer, with the same protocol or another one.
        assert_eq!(ask(5, 101, true), Verdict::HandingOver);
        assert_eq!(ask(6, 101, true), Verdict::HandingOver);
        // The terminal build on a Mac with the app.
        assert_eq!(ask(5, 101, false), Verdict::Accepted);
        assert_eq!(ask(6, 101, false), Verdict::UpdateNeeded);
        // Older, with another protocol.
        assert_eq!(ask(4, 99, true), Verdict::UpdateNeeded);
    }
}
