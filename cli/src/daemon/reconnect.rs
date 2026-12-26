//! Connections that ended by themselves come back by themselves, without ever asking anybody.
//!
//! Servers block an address that logs in too often without success. So every try waits longer than
//! the one before it, only a few logins run at the same time, and a server that wants an answer or
//! has another key than before is not tried again: the host then says what the user can do.
//!
//! A try can also bother the user without a question from ssh: a key agent opens a window for it,
//! or a `ProxyCommand` opens a page in the browser. So these end after a few times too.
//!
//! A tunnel that was open once is wanted until somebody stops it. While its connection is away it
//! stays in [`Daemon::runs`] and in the journal, and opens again with the next connection, also
//! with one that the user makes.
//!
//! Except when its own setting says that it does not reconnect. Then it waits for the user, see
//! [`Run::held`], and a host that has only such tunnels is `dropped`.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use super::directory::Directory;
use super::expose::Closing;
use super::hosts::{Run, done, failed, reply_all};
use super::{Asker, Daemon, log};
use crate::proto::reply::Error;
use crate::proto::state::{ConnectFailure, Connection, DropCause, PortUser, Refusal, TunnelStatus};
use crate::proto::{ClientKind, ForeignText, HostId, Outcome, TunnelId};
use crate::ssh::master::Failure;

/// Before the first try, the second one and so on. The last one counts for all that follow.
const PAUSES: [u64; 6] = [1, 2, 5, 10, 30, 60];

/// A connection that ends sooner has not solved anything: the pauses go on where they were.
const STABLE: Duration = Duration::from_secs(60);

const LOGINS_AT_ONCE: usize = 3;

/// A tunnel that ends the connection so often in a row, by opening, stays away: it takes the other
/// tunnels of its host along each time.
const ENDS_LIMIT: u32 = 3;

/// So often in a row, a login has got as far as a server and then waited for something on this
/// machine. Then it needs a person.
const WAITS_LIMIT: u32 = 2;

/// So many tries in a row have failed on a way with a `ProxyCommand`.
const COMMAND_LIMIT: u32 = 5;

/// How long tunnels wait for the end of what an earlier daemon has left behind. After that they
/// come back even if nobody can tell, and an old port of ours counts as taken.
const LEFTOVERS_LIMIT: Duration = Duration::from_secs(30);

/// The drop of a connection so soon after a wake or a change of the network comes from that.
const CAUSE_LIMIT: Duration = Duration::from_secs(90);

pub fn pause(attempt: u32) -> Duration {
    let place = (attempt.max(1) - 1) as usize;
    Duration::from_secs(PAUSES[place.min(PAUSES.len() - 1)])
}

/// Of a host whose connection has dropped.
pub struct Retry {
    /// The number of the next try, or of the one that runs. The first one is 1.
    attempt: u32,
    cause: DropCause,
    due: Instant,
    /// Since when it is back.
    connected: Option<Instant>,
    /// How many tries in a row have failed, and how many of the last ones with
    /// [`Failure::WaitsHere`].
    failed: u32,
    waits: u32,
}

impl Retry {
    fn new(attempt: u32, cause: DropCause, pause: Duration) -> Self {
        Self {
            attempt,
            cause,
            due: Instant::now() + pause,
            connected: None,
            failed: 0,
            waits: 0,
        }
    }

    fn connection(&self) -> Connection {
        Connection::Reconnecting {
            attempt: self.attempt,
            cause: self.cause,
        }
    }

    pub fn is_back(&mut self) {
        self.connected = Some(Instant::now());
        (self.failed, self.waits) = (0, 0);
    }
}

impl Run {
    /// Nobody waits for it: it comes back because it was open before.
    fn opens_by_itself(&self) -> bool {
        !self.new && self.open_askers.is_empty() && self.stop_askers.is_empty()
    }
}

