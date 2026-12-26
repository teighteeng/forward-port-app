//! The daemon ends and the next one goes on with its connections: for a newer build, or because
//! the parent of this one is gone.
//!
//! A port that is half open or half closed at that moment would cost its whole connection, because
//! the next daemon cannot know what it is. So nothing new starts first, and what runs has a few
//! seconds to end. And while a user is asked for a login, the handover waits, or their answer would
//! go nowhere.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::claim::Claim;
use super::hosts::{CANCELLED, Link, Run, failed};
use super::outbox::{LAST_WORDS, Outbox};
use super::{Asker, Daemon, End, log, parent};
use crate::proto::action::Action;
use crate::proto::state::TunnelStatus;
use crate::proto::{
    ClientId, ClosingReason, DaemonMessage, ForeignText, Hello, PROTOCOL, TunnelId, Verdict,
    Welcome,
};

/// For what runs to end. A client waits 5 seconds for its welcome.
const DRAIN_LIMIT: Duration = Duration::from_secs(4);

#[derive(Default)]
pub struct Handover {
    /// In the order they came. They are no clients: they get a verdict and nothing else.
    newer: Vec<Newer>,
    parent_is_gone: bool,
    /// Since when nothing new starts.
    since: Option<Instant>,
    /// Came meanwhile, in case the newer clients leave again.
    held: Vec<(Action, Asker)>,
    /// Hosts that are being disconnected.
    pub disconnecting: usize,
}

struct Newer {
    id: ClientId,
    build: u64,
    outbox: Arc<Outbox>,
    /// Knows that a login is open.
    waits: bool,
}

impl Newer {
    fn welcome(&self, verdict: Verdict) {
        self.outbox.send(&DaemonMessage::Welcome(Welcome {
            protocol: PROTOCOL,
            build: crate::build_number(),
            client_id: self.id.clone(),
            verdict,
        }));
    }
}

impl Run {
    /// Its port opens or closes, or somebody waits for that.
    fn is_changing(&self, status: Option<&TunnelStatus>) -> bool {
        let is_closing = (self.watch.as_ref()).is_some_and(|watch| watch.closing.is_some());
        !self.open_askers.is_empty()
            || !self.stop_askers.is_empty()
            || is_closing
            || self.sent && status != Some(&TunnelStatus::Open)
    }
}

impl Daemon {
    pub fn wants_to_take_over(&mut self, id: ClientId, hello: &Hello, outbox: Arc<Outbox>) {
        log(&format!("build {} wants to take over", hello.build));
        self.handover.newer.push(Newer {
            id,
            build: hello.build,
            outbox,
            waits: false,
        });
    }

    /// It has left.
    pub fn no_takeover(&mut self, id: &ClientId) {
        self.handover.newer.retain(|newer| newer.id != *id);
    }

    pub fn parent_is_gone(&mut self) {
        log("the parent is gone: handing over to a new daemon");
        self.handover.parent_is_gone = true;
    }

    /// Nothing new may start now.
    pub fn is_handing_over(&self) -> bool {
        self.handover.since.is_some()
    }

    pub fn drain_ends(&self) -> Option<Instant> {
        self.handover.since.map(|since| since + DRAIN_LIMIT)
    }

    /// Whether this one waits until it is clear who goes on. A stop is never late: it only closes
    /// something.
    pub fn hold(&mut self, action: Action, asker: Asker) -> Option<(Action, Asker)> {
        let starts_something = matches!(
            action,
            Action::Connect { .. }
                | Action::Forward { .. }
                | Action::Expose { .. }
                | Action::Start { .. }
                | Action::ChangePort { .. }
                | Action::AllowAnyone { .. }
                | Action::AddHost { .. }
        );
        if self.is_handing_over() && starts_something {
            self.handover.held.push((action, asker));
            return None;
        }
        Some((action, asker))
    }

