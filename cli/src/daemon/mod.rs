//! List of tunnels, reconnects, start and exit, crash recovery.
//!
//! `fwd daemon` itself is only the [`parent`] of the process with all this in it, the worker.
//!
//! One thread owns everything and handles one [`Event`] after the other. Other threads read
//! and write the sockets and run ssh, so it never waits for a client or a server.

mod check;
mod claim;
mod connection;
mod directory;
mod expose;
mod handover;
mod helper;
mod hosts;
mod idle;
mod journal;
mod link;
mod login;
mod outbox;
pub mod parent;
mod probe;
mod reconnect;
mod recovery;
mod saved;
mod store;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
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
use crate::proto::action::{Action, CheckCause};
use crate::proto::reply::{Error, closed_until_a_crash};
use crate::proto::state::{DropCause, FileProblem, LoginShellProblem, Scan, TunnelStatus, Warning};
use crate::proto::{
    ActionId, ClientId, ClientKind, ClientMessage, ClosingReason, DaemonMessage, ForeignText,
    Hello, HostId, Outcome, PROTOCOL, Prompt, State, Verdict, Welcome,
};
use crate::ssh::added::AddedHost;
use crate::ssh::environment::{self, Values};
use crate::ssh::master::Masters;
use check::Clocks;
use claim::Claim;
use directory::{Directory, Found};
use handover::Handover;
use helper::{Asked, Helper};
use hosts::{Links, Runs, Scans, done, failed};
use journal::Journal;
use outbox::{LAST_WORDS, Outbox};
use reconnect::Retry;
use saved::Saved;

/// How often the daemon makes sure that clients can still find it.
const CHECK_EVERY: Duration = Duration::from_secs(2);

/// For the connections to end at the end of the daemon, all of them together, before they are
/// killed. A newer client waits 10 seconds for the whole handover.
const CLOSE_LIMIT: Duration = Duration::from_secs(3);

/// Why the daemon ends, and what happens to what is open.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    /// Nothing stays open, and nothing opens again by itself.
    Stopping,
    /// The next daemon goes on with what is connected. A newer client starts it.
    Handover,
    /// The same, but this one has started the next one. If that one fails, nobody would see what
    /// is open, so the clients hear of no handover and start one too. Two at once are safe.
    WithoutParent,
}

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
    /// ssh asks something, through a helper with this number.
    Asked {
        number: u64,
        asked: Asked,
        helper: Helper,
    },
    HelperGone {
        number: u64,
    },
    /// The login shell has been asked for its values.
    Environment {
        problem: Option<LoginShellProblem>,
        changed: bool,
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
    /// Every ssh of an earlier daemon has ended for certain, after it was unclear for a while.
    LeftoversGone,
    /// The connections that this action closes are gone.
    Disconnected {
        asker: Asker,
        /// Nothing may be left at all.
        all: bool,
    },
    /// The system or the user ends the daemon.
    Signal(i32),
    /// Nobody would start the daemon again after a crash.
    ParentGone,
}