impl Directory {
    /// The servers that a login to this host talks to. `None` while its settings are not known.
    fn servers_to(&self, id: &HostId) -> Option<BTreeSet<String>> {
        let mut found = BTreeSet::new();
        let mut names = vec![id.0.clone()];
        while let Some(name) = names.pop() {
            let entry = self.entry(&HostId(name.clone()));
            match entry.and_then(|entry| entry.settings()) {
                Some(settings) => {
                    if !found.insert(format!("{}:{}", settings.address, settings.port)) {
                        continue;
                    }
                    if settings.has_proxy_command {
                        // Most likely through the same gateway as the other ones that have one.
                        found.insert("ProxyCommand".into());
                    }
                    names.extend(settings.jump_names().map(String::from));
                }
                None if name == id.0 && !entry.is_some_and(|entry| entry.has_failed()) => {
                    return None;
                }
                None => {
                    found.insert(name);
                }
            }
        }
        Some(found)
    }
}

impl Daemon {
    /// Whether the host is on its way back, with or without a try that runs now.
    pub fn is_retrying(&self, id: &HostId) -> bool {
        let retry = self.retries.get(id);
        retry.is_some_and(|retry| retry.connected.is_none())
    }

    /// Whether there is something to bring back, or somebody who looks at the host. Not when all
    /// its tunnels wait for the user: then the connection does too.
    fn wants_back(&self, id: &HostId) -> bool {
        let shows = |client: &super::Client| {
            client.kind != ClientKind::Command && client.shows.as_ref() == Some(id)
        };
        self.has_wanted_tunnel(id)
            || self.tunnels_that_run(id).is_empty() && self.clients.values().any(shows)
    }

    /// One that was open before, that nobody has stopped, and that comes back by itself.
    pub fn has_wanted_tunnel(&self, id: &HostId) -> bool {
        let runs = |id| {
            let run = self.runs.get(id);
            run.is_some_and(|run| !run.new && !run.held)
        };
        let mut tunnels = self.state.tunnels.iter();
        tunnels.any(|tunnel| tunnel.host_id == *id && runs(&tunnel.id))
    }

    /// After the pause that is due.
    fn next_try(&mut self, id: &HostId) -> Retry {
        let earlier = self.retries.remove(id).filter(|retry| {
            let is_stable = |at: Instant| at.elapsed() >= STABLE;
            !retry.connected.is_some_and(is_stable)
        });
        let cause = match self.last_check {
            Some((when, cause)) if when.elapsed() < CAUSE_LIMIT => cause,
            _ => (earlier.as_ref()).map_or(DropCause::ConnectionLost, |retry| retry.cause),
        };
        let (failed, waits) = (earlier.as_ref()).map_or((0, 0), |it| (it.failed, it.waits));
        let attempt = earlier.map_or(1, |retry| retry.attempt.saturating_add(1));
        Retry {
            failed,
            waits,
            ..Retry::new(attempt, cause, pause(attempt))
        }
    }

    /// Of a login. What it means after the ones before it.
    pub fn count_failure(&mut self, id: &HostId, failure: Failure) -> Failure {
        let retry = self.retries.get_mut(id);
        let waits = retry.map_or(0, |retry| {
            retry.failed += 1;
            retry.waits = match failure {
                Failure::WaitsHere(_) => retry.waits + 1,
                _ => 0,
            };
            retry.waits
        });
        match failure {
            Failure::WaitsHere(text) if waits >= WAITS_LIMIT => Failure::NeedsLogin(text),
            Failure::WaitsHere(text) => Failure::Failed(ConnectFailure::Unreachable, text),
            failure => failure,
        }
    }

    /// Too often for a way with a `ProxyCommand`.
    pub fn has_failed_often(&self, id: &HostId) -> bool {
        let retry = self.retries.get(id);
        retry.is_some_and(|retry| retry.failed >= COMMAND_LIMIT)
    }

    /// For now. The host is not connected any more, and shows why.
    pub fn give_up(&mut self, id: &HostId) {
        if !self.links.contains_key(id) {
            log("a ProxyCommand has failed too often: it is not started again by itself");
            self.given_up.insert(id.clone());
        }
    }

