//! What the daemon knows about its hosts and tunnels, and what it does when something happens
//! to them. Everything here runs on the daemon's own thread, so nothing here waits: ssh runs in
//! [`link`] and in threads for scans.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use super::check::Test;
use super::expose::{Closing, Watch, set_who};
use super::link::{self, Forward, Job, Report, Reporter, Spec};
use super::login::Login;
use super::probe::Behind;
use super::{Asker, Daemon, Event, log, set_by_a_test};
use crate::proto::action::OpenTo;
use crate::proto::reply::Error;
use crate::proto::state::{
    Answering, ClosedReason, ConnectFailure, Connection, Direction, Host, PortUser, Refusal, Scan,
    Tunnel, TunnelStatus, WhoCanConnect,
};
use crate::proto::{ClientKind, ForeignText, HostId, Label, Outcome, TunnelId};
use crate::scan::{self, local::free_port};
use crate::ssh::master::{Failure, Master, close_all};
use crate::ssh::{Askpass, environment};

/// For the connections of a "stop all" or a "disconnect" to end before they are killed.
const CLOSE_LIMIT: Duration = Duration::from_secs(2);

/// For a "stop all" to be sure that nothing of an earlier daemon is left.
const LEFTOVERS_LIMIT: Duration = Duration::from_secs(10);

/// The longest time between two looks at what is behind a port that is open to anyone.
pub const PUBLIC_CHECK: Duration = Duration::from_secs(10);

pub const CANCELLED: Error = Error::LoginCancelled { timed_out: None };

/// A connection, or the attempt to make one.
pub struct Link {
    pub number: u64,
    pub master: Arc<Master>,
    pub jobs: Sender<Job>,
    connected: bool,
    /// Who waits for the connection.
    pub askers: Vec<Asker>,
    /// Only while it logs in, and only when it may ask.
    pub login: Option<Login>,
    /// Somebody had to type or touch something for its login, so it should not end without need.
    pub needs_somebody: bool,
    /// Has closed the connection before this one by stopping a tunnel, and may be asked something
    /// for the others. Hears that the tunnel is stopped when the login is over.
    pub stopper: Option<Asker>,
    scans: Scans,
    /// No scan shows it.
    pub probe: Option<Probe>,
    pub test: Option<Test>,
    /// When it last had a tunnel or a client that shows its host.
    pub used: Instant,
}

impl Link {
    /// Without a login and without anybody who waits for it.
    pub fn new(number: u64, master: Arc<Master>, jobs: Sender<Job>) -> Self {
        Self {
            number,
            master,
            jobs,
            connected: false,
            askers: vec![],
            login: None,
            needs_somebody: false,
            stopper: None,
            scans: Scans::default(),
            probe: None,
            test: None,
            used: Instant::now(),
        }
    }

    /// The login has worked.
    pub fn is_connected(&self) -> bool {
        self.connected
    }

    /// Somebody waits for the login, or for a scan.
    pub fn is_waited_for(&self) -> bool {
        let scans = &self.scans;
        !(self.connected
            && self.askers.is_empty()
            && scans.askers.is_empty()
            && scans.next.is_empty())
    }

    /// Who waits for something from it, also for no more than a scan.
    pub fn waiting(self) -> [Vec<Asker>; 3] {
        [self.askers, self.scans.askers, self.scans.next]
    }
}

/// The last one of a connection.
pub struct Probe {
    pub server_port: u16,
    /// A scan that started later can only have found something else there.
    pub closed: Option<Instant>,
}

/// At most one scan of a machine runs at a time.
#[derive(Default)]
pub struct Scans {
    running: bool,
    last_start: Option<Instant>,
    /// Who waits for the running scan.
    askers: Vec<Asker>,
    /// Who asked after it had started, so it may be too old for them.
    next: Vec<Asker>,
}

impl Scans {
    /// Whether to start one now.
    fn request(&mut self, asker: Option<Asker>) -> bool {
        if self.running {
            self.next.extend(asker);
            return false;
        }
        self.askers.extend(asker);
        self.running = true;
        self.last_start = Some(Instant::now());
        true
    }

    /// Who got what they waited for, and whether another scan is needed.
    fn finish(&mut self) -> (Vec<Asker>, bool) {
        self.running = false;
        let done = std::mem::take(&mut self.askers);
        self.askers = std::mem::take(&mut self.next);
        (done, !self.askers.is_empty())
    }

    fn is_due(&self, every: Duration) -> bool {
        !self.running && self.last_start.is_none_or(|start| start.elapsed() >= every)
    }
}

/// A tunnel that is open or on its way there. The others are only in the state.
pub struct Run {
    pub spec: Spec,
    /// The job to open it is on its way or done.
    pub sent: bool,
    /// The server has refused it so often, and when it is asked again.
    pub tries: u32,
    pub due: Option<Instant>,
    /// How often in a row its connection had to end because nobody knew whether it had opened.
    pub ended: u32,
    /// Never open so far: if that fails, it leaves the list again.
    pub new: bool,
    pub open_askers: Vec<Asker>,
    /// Not empty: it is being stopped.
    pub stop_askers: Vec<Asker>,
    /// Only of an expose.
    pub watch: Option<Watch>,
    /// It starts at login and was not open since. Until then it comes back whatever its setting
    /// says: the network can need longer than the start of the system.
    pub starting: bool,
    /// Its connection was lost, and it does not come back by itself. It waits until the user
    /// connects or starts it, also when the connection comes back for another tunnel.
    pub held: bool,
}

impl Run {
    /// One that was open under an earlier daemon, and still `is_open` or waits to come back.
    pub fn restored(spec: Spec, watch: Option<Watch>, is_open: bool) -> Self {
        Self {
            spec,
            sent: is_open,
            tries: 0,
            due: None,
            ended: 0,
            new: false,
            open_askers: vec![],
            stop_askers: vec![],
            watch,
            starting: false,
            held: false,
        }
    }