    /// What waits and would open something that this one closes is over: the user has asked for the
    /// end of it later. Else the port would open after the stop was answered.
    pub fn drop_held(&mut self, stop: &Action) {
        let (all, host, tunnel) = match stop {
            Action::StopAll => (true, None, None),
            Action::Disconnect { host_id } => (false, Some(host_id), None),
            Action::Stop { tunnel_id } => (false, None, Some(tunnel_id)),
            _ => return,
        };
        let host_of = |id: &TunnelId| {
            let tunnel = self.state.tunnels.iter().find(|tunnel| tunnel.id == *id);
            tunnel.map(|tunnel| &tunnel.host_id)
        };
        let is_over = |(held, _): &mut (Action, Asker)| match &*held {
            Action::Connect { host_id }
            | Action::Forward { host_id, .. }
            | Action::Expose { host_id, .. } => all || host == Some(host_id),
            Action::Start { tunnel_id }
            | Action::ChangePort { tunnel_id, .. }
            | Action::AllowAnyone { tunnel_id, .. } => {
                all || tunnel == Some(tunnel_id) || host.is_some() && host == host_of(tunnel_id)
            }
            _ => false,
        };
        let over: Vec<_> = self.handover.held.extract_if(.., is_over).collect();
        for (_, asker) in over {
            self.reply(asker, failed(CANCELLED, ForeignText::default()));
        }
    }

    /// The next step, after every event. The end, when the next daemon can go on.
    pub fn hand_over(&mut self, claim: &Claim) -> Option<End> {
        if self.handover.newer.is_empty() && !self.handover.parent_is_gone {
            self.go_on();
            return None;
        }
        if self.links.values().any(Link::asks_somebody) {
            self.go_on();
            for newer in &mut self.handover.newer {
                if !std::mem::replace(&mut newer.waits, true) {
                    log("a login is open: the newer build waits");
                    newer.welcome(Verdict::HandoverWaiting);
                }
            }
            return None;
        }
        let since = *self.handover.since.get_or_insert_with(Instant::now);
        if self.is_busy() {
            if since.elapsed() < DRAIN_LIMIT {
                return None;
            }
            log("something still opens or closes: its connection ends with this daemon");
        }
        self.end_for_the_next(claim)
    }

    /// No handover for now.
    fn go_on(&mut self) {
        if self.handover.since.take().is_some() {
            for (action, asker) in std::mem::take(&mut self.handover.held) {
                self.act(action, asker);
            }
        }
    }

    fn is_busy(&self) -> bool {
        let status = |id: &TunnelId| {
            let tunnel = self.state.tunnels.iter().find(|tunnel| tunnel.id == *id);
            tunnel.map(|tunnel| &tunnel.status)
        };
        self.handover.disconnecting > 0
            || (self.runs.iter()).any(|(id, run)| run.is_changing(status(id)))
            || (self.links.values()).any(|link| !link.is_connected() && !link.askers.is_empty())
    }

    fn end_for_the_next(&mut self, claim: &Claim) -> Option<End> {
        let mut newer = std::mem::take(&mut self.handover.newer);
        // Else the newest one would take over once more. The first of several that are the same.
        let newest = newer.iter().map(|newer| newer.build).max();
        let place = newer.iter().position(|newer| Some(newer.build) == newest);
        let Some(next) = place.map(|place| newer.remove(place)) else {
            return self.replace_itself(claim);
        };
        // First, so that nobody can find this daemon again.
        claim.remove_socket();
        log(&format!("handing over to build {}", next.build));
        next.welcome(Verdict::HandingOver);
        next.outbox.close();
        for other in &newer {
            other.outbox.end(ClosingReason::Handover);
        }
        // Else the others see only a connection that ends, and take it for a crash.
        let deadline = Instant::now() + LAST_WORDS;
        for newer in newer.iter().chain([&next]) {
            newer.outbox.wait_done(deadline);
        }
        Some(End::Handover)
    }

    fn replace_itself(&mut self, claim: &Claim) -> Option<End> {
        if !self.program.exists() {
            log("there is no program to start: going on without a parent");
            self.handover.parent_is_gone = false;
            self.go_on();
            return None;
        }
        // First, or the new one would find this one and end.
        claim.remove_socket();
        match parent::start_daemon(&self.program, &self.paths) {
            Ok(()) => Some(End::WithoutParent),
            Err(e) => {
                log(&format!("cannot start a new daemon: {e}"));
                Some(End::Stopping)
            }
        }
    }
}