    /// The connection of the host, or a try to bring it back, has ended without the user wanting
    /// that. It is tried again if there is a reason to, and else the host is not connected.
    pub fn lost(&mut self, id: &HostId, outcome: &Outcome) {
        let retry = self.next_try(id);
        self.let_go(id, outcome, TunnelStatus::Reconnecting, false);
        if !self.wants_back(id) {
            return self.end_link(id, self.at_rest(id), outcome);
        }
        self.host(id).connection = retry.connection();
        self.retries.insert(id.clone(), retry);
    }

    pub fn dropped(&mut self, id: &HostId) {
        log("a connection dropped");
        let error = Error::NotConnected {
            reason: ConnectFailure::Other,
        };
        self.lost(id, &failed(error, ForeignText::default()));
    }

    /// For the tunnels of the daemon before this one.
    pub fn bring_back(&mut self, id: &HostId) {
        let retry = Retry::new(1, DropCause::ConnectionLost, Duration::ZERO);
        self.host(id).connection = retry.connection();
        self.retries.insert(id.clone(), retry);
    }

    /// ssh would not close or open a port in a way that can be trusted, so its connection was
    /// closed. The other tunnels come back on a new one, at once: this is not the server's doing.
    ///
    /// `who` has pressed Stop and sees a screen. Without it nobody would be asked, and on a host
    /// that needs a login the other tunnels would stay away. A question belongs to an action that
    /// is still open, so the reply to the stop waits until the login is over.
    pub fn reconnect(&mut self, id: &HostId, who: Option<Asker>) {
        log("the connection was closed to be sure of a port, connecting again");
        let outcome = failed(Error::Other, ForeignText::default());
        self.let_go(id, &outcome, TunnelStatus::Reconnecting, true);
        self.bring_back(id);
        let connection = self.host(id).connection.clone();
        let who = who.filter(|_| !self.tunnels_that_run(id).is_empty());
        self.start_link(id, connection, vec![], who.clone());
        let link = self.links.get_mut(id).filter(|link| link.login.is_some());
        if let (Some(link), Some(who)) = (link, who) {
            self.replies.retain(|(asker, _)| *asker != who);
            link.stopper = Some(who);
        }
    }

    /// Somebody with a screen who waits for this tunnel to stop.
    pub fn stopper(&self, id: &TunnelId) -> Option<Asker> {
        let has_screen = |asker: &&Asker| {
            let client = self.clients.get(&asker.0);
            client.is_some_and(|client| client.kind != ClientKind::Command)
        };
        let askers = &self.runs.get(id)?.stop_askers;
        askers.iter().find(has_screen).cloned()
    }

    /// Everything that is due: tries to connect, and tunnels that the server refused.
    pub fn try_again(&mut self) {
        let now = Instant::now();
        let waiting: Vec<_> = (self.retries.iter())
            .filter(|(id, retry)| retry.connected.is_none() && !self.links.contains_key(*id))
            .map(|(id, retry)| (id.clone(), retry.due <= now))
            .collect();
        for (id, is_due) in waiting {
            if !self.wants_back(&id) {
                // The last tunnel was stopped meanwhile, or the last screen has gone.
                let outcome = failed(Error::Other, ForeignText::default());
                self.end_link(&id, self.at_rest(&id), &outcome);
            } else if is_due && self.may_log_in(&id) {
                log("connecting again");
                let connection = self.host(&id).connection.clone();
                self.start_link(&id, connection, vec![], None);
            }
        }
        let is_due = |run: &Run| run.is_due(now);
        let due: BTreeSet<_> = (self.state.tunnels.iter())
            .filter(|tunnel| self.runs.get(&tunnel.id).is_some_and(is_due))
            .filter(|tunnel| {
                let link = self.links.get(&tunnel.host_id);
                link.is_some_and(|link| link.is_connected())
            })
            .map(|tunnel| tunnel.host_id.clone())
            .collect();
        due.iter().for_each(|id| self.send_waiting_tunnels(id));
    }