    /// Now.
    pub fn is_open(&mut self) {
        (self.new, self.starting, self.tries, self.ended) = (false, false, 0, 0);
    }

    /// Nobody has asked ssh for it yet, and nothing speaks against that.
    pub fn is_due(&self, now: Instant) -> bool {
        let is_blind = self.waits_for_a_scan();
        !self.sent && !self.held && !is_blind && self.due.is_none_or(|due| due <= now)
    }

    /// Its port was open and is closed now, because no scan could tell for too long.
    fn waits_for_scan_again(&mut self) {
        (self.sent, self.tries, self.due) = (false, 0, None);
        self.watch.iter_mut().for_each(|w| w.waits_for_scan = true);
    }

    /// To tell which program has its port. It opens again right after one that can.
    pub fn waits_for_a_scan(&self) -> bool {
        !self.sent && (self.watch.as_ref()).is_some_and(|watch| watch.waits_for_scan)
    }
}

pub fn done() -> Outcome {
    Outcome::Done {
        tunnel_id: None,
        host_id: None,
    }
}

pub fn failed(error: Error, ssh_text: ForeignText) -> Outcome {
    Outcome::Failed { error, ssh_text }
}

pub fn reply_all(replies: &mut Vec<(Asker, Outcome)>, askers: Vec<Asker>, outcome: &Outcome) {
    replies.extend(askers.into_iter().map(|asker| (asker, outcome.clone())));
}

/// For work in a thread of its own that somebody waits for: also a panic has a result.
pub fn always_ends<T>(panics: bool, work: impl FnOnce() -> T, otherwise: T) -> T {
    let work = || match panics {
        true => panic!("a test wants this"),
        false => work(),
    };
    catch_unwind(AssertUnwindSafe(work)).unwrap_or(otherwise)
}

/// Without a result, no other scan of the same machine would ever start, and nobody would notice
/// another program behind a port that is open to anyone.
fn failed_scan() -> Scan {
    let ssh_text = ForeignText::default();
    Scan::Failed { ssh_text }
}

/// Nothing goes through it any more.
pub fn shut(tunnel: &mut Tunnel, status: TunnelStatus) {
    set_who(tunnel, WhoCanConnect::Nobody);
    tunnel.status = status;
    tunnel.answering = Answering::NotChecked;
}

impl Daemon {
    pub fn host(&mut self, id: &HostId) -> &mut Host {
        let host = self.state.hosts.iter_mut().find(|host| host.id == *id);
        host.expect("a host with a connection or a tunnel stays in the list")
    }

    pub fn knows(&self, id: &HostId) -> bool {
        self.state.hosts.iter().any(|host| host.id == *id)
    }

    pub fn tunnel(&mut self, id: &TunnelId) -> Option<&mut Tunnel> {
        self.state.tunnels.iter_mut().find(|t| t.id == *id)
    }

    /// It does not run any more, and its port is closed. A saved one stays in the list, any other
    /// one leaves it.
    pub fn end_tunnel(&mut self, id: &TunnelId) {
        self.runs.remove(id);
        let Some(tunnel) = self.tunnel(id).cloned() else {
            return;
        };
        if tunnel.saved {
            // What it is for, and not what has the port right now.
            let agreed = self.agreed(&tunnel).and_then(|behind| behind.program);
            if let Some(tunnel) = self.tunnel(id) {
                shut(tunnel, TunnelStatus::NotRunning);
                if tunnel.direction != Direction::Forward {
                    (tunnel.program, tunnel.program_before) = (agreed, None);
                }
            }
        } else {
            self.state.tunnels.retain(|tunnel| tunnel.id != *id);
        }
        self.may_rest(&tunnel.host_id);
    }

    /// When its last tunnel has waited for the user and does not any more, a host is not `dropped`.
    fn may_rest(&mut self, id: &HostId) {
        let is_dropped = |host: &Host| host.connection == Connection::Dropped;
        let mut hosts = self.state.hosts.iter();
        if hosts.any(|host| host.id == *id && is_dropped(host)) {
            self.host(id).connection = self.at_rest(id);
        }
    }

    /// All of a host. None of them may be open any more.
    fn end_tunnels_of(&mut self, host: &HostId) {
        let tunnels = self.state.tunnels.iter();
        let tunnels = tunnels.filter(|tunnel| tunnel.host_id == *host);
        let tunnels: Vec<_> = tunnels.map(|tunnel| tunnel.id.clone()).collect();
        tunnels.iter().for_each(|id| self.end_tunnel(id));
    }

    pub fn shut_tunnel(&mut self, id: &TunnelId, status: TunnelStatus) {
        if let Some(tunnel) = self.tunnel(id) {
            shut(tunnel, status);
        }
    }

    /// Whether this action waits for a tunnel to open.
    pub fn opens_tunnel_for(&self, asker: &Asker) -> bool {
        (self.runs.values()).any(|run| run.open_askers.contains(asker))
    }

    // Actions

    pub fn connect(&mut self, host_id: HostId, asker: Asker) {
        if !self.knows(&host_id) {
            return self.reply(asker, failed(Error::NotFound, ForeignText::default()));
        }
        // A command only wants the connection. The tunnels that wait for the user, maybe with a
        // port that is open to anyone, are for a screen that says so.
        let client = self.clients.get(&asker.0);
        let has_screen = client.is_some_and(|client| client.kind != ClientKind::Command);
        if has_screen && self.login_elsewhere(&host_id, &asker.0).is_none() {
            for tunnel in self.tunnels_that_run(&host_id) {
                if let Some(run) = self.runs.get_mut(&tunnel) {
                    run.held = false;
                }
            }
        }
        match self.links.get_mut(&host_id) {
            Some(link) if link.connected => {
                self.send_waiting_tunnels(&host_id);
                self.reply(asker, done());
            }
            Some(link) => match link.login_elsewhere(&asker.0) {
                Some(error) => self.reply(asker, failed(error, ForeignText::default())),
                None => link.askers.push(asker),
            },
            None => {
                let who = Some(asker.clone());
                self.start_link(&host_id, Connection::Connecting, vec![asker], who);
            }
        }
    }

