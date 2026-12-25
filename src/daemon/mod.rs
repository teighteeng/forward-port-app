//! List of tunnels, reconnects, start and exit, crash recovery.
//!
//! One thread owns everything and handles one [`Event`] after the other. Other threads read
//! and write the sockets and run ssh, so it never waits for a client or a server.

mod claim;
mod connection;
mod directory;
mod hosts;
mod link;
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
    ActionId, ClientId, ClientKind, ClientMessage, ClosingReason, DaemonMessage, ForeignText,
    Hello, HostId, Outcome, PROTOCOL, State, Verdict, Welcome,
};
use crate::ssh::added::AddedHost;
use crate::ssh::master::Masters;
use claim::Claim;
use directory::{Directory, Found};
use hosts::{Links, Runs, Scans, done, failed};
use outbox::{LAST_WORDS, Outbox};

/// How often the daemon makes sure that clients can still find it.
const CHECK_EVERY: Duration = Duration::from_secs(2);

/// How long the daemon stays with no client and nothing open.
const IDLE_LIMIT: Duration = Duration::from_secs(60);

/// For the connections to end at the end of the daemon, all of them together, before they are
/// killed. A newer client waits 10 seconds for the whole handover.
const CLOSE_LIMIT: Duration = Duration::from_secs(3);

/// Who gets the reply to an action.
type Asker = (ClientId, ActionId);