    /// When [`Daemon::try_again`] has something to do. What is late already waits for something
    /// else, and that comes as an event.
    pub fn next_try_due(&self) -> Option<Instant> {
        let now = Instant::now();
        let hosts = (self.retries.values())
            .filter(|retry| retry.connected.is_none())
            .map(|retry| retry.due);
        let tunnels = self.runs.values().filter(|run| !run.held);
        let tunnels = tunnels.filter_map(|run| run.due);
        hosts.chain(tunnels).filter(|due| *due > now).min()
    }

    /// Few at the same time, and only one for each server on the way: a jump host sees every
    /// login of the hosts behind it.
    fn may_log_in(&mut self, id: &HostId) -> bool {
        if (self.leftovers_since).is_some_and(|since| since.elapsed() < LEFTOVERS_LIMIT) {
            return false;
        }
        let logging_in = self.links.iter().filter(|(_, link)| !link.is_connected());
        let logging_in: Vec<_> = logging_in.map(|(id, _)| id).collect();
        if logging_in.is_empty() {
            return true;
        }
        let servers = self.directory.servers_to(id);
        let is_free = |other: &&HostId| match (&servers, self.directory.servers_to(other)) {
            (Some(ours), Some(theirs)) => ours.is_disjoint(&theirs),
            // Nobody can tell yet.
            _ => false,
        };
        let is_free = logging_in.len() < LOGINS_AT_ONCE && logging_in.iter().all(is_free);
        if servers.is_none() {
            self.read_settings();
        }
        is_free
    }

    /// Whether a refused tunnel is tried again, because nobody has asked for it just now. After a
    /// drop, the server can hold our own port until it notices, and where it cannot be scanned
    /// nobody can tell that. The agreed program and `open_to` stay as they were.
    pub fn is_tried_again(
        &mut self,
        id: &TunnelId,
        reason: &Refusal,
        connection_ended: bool,
    ) -> bool {
        let by_itself = |run: &&mut Run| run.opens_by_itself();
        let Some(run) = self.runs.get_mut(id).filter(by_itself) else {
            return false;
        };
        let taken = matches!(
            reason,
            Refusal::Other
                | Refusal::ServerPortTaken {
                    used_by: PortUser::Program { .. }
                }
        );
        if !connection_ended && !(taken && run.watch.is_some()) {
            return false;
        }
        if connection_ended {
            run.ended += 1;
            if run.ended >= ENDS_LIMIT {
                log("a tunnel ends its connection each time: it is not tried again");
                return false;
            }
        }
        run.tries = run.tries.saturating_add(1);
        run.due = Some(Instant::now() + pause(run.tries));
        run.sent = false;
        self.shut_tunnel(id, TunnelStatus::Reconnecting);
        true
    }

    /// After a wake or on another network, the pauses start again from the first one.
    pub fn start_pauses_again(&mut self, cause: DropCause) {
        for id in std::mem::take(&mut self.given_up) {
            if self.knows(&id) && self.wants_back(&id) {
                self.bring_back(&id);
                self.shows_reconnecting(&id);
            }
        }
        let mut changed = Vec::new();
        for (id, retry) in &mut self.retries {
            (retry.attempt, retry.failed) = (1, 0);
            if retry.connected.is_none() {
                retry.cause = cause;
                retry.due = Instant::now() + pause(1);
                changed.push((id.clone(), retry.connection()));
            }
        }
        for (id, connection) in changed {
            let host = self.host(&id);
            if matches!(host.connection, Connection::Reconnecting { .. }) {
                host.connection = connection;
            }
        }
        for run in self.runs.values_mut() {
            run.ended = 0;
            if run.due.is_some() {
                run.tries = 1;
                run.due = Some(Instant::now() + pause(1));
            }
        }
    }