    /// `who` did something that needs the connection. If that is a client with a screen, ssh may
    /// ask it questions.
    pub fn start_link(
        &mut self,
        host_id: &HostId,
        connection: Connection,
        askers: Vec<Asker>,
        who: Option<Asker>,
    ) {
        self.read_hosts();
        if !self.is_listed(host_id) {
            // It has left the config, so ssh would take its name for an address.
            let reason = ConnectFailure::NameNotFound;
            let ssh_text = ForeignText::default();
            let outcome = failed(Error::NotConnected { reason }, ssh_text.clone());
            reply_all(&mut self.replies, askers, &outcome);
            if self.knows(host_id) {
                self.end_link(host_id, Connection::Failed { reason, ssh_text }, &outcome);
            }
            return;
        }
        let login = who.and_then(|who| self.new_login(host_id, who));
        let master = match &login {
            Some(login) => {
                let askpass = Askpass {
                    program: self.program.clone(),
                    socket: self.paths.socket(),
                    token: login.token.clone(),
                };
                Master::that_asks(&self.paths, &host_id.0, askpass)
            }
            None => Master::new(&self.paths, &host_id.0),
        };
        let earlier = self.masters.of(&host_id.0);
        self.given_up.remove(host_id);
        self.last_number += 1;
        let reporter = self.new_reporter(host_id, self.last_number);
        self.masters.add(master.clone());
        let started = link::start(master.clone(), earlier, reporter);
        self.host(host_id).connection = connection;
        let (jobs, error) = match started {
            Ok(jobs) => (jobs, None),
            // No thread to be had. The link is only there to be ended again.
            Err(e) => (std::sync::mpsc::channel().0, Some(e.to_string())),
        };
        let link = Link {
            askers,
            login,
            ..Link::new(self.last_number, master, jobs)
        };
        self.links.insert(host_id.clone(), link);
        if let Some(error) = error {
            let failure = Failure::Failed(ConnectFailure::Other, ForeignText::new(&error));
            self.not_connected(host_id, failure, None, false);
        }
    }

    /// None for a command, which is never asked: then ssh fails where it would ask.
    fn new_login(&mut self, host_id: &HostId, who: Asker) -> Option<Login> {
        let client = self.clients.get(&who.0)?;
        let kind = client.kind;
        environment::use_client(client.environment.clone(), true);
        if kind == ClientKind::Command {
            return None;
        }
        let before = match self.host(host_id).connection {
            // It gets a question, so it does not come back without one.
            Connection::NeedsLogin | Connection::Reconnecting { .. } => Connection::NeedsLogin,
            // Something in the shell may have been fixed since.
            Connection::Failed { .. } => {
                self.look_up_environment();
                Connection::NotConnected
            }
            _ => Connection::NotConnected,
        };
        let token = environment::random_text().map_err(|e| {
            log(&format!("no random numbers, so nobody can be asked: {e}"));
        });
        Some(Login::new(token.ok()?, who, kind, before))
    }

    /// Its tunnels go too, also the ones that only waited to be started again.
    pub fn disconnect(&mut self, host: HostId, asker: Asker) {
        if !self.knows(&host) {
            return self.reply(asker, failed(Error::NotFound, ForeignText::default()));
        }
        self.disconnect_these(vec![host], asker, false);
    }

    /// `all` is for a daemon that is to have nothing open afterwards.
    fn disconnect_these(&mut self, hosts: Vec<HostId>, asker: Asker, all: bool) {
        let mut closing = Vec::new();
        for id in hosts {
            closing.extend(self.masters.of(&id.0));
            let cancelled = failed(CANCELLED, ForeignText::default());
            self.end_link(&id, Connection::NotConnected, &cancelled);
            self.end_tunnels_of(&id);
        }
        // Else a crash right now would bring them back.
        self.write_journal();
        // Before the thread starts, so that it also happens without one.
        closing.iter().for_each(|master| master.begin_close());
        let (events, late) = (self.events.clone(), asker.clone());
        let waiting = thread::Builder::new().spawn(move || {
            close_all(&closing, CLOSE_LIMIT);
            let _ = events.send(Event::Disconnected { asker: late, all });
        });
        match waiting {
            Ok(_) => self.handover.disconnecting += 1,
            Err(_) => self.reply(asker, done()),
        }
    }

    pub fn stop_all(&mut self, asker: Asker) {
        let mut hosts: Vec<_> = self.links.keys().cloned().collect();
        hosts.extend(self.retries.keys().cloned());
        hosts.extend(self.state.tunnels.iter().map(|t| t.host_id.clone()));
        hosts.sort();
        hosts.dedup();
        self.disconnect_these(hosts, asker, true);
    }

    /// What this daemon had is closed. With `all`, that is only the end if nothing of an earlier
    /// one can be open either.
    pub fn disconnected(&mut self, asker: Asker, all: bool) {
        self.handover.disconnecting -= 1;
        match all && self.leftovers_since.is_some() {
            true => self.stops_all.push((Instant::now(), asker)),
            false => self.reply(asker, done()),
        }
    }

    pub fn leftovers_are_gone(&mut self) {
        self.leftovers_since = None;
        for (_, asker) in std::mem::take(&mut self.stops_all) {
            self.reply(asker, done());
        }
    }