/// `fwd worker`, which only the [`parent`] starts. Ends when it is told to, or at once when another
/// daemon already runs.
pub fn run(paths: &Paths) -> ExitCode {
    claim::close_inherited_files();
    claim::leave_terminal();
    crate::wipe::forbid_core_files();
    let program = crate::program().map_err(|e| format!("cannot find this program: {e}"));
    let started = paths
        .make_state_dir()
        .and_then(|()| Ok((Claim::take(paths)?, program?)))
        .and_then(|(claimed, program)| {
            let Some((claim, listener)) = claimed else {
                return Ok(None);
            };
            // A bounded channel, so that clients cannot fill the memory with messages.
            let (sender, events) = sync_channel(64);
            watch_signals(sender.clone())?;
            parent::watch(sender.clone()).map_err(|e| format!("cannot watch the parent: {e}"))?;
            claim::log_to_file(paths)?;
            paths.delete_unfinished_files();
            let found = journal::read(paths);
            let daemon = Daemon::new(paths, program, sender.clone(), Journal::new(paths));
            thread::spawn(move || connection::accept(listener, sender));
            Ok(Some((claim, daemon, events, found)))
        });
    match started {
        // In this order: if this thread panics, the daemon closes its connections first.
        Ok(Some((claim, mut daemon, events, found))) => {
            log(&format!("started, build {}", crate::build_number()));
            daemon.look_up_environment();
            daemon.recover(found);
            daemon.publish();
            let end = daemon.handle_events(&claim, &events);
            daemon.end(&claim, &events, end);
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
    survive_file_limits().map_err(|e| format!("cannot catch signals: {e}"))?;
    thread::spawn(move || {
        for signal in signals.forever() {
            let _ = events.send(Event::Signal(signal));
        }
    });
    Ok(())
}

/// Writing past a file size limit then fails instead of ending the process.
fn survive_file_limits() -> std::io::Result<()> {
    signal_hook::flag::register(SIGXFSZ, Arc::new(AtomicBool::new(false))).map(drop)
}

/// To `log/daemon.log`. Never what a client sent: it can hold a typed answer. A log that cannot
/// be written, for example on a full disk, is no reason to end.
fn log(text: &str) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let line = format!("{} {text}\n", now.map_or(0, |time| time.as_secs()));
    let _ = std::io::stderr().write_all(line.as_bytes());
}

/// Seconds from a file in the state folder, so that a test does not have to wait for minutes or
/// put a machine to sleep. Not in the program that people use.
fn set_by_a_test(paths: &Paths, name: &str) -> Option<Duration> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let text = std::fs::read_to_string(paths.state_dir.join(format!("test-{name}"))).ok()?;
    text.trim().parse().ok().map(Duration::from_secs)
}

/// Which start of the system this is. A test cannot start it again, so it can say something else.
fn this_boot(paths: &Paths) -> Option<String> {
    let made_up = std::fs::read_to_string(paths.state_dir.join("test-boot"));
    match made_up {
        Ok(text) if cfg!(debug_assertions) => Some(text).filter(|text| !text.is_empty()),
        _ => journal::this_boot(),
    }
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
    /// What it has reported.
    environment: Values,
}

struct Daemon {
    paths: Paths,
    /// This program, to start the helper from.
    program: PathBuf,
    /// For the threads it starts.
    events: SyncSender<Event>,
    state: State,
    /// What the clients have.
    sent: State,
    clients: BTreeMap<ClientId, Client>,
    /// Go out after the state that shows their result.
    replies: Vec<(Asker, Outcome)>,
    /// Go out after the replies.
    prompts: Vec<(ClientId, Prompt)>,
    directory: Directory,
    /// Before the links, so that a panic ends every ssh before the helpers with its questions.
    masters: Masters,
    links: Links,
    runs: Runs,
    /// Of the hosts whose connection has dropped.
    retries: BTreeMap<HostId, Retry>,
    /// Hosts that are only tried again after a wake, on another network, or by the user.
    given_up: BTreeSet<HostId>,
    /// The last time that the machine woke up or got another network.
    last_check: Option<(Instant, DropCause)>,
    /// Since when an ssh of an earlier daemon may still be there.
    leftovers_since: Option<Instant>,
    /// Nobody ends them yet, for want of a thread. The connections that are not among them.
    kept_by_leftovers: Option<Vec<u32>>,
    handover: Handover,
    /// Have stopped something, and get no "done" for it while the journal says that it is open.
    stops: BTreeSet<Asker>,
    /// Have stopped everything, and hear about it when that ssh is gone too.
    stops_all: Vec<(Instant, Asker)>,
    journal: Arc<Journal>,
    saved: Saved,
    local_scans: Scans,
    /// The last number that a connection or a tunnel got.
    last_number: u64,
    /// Makes the id of a tunnel different from those of earlier daemons.
    tunnel_prefix: String,
}