    /// For the tunnels that come back with their host.
    fn shows_reconnecting(&mut self, id: &HostId) {
        for tunnel in self.tunnels_that_run(id) {
            if self.runs.get(&tunnel).is_some_and(|run| !run.held) {
                self.shut_tunnel(&tunnel, TunnelStatus::Reconnecting);
            }
        }
    }

    /// The user has changed whether this tunnel reconnects. An open one stays as it is.
    pub fn reconnect_changed(&mut self, id: &TunnelId, reconnects: bool) {
        let Some(tunnel) = self.tunnel(id).cloned() else {
            return;
        };
        let opens_to_anyone = tunnel.asks_for_anyone();
        let host_id = tunnel.host_id;
        let Some(run) = self.runs.get_mut(id) else {
            return;
        };
        if !reconnects {
            // On its way back right now, and nobody waits for it.
            if tunnel.status == TunnelStatus::Reconnecting && !run.sent && !run.starting {
                (run.held, run.due) = (true, None);
                run.watch.iter_mut().for_each(|w| w.waits_for_scan = false);
                self.shut_tunnel(id, TunnelStatus::Stopped);
            }
        } else if opens_to_anyone {
            // A setting opens nothing to anyone: it stays stopped until the user starts it, or
            // connects its host.
        } else if std::mem::take(&mut run.held) {
            if self.host(&host_id).connection == Connection::Dropped {
                self.bring_back(&host_id);
            }
            // Else the host needs the user, and says why.
            if self.links.contains_key(&host_id) || self.is_retrying(&host_id) {
                self.shut_tunnel(id, TunnelStatus::Reconnecting);
            }
        }
    }

    /// Everybody who waited for something from the connection hears that it is gone. A tunnel that
    /// was open before gets this status and stays wanted, the others leave. With `keeps_new` it
    /// was the daemon itself that closed the connection, so every tunnel comes back.
    pub fn let_go(
        &mut self,
        id: &HostId,
        outcome: &Outcome,
        status: TunnelStatus,
        keeps_new: bool,
    ) {
        let host = self.host(id);
        host.scan = crate::proto::state::Scan::NotScanned;
        host.touch_key = None;
        if let Some(mut link) = self.links.remove(id) {
            // Before its questions are dropped: see `Helper`.
            if link.login.is_some() {
                link.master.begin_close();
            }
            // Its port is closed. Only the reply had to wait.
            let stopper = link.stopper.take().map(|asker| (asker, done()));
            self.replies.extend(stopper);
            for askers in link.waiting() {
                reply_all(&mut self.replies, askers, outcome);
            }
        }
        for tunnel in self.tunnels_that_run(id) {
            let reconnects = self.tunnel(&tunnel).is_some_and(|it| it.auto_reconnect);
            let Some(run) = self.runs.get_mut(&tunnel) else {
                continue;
            };
            let why = run.watch.as_ref().and_then(|watch| watch.closing.as_ref());
            let is_closing = matches!(why, Some(Closing::Until(_)));
            if !run.stop_askers.is_empty() || is_closing {
                // Its port is closed, together with the connection.
                self.closed(&tunnel);
                continue;
            }
            (run.sent, run.tries, run.due) = (false, 0, None);
            if let Some(watch) = &mut run.watch {
                // It was being closed as long as no scan can tell. The next try finds that out.
                (watch.waits_for_scan, watch.closing) = (false, None);
            }
            if keeps_new && run.new {
                self.shut_tunnel(&tunnel, TunnelStatus::Opening);
                continue;
            }
            if !keeps_new {
                let askers = std::mem::take(&mut run.open_askers);
                reply_all(&mut self.replies, askers, outcome);
            }
            run.held |= !run.new && !keeps_new && !run.starting && !reconnects;
            let status = match run.held {
                true => TunnelStatus::Stopped,
                false => status.clone(),
            };
            match run.new {
                true => self.end_tunnel(&tunnel),
                false => self.shut_tunnel(&tunnel, status),
            }
        }
    }
}