    /// Nobody waits for ever, and nobody hears that all is closed when that is not sure.
    pub fn end_late_stops(&mut self) {
        let is_late = |(since, _): &mut (Instant, Asker)| since.elapsed() >= LEFTOVERS_LIMIT;
        let late: Vec<_> = self.stops_all.extract_if(.., is_late).collect();
        for (_, asker) in late {
            let text = "an ssh from before a crash may still run, with a port that is open";
            self.reply(asker, failed(Error::Other, ForeignText::new(text)));
        }
    }

    pub fn forward(&mut self, host_id: HostId, server_port: u16, local_port: u16, asker: Asker) {
        let refuse = |error| failed(error, ForeignText::default());
        if !self.knows(&host_id) {
            return self.reply(asker, refuse(Error::NotFound));
        }
        if server_port == 0 || local_port == 0 {
            return self.reply(asker, refuse(Error::NotPossible));
        }
        if let Some(error) = self.login_elsewhere(&host_id, &asker.0) {
            return self.reply(asker, refuse(error));
        }
        if let Some(reason) = self.used_by_tunnel(local_port, None) {
            let error = Error::Refused {
                reason,
                tunnel_id: None,
            };
            return self.reply(asker, refuse(error));
        }
        let id = self.add_tunnel(host_id, Direction::Forward, local_port, server_port);
        self.run_tunnel(id, true, None, asker);
    }

    /// To the list only.
    pub fn add_tunnel(
        &mut self,
        host_id: HostId,
        direction: Direction,
        local_port: u16,
        server_port: u16,
    ) -> TunnelId {
        // A saved one can be from a time when the clock said the same.
        let id = loop {
            self.last_number += 1;
            let id = TunnelId(format!("{}-{}", self.tunnel_prefix, self.last_number));
            if self.tunnel(&id).is_none() {
                break id;
            }
        };
        self.state.tunnels.push(Tunnel {
            id: id.clone(),
            host_id,
            direction,
            local_port,
            server_port,
            status: TunnelStatus::Opening,
            answering: Answering::NotChecked,
            program: None,
            program_before: None,
            saved: false,
            auto_reconnect: self.state.settings.auto_reconnect,
            start_at_login: false,
            needs_look: false,
        });
        id
    }

    /// Opens a tunnel of the list again.
    pub fn start_tunnel(&mut self, id: TunnelId, asker: Asker) {
        let refuse = |error| failed(error, ForeignText::default());
        let Some(tunnel) = self.tunnel(&id) else {
            return self.reply(asker, refuse(Error::NotFound));
        };
        let tunnel = tunnel.clone();
        let host_id = tunnel.host_id.clone();
        // A closed one waits for the user to choose, and this is not a choice.
        let is_closed = matches!(tunnel.status, TunnelStatus::Closed { .. });
        let is_stopped = tunnel.status == TunnelStatus::Stopped;
        if is_closed || self.runs.contains_key(&id) && !is_stopped {
            return self.reply(asker, refuse(Error::NotPossible));
        }
        if let Some(error) = self.login_elsewhere(&host_id, &asker.0) {
            return self.reply(asker, refuse(error));
        }
        // It still knows the program that the user agreed to.
        if let Some(run) = self.runs.get_mut(&id) {
            run.open_askers.push(asker.clone());
            (run.held, run.starting) = (false, false);
            self.shut_tunnel(&id, TunnelStatus::Opening);
            return self.open_when_connected(&host_id, asker);
        }
        if let Some(reason) = self.port_of_another(&tunnel) {
            return self.refuse_port_of_another(id, reason, asker);
        }
        // Else a "start" would open the port for a program that nobody has agreed to.
        let behind = self.agreed(&tunnel);
        self.run_tunnel(id, false, behind, asker);
    }

    /// Opens a tunnel that is not open on another port, and keeps that one.
    pub fn change_port(&mut self, id: TunnelId, port: u16, asker: Asker) {
        let refuse = |error| failed(error, ForeignText::default());
        let Some(mut tunnel) = self.tunnel(&id).cloned() else {
            return self.reply(asker, refuse(Error::NotFound));
        };
        // A closed one waits for another choice of the user.
        let is_possible = matches!(
            tunnel.status,
            TunnelStatus::Refused { .. } | TunnelStatus::Stopped | TunnelStatus::NotRunning
        );
        if port == 0 || !is_possible {
            return self.reply(asker, refuse(Error::NotPossible));
        }
        if let Some(error) = self.login_elsewhere(&tunnel.host_id, &asker.0) {
            return self.reply(asker, refuse(error));
        }
        match tunnel.direction {
            Direction::Forward => tunnel.local_port = port,
            Direction::Expose { .. } => tunnel.server_port = port,
        }
        let taken = self.port_of_another(&tunnel);
        let behind = self.agreed(&tunnel);
        if let Err(error) = self.save_ports(&tunnel) {
            return self.reply(asker, refuse(error));
        }
        self.runs.remove(&id);
        if let Some(before) = self.tunnel(&id) {
            *before = tunnel;
        }
        match taken {
            Some(reason) => self.refuse_port_of_another(id, reason, asker),
            None => self.run_tunnel(id, false, behind, asker),
        }
    }

    /// For a tunnel that does not run. It stays in the list and says why.
    fn refuse_port_of_another(&mut self, id: TunnelId, reason: Refusal, asker: Asker) {
        let ssh_text = ForeignText::default();
        let status = TunnelStatus::Refused {
            reason: reason.clone(),
            ssh_text: ssh_text.clone(),
        };
        self.shut_tunnel(&id, status);
        if let Some(host_id) = self.tunnel(&id).map(|tunnel| tunnel.host_id.clone()) {
            self.may_rest(&host_id);
        }
        let tunnel_id = Some(id);
        self.reply(
            asker,
            failed(Error::Refused { reason, tunnel_id }, ssh_text),
        );
    }