impl Daemon {
    fn new(paths: &Paths, program: PathBuf, events: SyncSender<Event>, journal: Journal) -> Self {
        let (saved, settings) = Saved::open(paths);
        let is_damaged = |problem: &FileProblem| *problem == FileProblem::Damaged;
        let state = State {
            hosts: vec![],
            tunnels: vec![],
            local_scan: Scan::NotScanned,
            settings,
            warnings: match saved.problem() {
                Some(FileProblem::NeedsNewerBuild) => vec![Warning::SavedTunnelsNeedNewerBuild],
                _ => vec![],
            },
            hosts_file_problem: None,
            saved_file_problem: saved.problem().filter(is_damaged),
            settings_file_problem: saved.settings_problem(),
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        Self {
            paths: paths.clone(),
            program,
            events,
            sent: state.clone(),
            state,
            clients: BTreeMap::new(),
            replies: vec![],
            prompts: vec![],
            directory: Directory::default(),
            masters: Masters::default(),
            links: BTreeMap::new(),
            runs: BTreeMap::new(),
            retries: BTreeMap::new(),
            given_up: BTreeSet::new(),
            last_check: None,
            leftovers_since: None,
            kept_by_leftovers: None,
            handover: Handover::default(),
            stops: BTreeSet::new(),
            stops_all: vec![],
            journal: Arc::new(journal),
            saved,
            local_scans: Scans::default(),
            last_number: 0,
            tunnel_prefix: format!("t{:x}", now.map_or(0, |time| time.as_millis())),
        }
    }

    /// Until there is a reason to end.
    fn handle_events(&mut self, claim: &Claim, events: &Receiver<Event>) -> End {
        let mut checked = Instant::now();
        let mut in_use = Instant::now();
        let mut clocks = Clocks::new(self.clock());
        loop {
            if let Some(end) = self.hand_over(claim) {
                return end;
            }
            if !self.is_handing_over() {
                self.try_again();
            }
            self.test_again();
            self.publish();
            match events.recv_timeout(self.wait_time()) {
                Ok(event) => {
                    if let Some(end) = self.handle(event) {
                        return end;
                    }
                    self.publish();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return End::Stopping,
            }
            if self.may_end(&mut in_use) {
                log("no client and nothing open");
                return End::Stopping;
            }
            if checked.elapsed() >= CHECK_EVERY {
                checked = Instant::now();
                if !claim.holds() {
                    log("the socket or the lock file is gone, so a new daemon has to start");
                    return End::Stopping;
                }
                if clocks.have_jumped(self.clock()) {
                    self.check_connections(DropCause::WokeUp);
                }
                self.end_late_logins();
                self.end_idle_links();
                self.end_late_stops();
                self.end_leftovers();
                self.scan_what_is_due();
                self.look_up_hosts();
                self.publish();
            }
        }
    }

    /// Until something is due, if no event comes before that.
    fn wait_time(&self) -> Duration {
        let now = Instant::now();
        let due = (self.next_try_due().into_iter())
            .chain(self.next_test_due())
            .chain(self.drain_ends());
        let due = due.min();
        let left = due.map_or(CHECK_EVERY, |due| due.saturating_duration_since(now));
        left.min(CHECK_EVERY)
    }

    fn clock(&self) -> SystemTime {
        SystemTime::now() + set_by_a_test(&self.paths, "clock-ahead").unwrap_or_default()
    }

    fn reply(&mut self, asker: Asker, outcome: Outcome) {
        self.replies.push((asker, outcome));
    }

    /// Sends what changed: the state first, then the replies.
    fn publish(&mut self) {
        self.write_journal();
        self.update_saved();
        self.update_file_problems();
        self.drop_gone_hosts();
        for tunnel in &mut self.state.tunnels {
            tunnel.update_needs_look();
            let is_connected = |link: &hosts::Link| link.is_connected();
            let waits = self
                .runs
                .get(&tunnel.id)
                .is_some_and(hosts::Run::waits_for_a_scan)
                && self.links.get(&tunnel.host_id).is_some_and(is_connected);
            tunnel.needs_look |= waits && tunnel.status == TunnelStatus::Reconnecting;
        }
        if self.state != self.sent {
            let line = outbox::state_line(&self.state);
            for client in self.clients.values() {
                client.outbox.send_state(&line);
            }
            self.sent = self.state.clone();
        }
        for (asker, mut outcome) in std::mem::take(&mut self.replies) {
            let is_stop = self.stops.remove(&asker);
            if is_stop && self.journal.is_misleading() && matches!(outcome, Outcome::Done { .. }) {
                outcome = failed(Error::Other, closed_until_a_crash());
            }
            let (client, id) = asker;
            if let Some(client) = self.clients.get(&client) {
                client.outbox.send(&DaemonMessage::Reply { id, outcome });
            }
        }
        for (client, prompt) in std::mem::take(&mut self.prompts) {
            if let Some(client) = self.clients.get(&client) {
                client.outbox.send(&DaemonMessage::Prompt(prompt));
            }
        }
    }

    fn handle(&mut self, event: Event) -> Option<End> {
        match event {
            Event::Hello { id, hello, outbox } => {
                let build = crate::build_number();
                let verdict = verdict(PROTOCOL, build, &hello);
                if verdict == Verdict::HandingOver {
                    // It gets its welcome when nothing is in the way.
                    self.wants_to_take_over(id, &hello, outbox);
                    return None;
                }
                outbox.send(&DaemonMessage::Welcome(Welcome {
                    protocol: PROTOCOL,
                    build,
                    client_id: id.clone(),
                    verdict,
                }));
                if verdict != Verdict::Accepted {
                    outbox.close();
                    return None;
                }
                self.read_hosts();
                // The others get it here, so that it does not go to this one twice.
                self.publish();
                outbox.send_state(&outbox::state_line(&self.state));
                let client = Client {
                    outbox,
                    kind: hello.client,
                    shows: None,
                    shows_list: false,
                    environment: Values::default(),
                };
                self.clients.insert(id, client);
                self.scan_what_is_due();
                self.look_up_hosts();
            }
            Event::Message { id, message } => {
                // A client that was not accepted, or that is being closed.
                let client = self.clients.get(&id)?;
                match message {
                    ClientMessage::Hello(_) => {
                        client.outbox.end(ClosingReason::BadMessage);
                        self.clients.remove(&id);
                        self.cancel_logins_of(&id);
                    }
                    ClientMessage::Action {
                        id: action_id,
                        action,
                    } => {
                        self.act(action, (id, action_id));
                    }
                    ClientMessage::Answer { prompt_id, answer } => {
                        self.on_answer(&id, &prompt_id, answer);
                    }
                }
            }
            Event::Gone { id } => {
                self.no_takeover(&id);
                self.clients.remove(&id);
                self.stops.retain(|(client, _)| *client != id);
                self.cancel_logins_of(&id);
                self.look_up_hosts();
            }
            Event::Asked {
                number,
                asked,
                helper,
            } => self.on_asked(number, asked, helper),
            Event::HelperGone { number } => self.on_helper_gone(number),
            Event::Environment { problem, changed } => self.on_environment(problem, changed),
            Event::Link {
                host_id,
                number,
                report,
            } => self.on_report(&host_id, number, report),
            Event::LocalScan(scan) => self.scanned_this_machine(scan),
            Event::Found(found) => self.on_found(found),
            Event::LeftoversGone => self.leftovers_are_gone(),
            Event::Disconnected { asker, all } => self.disconnected(asker, all),
            Event::Signal(signal) => {
                log(&format!("ending on signal {signal}"));
                return Some(End::Stopping);
            }
            Event::ParentGone => self.parent_is_gone(),
        }
        None
    }

    /// Every action gets one reply, now or when what it started has ended.
    fn act(&mut self, action: Action, asker: Asker) {
        let Some((action, asker)) = self.hold(action, asker) else {
            return;
        };
        self.drop_held(&action);
        if let Action::Stop { .. } | Action::Disconnect { .. } | Action::StopAll = action {
            self.stops.insert(asker.clone());
        }
        let outcome = match action {
            Action::Connect { host_id } => return self.connect(host_id, asker),
            Action::Disconnect { host_id } => return self.disconnect(host_id, asker),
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
            Action::ReportEnvironment {
                path,
                ssh_auth_sock,
            } => {
                let is_there = |text: &String| !text.is_empty();
                let values = Values {
                    path: path.filter(is_there),
                    ssh_auth_sock: ssh_auth_sock.filter(is_there),
                };
                environment::use_client(values.clone(), false);
                if let Some(client) = self.clients.get_mut(&asker.0) {
                    client.environment = values;
                }
                done()
            }
            Action::CheckConnections { cause } => {
                self.check_connections(match cause {
                    CheckCause::NetworkChanged => DropCause::NetworkChanged,
                    CheckCause::WokeUp => DropCause::WokeUp,
                });
                done()
            }
            Action::Expose {
                host_id,
                local_port,
                server_port,
                open_to,
                program,
            } => {
                let ports = (local_port, server_port);
                return self.expose(host_id, ports, open_to, program, asker);
            }
            Action::AllowAnyone { tunnel_id, program } => {
                return self.allow_anyone(tunnel_id, program, asker);
            }
            Action::ChangePort { tunnel_id, port } => {
                return self.change_port(tunnel_id, port, asker);
            }
            Action::ChangeTunnel {
                tunnel_id,
                saved,
                auto_reconnect,
                start_at_login,
            } => self.change_tunnel(&tunnel_id, saved, auto_reconnect, start_at_login),
            Action::ChangeSettings {
                scan_every_seconds,
                auto_reconnect,
            } => self.change_settings(scan_every_seconds, auto_reconnect),
        };
        self.reply(asker, outcome);
    }

    /// Asks the login shell. Every ssh that starts meanwhile waits for it.
    fn look_up_environment(&self) {
        let events = self.events.clone();
        environment::look_up(move |problem, changed| {
            let _ = events.send(Event::Environment { problem, changed });
        });
    }

    fn on_environment(&mut self, problem: Option<LoginShellProblem>, changed: bool) {
        let warnings = &mut self.state.warnings;
        warnings.retain(|warning| !matches!(warning, Warning::LoginShell { .. }));
        if let Some(problem) = problem {
            log("the login shell gives no PATH: the one of a client counts");
            warnings.push(Warning::LoginShell { problem });
        }
        if changed {
            self.forget_settings();
        }
        self.look_up_hosts();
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

    /// The one way out. After a handover, the next daemon goes on with what is connected. In every
    /// other case nothing stays open, and nothing opens again by itself.
    fn end(&mut self, claim: &Claim, events: &Receiver<Event>, end: End) {
        claim.remove_socket();
        let closed_by = Instant::now() + CLOSE_LIMIT;
        if end != End::Stopping {
            self.write_journal();
            let connected = self.links.values().map(|link| link.master.clone());
            let connected: Vec<_> = connected.filter(|it| it.is_connected()).collect();
            self.masters.leave(&connected);
        } else if claim.holds_lock() {
            self.journal.end();
        }
        self.masters.begin_close();
        let clients = std::mem::take(&mut self.clients).into_values();
        let mut leaving: Vec<_> = clients.map(|client| client.outbox).collect();
        // Some connected just before the socket was gone.
        leaving.extend(events.try_iter().filter_map(|event| match event {
            Event::Hello { outbox, .. } => Some(outbox),
            _ => None,
        }));
        leaving.iter().for_each(|outbox| match end {
            End::Stopping => outbox.end(ClosingReason::Stopping),
            End::Handover => outbox.end(ClosingReason::Handover),
            End::WithoutParent => outbox.close(),
        });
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