pub enum Event {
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
    /// Something happened to the connection of a host.
    Link {
        host_id: HostId,
        number: u64,
        report: link::Report,
    },
    LocalScan(Scan),
    /// About the hosts, without a connection.
    Found(Found),
    /// The connections that this action closes are gone.
    Disconnected {
        asker: Asker,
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
            let daemon = Daemon::new(paths, sender.clone());
            thread::spawn(move || connection::accept(listener, sender));
            Ok(Some((claim, daemon, events)))
        });
    match started {
        // In this order: if this thread panics, the daemon closes its connections first.
        Ok(Some((claim, mut daemon, events))) => {
            log(&format!("started, build {}", crate::build_number()));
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

struct Client {
    outbox: Arc<Outbox>,
    kind: ClientKind,
    /// The host on its screen.
    shows: Option<HostId>,
    /// The list of hosts is on it too.
    shows_list: bool,
}

struct Daemon {
    paths: Paths,
    /// For the threads it starts.
    events: SyncSender<Event>,
    state: State,
    /// What the clients have.
    sent: State,
    clients: BTreeMap<ClientId, Client>,
    /// Go out after the state that shows their result.
    replies: Vec<(Asker, Outcome)>,
    directory: Directory,
    links: Links,
    masters: Masters,
    runs: Runs,
    local_scans: Scans,
    /// The last number that a connection or a tunnel got.
    last_number: u64,
    /// Makes the id of a tunnel different from those of earlier daemons.
    tunnel_prefix: String,
}

impl Daemon {
    fn new(paths: &Paths, events: SyncSender<Event>) -> Self {
        let state = State {
            hosts: vec![],
            tunnels: vec![],
            local_scan: Scan::NotScanned,
            settings: Settings {
                scan_every_seconds: 10,
                auto_reconnect: true,
            },
            warnings: vec![],
            hosts_file_problem: None,
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        Self {
            paths: paths.clone(),
            events,
            sent: state.clone(),
            state,
            clients: BTreeMap::new(),
            replies: vec![],
            directory: Directory::default(),
            links: BTreeMap::new(),
            masters: Masters::default(),
            runs: BTreeMap::new(),
            local_scans: Scans::default(),
            last_number: 0,
            tunnel_prefix: format!("t{:x}", now.map_or(0, |time| time.as_secs())),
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
                    self.publish();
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
                self.scan_what_is_due();
                self.look_up_hosts();
                self.publish();
            }
        }
    }

    fn is_idle(&self) -> bool {
        self.clients.is_empty() && self.links.is_empty()
    }

    fn reply(&mut self, asker: Asker, outcome: Outcome) {
        self.replies.push((asker, outcome));
    }

    /// Sends what changed: the state first, then the replies.
    fn publish(&mut self) {
        self.drop_gone_hosts();
        (self.state.tunnels.iter_mut()).for_each(|tunnel| tunnel.update_needs_look());
        if self.state != self.sent {
            let line = outbox::state_line(&self.state);
            for client in self.clients.values() {
                client.outbox.send_state(&line);
            }
            self.sent = self.state.clone();
        }
        for ((client, id), outcome) in std::mem::take(&mut self.replies) {
            if let Some(client) = self.clients.get(&client) {
                client.outbox.send(&DaemonMessage::Reply { id, outcome });
            }
        }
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
                    self.read_hosts();
                    // The others get it here, so that it does not go to this one twice.
                    self.publish();
                    outbox.send_state(&outbox::state_line(&self.state));
                    let client = Client {
                        outbox,
                        kind: hello.client,
                        shows: None,
                        shows_list: false,
                    };
                    self.clients.insert(id, client);
                    self.scan_what_is_due();
                    self.look_up_hosts();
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
                let client = self.clients.get(&id)?;
                match message {
                    ClientMessage::Hello(_) => {
                        client.outbox.end(ClosingReason::BadMessage);
                        self.clients.remove(&id);
                    }
                    ClientMessage::Action {
                        id: action_id,
                        action,
                    } => {
                        self.act(action, (id, action_id));
                    }
                    // No prompt is ever open yet, and an answer to a closed one is ignored.
                    ClientMessage::Answer { .. } => {}
                }
            }
            Event::Gone { id } => {
                self.clients.remove(&id);
                self.look_up_hosts();
            }
            Event::Link {
                host_id,
                number,
                report,
            } => self.on_report(&host_id, number, report),
            Event::LocalScan(scan) => self.scanned_this_machine(scan),
            Event::Found(found) => self.on_found(found),
            Event::Disconnected { asker } => self.reply(asker, done()),
            Event::Signal(signal) => {
                log(&format!("ending on signal {signal}"));
                return Some(ClosingReason::Stopping);
            }
        }
        None
    }

    /// Every action gets one reply, now or when what it started has ended.
    fn act(&mut self, action: Action, asker: Asker) {
        let outcome = match action {
            Action::Connect { host_id } => return self.connect(host_id, asker),
            Action::Disconnect { host_id } => return self.disconnect(vec![host_id], asker),
            Action::Scan { host_id } => return self.scan(host_id, asker),
            Action::Forward {
                host_id,
                server_port,
                local_port,
            } => return self.forward(host_id, server_port, local_port, asker),
            Action::Start { tunnel_id } => return self.start_tunnel(tunnel_id, asker),
            Action::Stop { tunnel_id } => return self.stop_tunnel(tunnel_id, asker),
            Action::StopAll => return self.stop_all(asker),
            Action::ShowHost {
                host_id,
                shows_list,
            } => self.show(host_id, shows_list.unwrap_or(false), &asker.0),
            Action::AddHost {
                name,
                address,
                port,
                user,
                key_file,
                jump_host,
            } => {
                let host = AddedHost {
                    name,
                    address,
                    port,
                    user,
                    key_file,
                    jump_host,
                };
                return self.add_host(host, asker);
            }
            Action::RemoveHost { host_id } => self.remove_host(&host_id),
            Action::HideHost { host_id, hidden } => self.hide_host(&host_id, hidden),
            // The daemon does not use them yet (plan, tasks 7 and 11).
            Action::ReportEnvironment { .. } | Action::CheckConnections { .. } => done(),
            // Not built yet.
            Action::Expose { .. }
            | Action::AllowAnyone { .. }
            | Action::ChangePort { .. }
            | Action::ChangeTunnel { .. }
            | Action::ChangeSettings { .. } => failed(Error::NotPossible, ForeignText::default()),
        };
        self.reply(asker, outcome);
    }

    fn show(&mut self, host_id: Option<HostId>, shows_list: bool, client: &ClientId) -> Outcome {
        let is_known = host_id.as_ref().is_none_or(|id| self.knows(id));
        if let Some(client) = self.clients.get_mut(client) {
            client.shows_list = shows_list;
            if is_known {
                client.shows = host_id;
            }
        }
        self.scan_what_is_due();
        self.look_up_hosts();
        match is_known {
            true => done(),
            false => failed(Error::NotFound, ForeignText::default()),
        }
    }

    /// The one way out. A daemon cannot adopt connections yet (plan, task 10), so the ones
    /// that are open have to be closed here, whatever the reason.
    fn end(&mut self, claim: &Claim, events: &Receiver<Event>, reason: ClosingReason) {
        claim.remove_socket();
        let closed_by = Instant::now() + CLOSE_LIMIT;
        self.masters.begin_close();
        let clients = std::mem::take(&mut self.clients).into_values();
        let mut leaving: Vec<_> = clients.map(|client| client.outbox).collect();
        // Some connected just before the socket was gone.
        leaving.extend(events.try_iter().filter_map(|event| match event {
            Event::Hello { outbox, .. } => Some(outbox),
            _ => None,
        }));
        leaving.iter().for_each(|outbox| outbox.end(reason));
        let deadline = Instant::now() + LAST_WORDS;
        (leaving.iter()).for_each(|outbox| outbox.wait_done(deadline));
        (self.masters).close(closed_by.saturating_duration_since(Instant::now()));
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