    /// Whether another tunnel runs on the port that this one would open.
    pub fn port_of_another(&self, tunnel: &Tunnel) -> Option<Refusal> {
        let itself = Some(&tunnel.id);
        match tunnel.direction {
            Direction::Forward => self.used_by_tunnel(tunnel.local_port, itself),
            Direction::Expose { .. } => {
                self.exposed_by_tunnel(&tunnel.host_id, tunnel.server_port, itself)
            }
        }
    }

    /// For a tunnel that is in the list and does not run. Connects its host if needed. `behind` is
    /// the program that the user has agreed to, for an expose.
    pub fn run_tunnel(&mut self, id: TunnelId, new: bool, behind: Option<Behind>, asker: Asker) {
        let tunnel = self.tunnel(&id).expect("the caller found it");
        shut(tunnel, TunnelStatus::Opening);
        let tunnel = tunnel.clone();
        let (spec, watch) = self.plan(&tunnel, behind);
        let run = Run {
            new,
            open_askers: vec![asker.clone()],
            ..Run::restored(spec, watch, false)
        };
        self.runs.insert(id, run);
        self.open_when_connected(&tunnel.host_id, asker);
    }

    /// The job for ssh, and what to remember.
    pub fn plan(&mut self, tunnel: &Tunnel, behind: Option<Behind>) -> (Spec, Option<Watch>) {
        match tunnel.direction {
            Direction::Expose { asked_for, .. } => {
                let (spec, watch) = Self::plan_expose(tunnel, asked_for, behind);
                (spec, Some(watch))
            }
            Direction::Forward => {
                let server_port = tunnel.server_port;
                let scan = &self.host(&tunnel.host_id).scan;
                let spec = Forward {
                    local_port: tunnel.local_port,
                    address: scan::reached_by(scan, server_port).map(|(_, address)| address),
                    server_port,
                };
                (Spec::Forward(spec), None)
            }
        }
    }

    fn open_when_connected(&mut self, host_id: &HostId, asker: Asker) {
        match self.links.get(host_id) {
            Some(link) if link.connected => self.send_waiting_tunnels(host_id),
            Some(_) => {}
            None => self.start_link(host_id, Connection::Connecting, vec![], Some(asker)),
        }
    }

    fn used_by_tunnel(&self, local_port: u16, but: Option<&TunnelId>) -> Option<Refusal> {
        let user = self.state.tunnels.iter().find(|tunnel| {
            Some(&tunnel.id) != but
                && tunnel.direction == Direction::Forward
                && tunnel.local_port == local_port
                && self.runs.contains_key(&tunnel.id)
        })?;
        Some(Refusal::LocalPortTaken {
            used_by: PortUser::Tunnel {
                tunnel_id: user.id.clone(),
            },
            free_port: free_port(local_port),
        })
    }

    pub fn stop_tunnel(&mut self, id: TunnelId, asker: Asker) {
        let Some(tunnel) = self.tunnel(&id) else {
            return self.reply(asker, failed(Error::NotFound, ForeignText::default()));
        };
        let host_id = tunnel.host_id.clone();
        let Some(run) = self.runs.get_mut(&id) else {
            self.end_tunnel(&id);
            return self.reply(asker, done());
        };
        let cancelled = failed(CANCELLED, ForeignText::default());
        let open_askers = std::mem::take(&mut run.open_askers);
        reply_all(&mut self.replies, open_askers, &cancelled);
        if !run.sent {
            self.end_tunnel(&id);
            self.cancel_login_without_action(&host_id);
            return self.reply(asker, done());
        }
        let first = run.stop_askers.is_empty();
        run.stop_askers.push(asker);
        if let Some(watch) = &run.watch {
            watch.stopped.store(true, Ordering::Relaxed);
        }
        // Before ssh hears of it: from now on, nobody knows whether the port is open.
        self.write_journal();
        let Some(run) = self.runs.get(&id) else {
            return;
        };
        // Comes after the job that opens it, should that one still wait. When it fails, the
        // connection just ended, and the report of that answers.
        if let Some(link) = self.links.get(&host_id).filter(|_| first) {
            if let Some(watch) = &run.watch {
                watch.cancel_at_once(&link.master);
            }
            let _ = link.jobs.send(Job::Close { tunnel: id });
        }
    }

    pub fn scan(&mut self, host_id: Option<HostId>, asker: Asker) {
        self.look_again();
        let Some(id) = host_id else {
            return self.scan_this_machine(Some(asker));
        };
        self.scan_this_machine(None);
        let refuse = |error| failed(error, ForeignText::default());
        match self.links.get(&id) {
            Some(link) if link.connected => self.scan_host(&id, Some(asker)),
            _ if self.knows(&id) => self.reply(asker, refuse(Error::NotPossible)),
            _ => self.reply(asker, refuse(Error::NotFound)),
        }
    }

    // Scans

    pub fn new_reporter(&self, host_id: &HostId, number: u64) -> Reporter {
        Reporter {
            events: self.events.clone(),
            host_id: host_id.clone(),
            number,
            journal: self.journal.clone(),
        }
    }

    /// For another thread of the connection that this host has now.
    pub fn reporter(&self, host_id: &HostId) -> Option<Reporter> {
        let link = self.links.get(host_id)?;
        Some(self.new_reporter(host_id, link.number))
    }

    /// Only in a test.
    pub fn panics(&self, what: &str) -> bool {
        set_by_a_test(&self.paths, &format!("{what}-panics")).is_some()
    }

    /// Only for a host that is connected.
    pub fn scan_host(&mut self, id: &HostId, asker: Option<Asker>) {
        let Some(link) = self.links.get_mut(id) else {
            return;
        };
        if !link.scans.request(asker) {
            return;
        }
        let master = link.master.clone();
        let Some(reporter) = self.reporter(id) else {
            return;
        };
        let panics = self.panics("scan");
        let scan = move || {
            let scan = always_ends(panics, || scan::server(&master), failed_scan());
            reporter.send(Report::Scanned(scan));
        };
        match thread::Builder::new().spawn(scan) {
            Ok(_) => {
                let host = self.host(id);
                if !matches!(host.scan, Scan::Done { .. }) {
                    host.scan = Scan::Scanning;
                }
            }
            Err(e) => {
                let ssh_text = ForeignText::new(&e.to_string());
                self.scanned(id, Scan::Failed { ssh_text });
            }
        }
    }

    fn scanned(&mut self, id: &HostId, mut scan: Scan) {
        let started = self.links.get(id).and_then(|link| link.scans.last_start);
        let is_first = self.look_at_exposed(id, &mut scan, started);
        // Now, because a forward is made after what is left in the list.
        scan::mark_not_reached(&mut scan);
        self.host(id).scan = scan.cut();
        self.look_behind_tunnels(id);
        if is_first {
            self.scan_this_machine(None);
        }
        let Some(link) = self.links.get_mut(id) else {
            return;
        };
        let (askers, again) = link.scans.finish();
        reply_all(&mut self.replies, askers, &done());
        if again {
            self.scan_host(id, None);
        }
    }

    /// What the last scan says about the programs behind the open forwards.
    fn look_behind_tunnels(&mut self, id: &HostId) {
        let host = self.state.hosts.iter().find(|host| host.id == *id);
        let Some(host) = host else { return };
        for tunnel in &mut self.state.tunnels {
            if tunnel.host_id != *id || tunnel.status != TunnelStatus::Open {
                continue;
            }
            let Some(Spec::Forward(spec)) = self.runs.get(&tunnel.id).map(|run| &run.spec) else {
                continue;
            };
            // Not where a new tunnel would lead: another program can have come since.
            let (answers, row) = scan::behind(&host.scan, spec.server_port, spec.address);
            tunnel.answering = match answers {
                true => Answering::Yes,
                false if scan::is_complete_for(&host.scan, spec.server_port) => Answering::No,
                false => Answering::NotChecked,
            };
            // Also when it has no name: then it is not the one from before. When nothing
            // answers, the name says what has stopped.
            if answers {
                tunnel.program = row.and_then(|row| row.program.clone());
            }
        }
    }

    pub fn scan_this_machine(&mut self, asker: Option<Asker>) {
        if !self.local_scans.request(asker) {
            return;
        }
        let events = self.events.clone();
        let panics = self.panics("scan");
        let scan = move || {
            let scan = always_ends(panics, scan::this_machine, failed_scan());
            let _ = events.send(Event::LocalScan(scan));
        };
        match thread::Builder::new().spawn(scan) {
            Ok(_) if self.state.local_scan == Scan::NotScanned => {
                self.state.local_scan = Scan::Scanning;
            }
            Ok(_) => {}
            Err(e) => {
                let ssh_text = ForeignText::new(&e.to_string());
                self.scanned_this_machine(Scan::Failed { ssh_text });
            }
        }
    }

    pub fn scanned_this_machine(&mut self, mut scan: Scan) {
        let is_unsure = self.look_behind_exposed(&scan, self.local_scans.last_start);
        // Before ours are taken out: an expose of such a port would lead to our own forward.
        scan::mark_not_reached(&mut scan);
        if let Scan::Done { ports, .. } = &mut scan {
            let ours = |port: u16| {
                self.state.tunnels.iter().any(|tunnel| {
                    tunnel.local_port == port
                        && tunnel.direction == Direction::Forward
                        && self.runs.get(&tunnel.id).is_some_and(|run| run.sent)
                })
            };
            let loopback = [Label::new("127.0.0.1")];
            ports.retain(|row| row.addresses != loopback || !ours(row.port));
        }
        self.state.local_scan = scan.cut();
        let (askers, again) = self.local_scans.finish();
        reply_all(&mut self.replies, askers, &done());
        if again || is_unsure {
            self.scan_this_machine(None);
        }
    }

    /// Now and then: scans for the hosts that a client shows or that have an open tunnel, and
    /// for this machine while a screen is open or something is exposed.
    pub fn scan_what_is_due(&mut self) {
        let every = Duration::from_secs(self.state.settings.scan_every_seconds.into());
        let due: Vec<_> = (self.links.iter())
            .filter(|(id, link)| {
                link.connected
                    && link.scans.is_due(every)
                    && self.is_watched(id)
                    // That does not change by itself. The user can still ask.
                    && !(self.state.hosts.iter()).any(|host| {
                        host.id == **id && matches!(host.scan, Scan::NoShell | Scan::NoTool)
                    })
            })
            .map(|(id, _)| id.clone())
            .collect();
        due.iter().for_each(|id| self.scan_host(id, None));
        let screens = self.clients.values().any(|c| c.kind != ClientKind::Command);
        let is_wanted = screens || self.exposes_something();
        // The setting is about lists. This is what closes a port when its program changes.
        let every = match self.exposes_to_anyone() {
            true => every.min(PUBLIC_CHECK),
            false => every,
        };
        // A list that cannot be made does not change by itself. But a port that is open to anyone,
        // or that waits to be, needs to hear that no scan can tell, and when one can again.
        let may_help = self.state.local_scan != Scan::NoTool || self.exposes_to_anyone();
        if is_wanted && may_help && self.local_scans.is_due(every) {
            self.scan_this_machine(None);
        }
    }

    pub fn is_watched(&self, id: &HostId) -> bool {
        let runs = |id| self.runs.get(id).is_some_and(|run| !run.held);
        self.clients.values().any(|c| c.shows.as_ref() == Some(id))
            || (self.state.tunnels.iter()).any(|tunnel| tunnel.host_id == *id && runs(&tunnel.id))
    }

    // Reports

    pub fn on_report(&mut self, id: &HostId, number: u64, report: Report) {
        // Of a connection that is not the current one any more.
        if self.links.get(id).is_none_or(|link| link.number != number) {
            return;
        }
        match report {
            Report::Connected { response_ms } => self.connected(id, response_ms),
            Report::Way(way) => {
                let login = self.links.get_mut(id).and_then(|link| link.login.as_mut());
                if let Some(login) = login {
                    login.way = way;
                }
            }
            Report::NotConnected {
                failure,
                changed,
                has_other_key,
                has_proxy_command,
            } => {
                let failure = self.count_failure(id, failure);
                // After these, a wake does not help either.
                let is_over = has_other_key
                    || matches!(
                        failure,
                        Failure::NeedsLogin(_) | Failure::Failed(ConnectFailure::LoginRefused, _)
                    );
                let is_enough = has_proxy_command && !is_over && self.has_failed_often(id);
                self.not_connected(id, failure, changed, has_other_key || is_enough);
                if is_enough {
                    self.give_up(id);
                }
            }
            Report::Dropped => self.dropped(id),
            Report::Opened(tunnel) => self.opened(id, &tunnel),
            Report::Probe(port) => self.probe_opened(id, port),
            Report::ProbeClosed => self.probe_closed(id),
            Report::Unchecked(tunnel, forwarded) => self.unchecked(&tunnel, forwarded),
            Report::Exposed {
                tunnel,
                who,
                here,
                ours,
                since,
            } => self.exposed(&tunnel, who, here, ours, since),
            Report::KeptClosed {
                tunnel,
                reason,
                here,
                connection_ended,
            } => {
                self.kept_closed(&tunnel, reason, Some(here));
                if connection_ended {
                    self.reconnect(id, None);
                }
            }
            Report::Refused {
                tunnel,
                reason,
                ssh_text,
                connection_ended,
            } => {
                let comes_again = self.is_tried_again(&tunnel, &reason, connection_ended);
                if !comes_again {
                    self.refused(&tunnel, reason, ssh_text);
                }
                match (connection_ended, comes_again) {
                    (false, _) => {}
                    // With a pause, or it could go on like this without an end.
                    (true, true) => self.dropped(id),
                    (true, false) => self.reconnect(id, None),
                }
            }
            Report::Blind(tunnel) => self.no_scan_can_tell(&tunnel),
            Report::Closed {
                tunnel,
                connection_ended,
            } => {
                let who = self.stopper(&tunnel);
                self.closed(&tunnel);
                if connection_ended {
                    self.reconnect(id, who);
                }
            }
            Report::Scanned(scan) => self.scanned(id, scan),
            Report::Tested { number, answers } => self.tested(id, number, answers),
        }
    }

    fn connected(&mut self, id: &HostId, response_ms: u32) {
        log("connected");
        let host = self.host(id);
        host.connection = Connection::Connected { response_ms };
        host.touch_key = None;
        self.is_reached(id);
        let Some(link) = self.links.get_mut(id) else {
            return;
        };
        link.connected = true;
        if let Some(login) = link.login.take() {
            link.needs_somebody = login.needs_somebody;
            login.done();
        }
        let mut askers = std::mem::take(&mut link.askers);
        askers.extend(link.stopper.take());
        if let Some(retry) = self.retries.get_mut(id) {
            retry.is_back();
        }
        reply_all(&mut self.replies, askers, &done());
        self.send_waiting_tunnels(id);
        self.scan_what_is_due();
    }

    /// The ones that nobody has sent yet, except those that are only due later.
    pub fn send_waiting_tunnels(&mut self, id: &HostId) {
        let Some(link) = self.links.get(id) else {
            return;
        };
        let now = Instant::now();
        // The next daemon opens the ones that nobody waits for.
        let only_asked = self.is_handing_over();
        let mut unknown = Vec::new();
        for tunnel in self.state.tunnels.iter_mut().filter(|t| t.host_id == *id) {
            let is_due =
                |run: &&mut Run| run.is_due(now) && !(only_asked && run.open_askers.is_empty());
            let Some(run) = self.runs.get_mut(&tunnel.id).filter(is_due) else {
                continue;
            };
            let mut spec = run.spec.clone();
            if let (Spec::Expose(spec), Some(watch)) = (&mut spec, &mut run.watch) {
                if spec.open_to == OpenTo::Anyone && watch.may_be_another() {
                    unknown.push(tunnel.id.clone());
                    continue;
                }
                watch.forwarded = None;
                watch.ours = vec![];
                spec.behind.clone_from(&watch.behind);
                // With nobody there who waits, the daemon asks again later.
                spec.waits_for_release = !run.new && !run.open_askers.is_empty();
                spec.has_to_see = run.starting || watch.is_for_one();
                tunnel.status = TunnelStatus::Checking;
            } else if tunnel.status == TunnelStatus::Stopped {
                tunnel.status = TunnelStatus::Reconnecting;
            }
            (run.sent, run.due) = (true, None);
            let tunnel = tunnel.id.clone();
            let _ = link.jobs.send(Job::Open { tunnel, spec });
        }
        for tunnel in unknown {
            self.kept_closed(&tunnel, ClosedReason::ProgramChanged, None);
        }
    }

    /// `changed` says more when the key of the host is not the saved one. With `is_final`, another
    /// try would not help.
    fn not_connected(
        &mut self,
        id: &HostId,
        failure: Failure,
        changed: Option<Connection>,
        is_final: bool,
    ) {
        let login = self.links.get(id).and_then(|link| link.login.as_ref());
        let before = login.map(|login| login.before.clone());
        if let (Failure::NeedsLogin(_), Some(who)) = (&failure, self.waiting_screen(id)) {
            // It was started without questions, by a command for example, but somebody who can
            // answer them waits for it now.
            log("not connected: again, with questions");
            let askers = self.links.remove(id).map(|link| link.askers);
            self.host(id).connection = Connection::NeedsLogin;
            let connection = Connection::Connecting;
            return self.start_link(id, connection, askers.unwrap_or_default(), Some(who));
        }
        // Not when the server has said no: it punishes those who insist.
        let may_help = match &failure {
            Failure::Failed(reason, _) => !is_final && *reason != ConnectFailure::LoginRefused,
            Failure::Cancelled | Failure::NeedsLogin(_) | Failure::WaitsHere(_) => false,
        };
        let comes_back = may_help && self.is_retrying(id);
        let (connection, error, ssh_text) = match failure {
            Failure::Cancelled => (
                before.unwrap_or(Connection::NotConnected),
                CANCELLED,
                ForeignText::default(),
            ),
            Failure::NeedsLogin(text) | Failure::WaitsHere(text) => {
                (Connection::NeedsLogin, Error::NeedsLogin, text)
            }
            Failure::Failed(reason, ssh_text) => (
                changed.unwrap_or_else(|| Connection::Failed {
                    reason,
                    ssh_text: ssh_text.clone(),
                }),
                Error::NotConnected { reason },
                ssh_text,
            ),
        };
        log(match connection {
            Connection::NeedsLogin => "not connected: a login is needed",
            _ => "not connected",
        });
        let outcome = failed(error, ssh_text);
        if comes_back {
            self.lost(id, &outcome);
            // Nothing came back, and somebody wants to know why.
            if self.is_retrying(id) {
                return;
            }
        }
        self.end_link(id, connection, &outcome);
    }

    /// Somebody with a screen whose action waits for a connection that must not ask.
    fn waiting_screen(&self, id: &HostId) -> Option<Asker> {
        let link = self.links.get(id).filter(|link| link.login.is_none())?;
        let tunnels = self.tunnels_that_run(id).into_iter();
        let openers = tunnels.filter_map(|id| self.runs.get(&id));
        let askers = (link.askers.iter()).chain(openers.flat_map(|run| &run.open_askers));
        let has_screen = |asker: &&Asker| {
            let client = self.clients.get(&asker.0);
            client.is_some_and(|client| client.kind != ClientKind::Command)
        };
        askers.into_iter().find(has_screen).cloned()
    }

    /// The connection is gone or as good as closed, and does not come back by itself. Everybody who
    /// waited for something from it gets the outcome.
    pub fn end_link(&mut self, id: &HostId, connection: Connection, outcome: &Outcome) {
        self.retries.remove(id);
        self.given_up.remove(id);
        self.let_go(id, outcome, TunnelStatus::Stopped, false);
        self.host(id).connection = connection;
    }

    pub fn tunnels_that_run(&self, id: &HostId) -> Vec<TunnelId> {
        let tunnels = self.state.tunnels.iter();
        tunnels
            .filter(|tunnel| tunnel.host_id == *id && self.runs.contains_key(&tunnel.id))
            .map(|tunnel| tunnel.id.clone())
            .collect()
    }

    fn opened(&mut self, host_id: &HostId, id: &TunnelId) {
        let Some(run) = self.runs.get_mut(id) else {
            return;
        };
        run.is_open();
        let outcome = Outcome::Done {
            tunnel_id: Some(id.clone()),
            host_id: None,
        };
        let askers = std::mem::take(&mut run.open_askers);
        reply_all(&mut self.replies, askers, &outcome);
        if let Some(tunnel) = self.tunnel(id) {
            tunnel.status = TunnelStatus::Open;
        }
        self.look_behind_tunnels(host_id);
        self.scan_what_is_due();
    }

    pub fn refused(&mut self, id: &TunnelId, reason: Refusal, ssh_text: ForeignText) {
        let Some(run) = self.runs.remove(id) else {
            return;
        };
        let stopping = !run.stop_askers.is_empty();
        reply_all(&mut self.replies, run.stop_askers, &done());
        let leaves = stopping || run.new;
        let error = Error::Refused {
            reason: reason.clone(),
            tunnel_id: (!leaves).then(|| id.clone()),
        };
        let outcome = failed(error, ssh_text.clone());
        reply_all(&mut self.replies, run.open_askers, &outcome);
        if leaves {
            self.end_tunnel(id);
        } else if let Some(tunnel) = self.tunnel(id) {
            shut(tunnel, TunnelStatus::Refused { reason, ssh_text });
        }
    }

    /// Somebody asked for it, or the daemon did because another program had the port.
    pub fn closed(&mut self, id: &TunnelId) {
        let Some(run) = self.runs.get_mut(id) else {
            return;
        };
        let why = run.watch.as_mut().and_then(|watch| watch.closing.take());
        match why.filter(|_| run.stop_askers.is_empty()) {
            None => {}
            Some(Closing::Until(reason)) => return self.kept_closed(id, reason, None),
            Some(Closing::Blind) => {
                run.waits_for_scan_again();
                return self.shut_tunnel(id, TunnelStatus::Reconnecting);
            }
        }
        let stop_askers = std::mem::take(&mut run.stop_askers);
        reply_all(&mut self.replies, stop_askers, &done());
        self.end_tunnel(id);
    }
}

/// By host and by tunnel, for the daemon to hold.
pub type Links = BTreeMap<HostId, Link>;
pub type Runs = BTreeMap<TunnelId, Run>;
