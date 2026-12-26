//! Ports of this machine on a server: what the user asks for, what the scans say about who can
//! connect, and what happens when another program takes the local port. The steps on the server
//! are in [`probe`].
//!
//! [`probe`]: super::probe

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Instant;

use super::hosts::{PUBLIC_CHECK, Probe, Run, done, failed, reply_all, shut};
use super::journal::Exposed;
use super::link::{Job, Spec};
use super::probe::{Behind, Expose, Forwarded, Here};
use super::saved::shown;
use super::{Asker, Daemon, log};
use crate::proto::action::{OpenTo, ShownProgram};
use crate::proto::reply::{Error, cannot_look};
use crate::proto::state::{
    ClosedReason, Direction, PortUser, Refusal, Scan, Tunnel, TunnelStatus, WhoCanConnect,
};
use crate::proto::{ForeignText, HostId, Label, Outcome, TunnelId};
use crate::scan::{addresses, is_complete_for, who_still_can};
use crate::ssh::master::Master;

/// What the daemon remembers of an expose while it runs.
#[derive(Default)]
pub struct Watch {
    /// Shared with the thread that opens it.
    pub stopped: Arc<AtomicBool>,
    /// When its port was open. Scans that started before say nothing about it.
    since: Option<Instant>,
    /// The port on this connection, once it is open.
    pub forwarded: Option<Arc<Forwarded>>,
    /// Where the port listens on the server. Empty until a scan has shown it.
    pub ours: Vec<Label>,
    /// Where it leads, see [`Here`].
    address: Option<IpAddr>,
    /// The program that the user exposed. Missing until one is there.
    pub behind: Option<Behind>,
    /// Without a name: the port was free in between, so it can be another program now.
    was_gone: bool,
    /// The last scan had no name for a program that had one.
    is_unsure: bool,
    /// It did not open because no scan could tell which program has the port, and waits for one
    /// that can.
    pub waits_for_scan: bool,
    /// It comes from an earlier daemon and no scan of the server has ended since. Until then,
    /// nobody knows whether a change of the program is a reason to close it.
    is_adopted: bool,
    /// Why it is being closed, when nobody has asked for that.
    pub closing: Option<Closing>,
    /// How many scans in a row could not tell which program has the port, and when the first of
    /// them started.
    blind: Option<(u32, Instant)>,
}

/// Of a port that is open to anyone.
pub enum Closing {
    /// Until the user chooses.
    Until(ClosedReason),
    /// Until a scan can tell again which program has the local port.
    Blind,
}

/// So many scans in a row, at the pace for such ports. One that fails can be a bad moment, but
/// with a port that is open for ever nobody would notice another program.
const BLIND_LIMIT: u32 = 3;

impl Watch {
    fn new(behind: Option<Behind>) -> Self {
        Self {
            behind,
            ..Self::default()
        }
    }

    /// Of a port that an earlier daemon has opened.
    pub fn adopted(expose: Exposed, address: Option<IpAddr>, forwarded: Arc<Forwarded>) -> Self {
        Self {
            since: Some(Instant::now()),
            forwarded: Some(forwarded),
            ours: expose.ours,
            address,
            // Nobody has looked meanwhile. Without a name, it can be another program now.
            was_gone: (expose.behind.as_ref()).is_some_and(|behind| behind.program.is_none()),
            behind: expose.behind,
            is_adopted: true,
            ..Self::default()
        }
    }

    /// The thread of the connection can be busy with another expose for a long time, and until
    /// then the port would stay open. It still has to confirm that the port is closed.
    pub fn cancel_at_once(&self, master: &Arc<Master>) {
        let Some(forwarded) = self.forwarded.clone() else {
            return;
        };
        let master = master.clone();
        // Without this thread, it only takes longer.
        let _ = thread::Builder::new().spawn(move || forwarded.cancel(&master));
    }

    /// For a port that the scan right after it opened did not show. One that is cut off can have
    /// only the row of another program with the same port, which would then count as ours.
    fn find_ours(&mut self, scan: &Scan, server_port: u16) {
        if self.ours.is_empty() && is_complete_for(scan, server_port) {
            self.ours = addresses(scan, server_port);
        }
    }

    /// Without a name, only that nothing had the port for a while is a sign.
    pub fn may_be_another(&self) -> bool {
        self.was_gone && self.has_no_name()
    }

    /// The user has agreed to one program, and only that one may be reached by anyone.
    pub fn is_for_one(&self) -> bool {
        (self.behind.as_ref()).is_some_and(|behind| behind.program.is_some())
    }

    fn has_no_name(&self) -> bool {
        (self.behind.as_ref()).is_some_and(|behind| behind.program.is_none())
    }

    /// What the scans before this moment said does not count any more.
    pub fn doubt(&mut self) {
        self.since = self.since.map(|_| Instant::now());
    }

    /// Of a port that is open to anyone for one program. Whether that has to end, because one scan
    /// more could not tell which program is there.
    fn is_blind_too_long(&mut self, scan_started: Option<Instant>) -> bool {
        let started = scan_started.unwrap_or_else(Instant::now);
        let (count, first) = self.blind.get_or_insert((0, started));
        *count += 1;
        // The user can ask for more scans in between.
        *count >= BLIND_LIMIT && started - *first >= PUBLIC_CHECK * (BLIND_LIMIT - 1)
    }

    /// Whether a scan can say something about the open port.
    fn counts(&self, scan_started: Option<Instant>) -> bool {
        self.closing.is_none() && self.since.is_some_and(|since| scan_started > Some(since))
    }
}

/// `None` for a forward.
pub fn who(tunnel: &Tunnel) -> Option<WhoCanConnect> {
    match tunnel.direction {
        Direction::Forward => None,
        Direction::Expose {
            who_can_connect, ..
        } => Some(who_can_connect),
    }
}

/// Nothing for a forward.
pub fn set_who(tunnel: &mut Tunnel, who: WhoCanConnect) {
    if let Direction::Expose {
        who_can_connect, ..
    } = &mut tunnel.direction
    {
        *who_can_connect = who;
    }
}

/// Shows the program that is there now, and the one that the user exposed if that is another.
fn show_program(tunnel: &mut Tunnel, exposed: Option<&Behind>, now: &Behind) {
    let exposed = exposed.filter(|exposed| *exposed != now);
    tunnel.program = now.program.clone();
    tunnel.program_before = exposed.and_then(|exposed| exposed.program.clone());
}

impl Daemon {
    // Actions

    pub fn expose(
        &mut self,
        host_id: HostId,
        (local_port, server_port): (u16, u16),
        open_to: OpenTo,
        program: Option<ShownProgram>,
        asker: Asker,
    ) {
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
        if let Some(reason) = self.exposed_by_tunnel(&host_id, server_port, None) {
            let error = Error::Refused {
                reason,
                tunnel_id: None,
            };
            return self.reply(asker, refuse(error));
        }
        // One that was closed again is what the user answers with this.
        self.state.tunnels.retain(|tunnel| {
            let ports = (tunnel.local_port, tunnel.server_port);
            tunnel.saved
                || tunnel.host_id != host_id
                || ports != (local_port, server_port)
                || !matches!(tunnel.direction, Direction::Expose { .. })
                || !matches!(tunnel.status, TunnelStatus::Closed { .. })
        });
        let direction = Direction::Expose {
            asked_for: open_to,
            who_can_connect: WhoCanConnect::Nobody,
        };
        let id = self.add_tunnel(host_id, direction, local_port, server_port);
        let program = program.filter(|_| open_to == OpenTo::Anyone);
        self.run_tunnel(id, true, program.map(Behind::from), asker);
    }

    /// Also remembered for the next time it opens.
    pub fn allow_anyone(&mut self, id: TunnelId, program: Option<ShownProgram>, asker: Asker) {
        let refuse = |error| failed(error, ForeignText::default());
        let Some(tunnel) = self.tunnel(&id).cloned() else {
            return self.reply(asker, refuse(Error::NotFound));
        };
        let host_id = tunnel.host_id.clone();
        if !matches!(tunnel.status, TunnelStatus::Closed { .. }) || self.runs.contains_key(&id) {
            return self.reply(asker, refuse(Error::NotPossible));
        }
        if let Some(error) = self.login_elsewhere(&host_id, &asker.0) {
            return self.reply(asker, refuse(error));
        }
        if let Some(reason) = self.port_of_another(&tunnel) {
            let tunnel_id = Some(id);
            return self.reply(asker, refuse(Error::Refused { reason, tunnel_id }));
        }
        // The list of ports can be newer than what the tunnel shows.
        let scan = &self.state.local_scan;
        let is_listed = |name: &Option<Label>| {
            let listed = Here::look_first(scan, tunnel.local_port, None).behind;
            listed.is_some_and(|listed| listed.program == *name)
        };
        if let (Some(program), Some(now)) = (&program, &tunnel.program)
            && program.name.as_ref() != Some(now)
            && !is_listed(&program.name)
        {
            self.scan_this_machine(None);
            let reason = ClosedReason::ProgramChanged;
            let tunnel_id = Some(id);
            return self.reply(asker, refuse(Error::Closed { reason, tunnel_id }));
        }
        let program = program.map(Behind::from);
        let seen = Tunnel {
            program: (program.as_ref()).map_or(tunnel.program.clone(), |it| it.program.clone()),
            program_before: None,
            ..tunnel.clone()
        };
        if let Err(error) = self.save_agreement(&seen) {
            return self.reply(asker, refuse(error));
        }
        let seen = program.or_else(|| shown(&seen));
        if let Some(tunnel) = self.tunnel(&id)
            && let Direction::Expose { asked_for, .. } = &mut tunnel.direction
        {
            *asked_for = OpenTo::Anyone;
            // It counts for the program that the user sees. If yet another one has the port by
            // now, it is asked again.
            tunnel.program_before = None;
        }
        self.run_tunnel(id, false, seen, asker);
    }

    /// A tunnel, `but` not this one, that has this port of the server.
    pub fn exposed_by_tunnel(
        &self,
        host_id: &HostId,
        server_port: u16,
        but: Option<&TunnelId>,
    ) -> Option<Refusal> {
        let user = self.state.tunnels.iter().find(|tunnel| {
            Some(&tunnel.id) != but
                && matches!(tunnel.direction, Direction::Expose { .. })
                && tunnel.host_id == *host_id
                && tunnel.server_port == server_port
                && self.runs.contains_key(&tunnel.id)
        })?;
        Some(Refusal::ServerPortTaken {
            used_by: PortUser::Tunnel {
                tunnel_id: user.id.clone(),
            },
        })
    }

    /// The job and what to remember for an expose that is about to run, for the program that the
    /// user has agreed to.
    pub fn plan_expose(tunnel: &Tunnel, open_to: OpenTo, behind: Option<Behind>) -> (Spec, Watch) {
        let watch = Watch::new(behind);
        let spec = Expose {
            local_port: tunnel.local_port,
            server_port: tunnel.server_port,
            open_to,
            behind: None,
            waits_for_release: false,
            has_to_see: false,
            stopped: watch.stopped.clone(),
        };
        (Spec::Expose(spec), watch)
    }

    // Reports

    pub fn probe_opened(&mut self, host_id: &HostId, server_port: u16) {
        if let Some(link) = self.links.get_mut(host_id) {
            link.probe = Some(Probe {
                server_port,
                closed: None,
            });
        }
    }

    pub fn probe_closed(&mut self, host_id: &HostId) {
        let link = self.links.get_mut(host_id);
        if let Some(probe) = link.and_then(|link| link.probe.as_mut()) {
            probe.closed = Some(Instant::now());
        }
    }

    pub fn unchecked(&mut self, id: &TunnelId, forwarded: Arc<Forwarded>) {
        let Some(host_id) = self.tunnel(id).map(|tunnel| tunnel.host_id.clone()) else {
            return;
        };
        let Some(run) = self.runs.get_mut(id) else {
            return;
        };
        if let Some(watch) = &mut run.watch {
            watch.forwarded = Some(forwarded);
            // The stop came before anybody knew that it was open.
            let link = self.links.get(&host_id);
            if let Some(link) = link.filter(|_| !run.stop_askers.is_empty()) {
                watch.cancel_at_once(&link.master);
            }
        }
        // It was open, so whatever comes now belongs in the list.
        run.new = false;
        if let Some(tunnel) = self.tunnel(id) {
            tunnel.status = TunnelStatus::Checking;
            set_who(tunnel, WhoCanConnect::NotConfirmed);
        }
    }

    pub fn exposed(
        &mut self,
        id: &TunnelId,
        now: WhoCanConnect,
        here: Here,
        ours: Vec<Label>,
        since: Instant,
    ) {
        let Some(run) = self.runs.get_mut(id) else {
            return;
        };
        run.is_open();
        let Some(watch) = &mut run.watch else { return };
        watch.since = Some(since);
        watch.address = here.address;
        watch.ours = ours;
        (watch.is_unsure, watch.blind) = (false, None);
        if watch.behind.is_none() {
            watch.behind.clone_from(&here.behind);
        }
        let exposed = watch.behind.clone();
        let outcome = Outcome::Done {
            tunnel_id: Some(id.clone()),
            host_id: None,
        };
        let askers = std::mem::take(&mut run.open_askers);
        reply_all(&mut self.replies, askers, &outcome);
        if let Some(tunnel) = self.tunnel(id) {
            tunnel.status = TunnelStatus::Open;
            tunnel.answering = here.answering;
            set_who(tunnel, now);
            if let Some(now) = &here.behind {
                show_program(tunnel, exposed.as_ref(), now);
            }
        }
        self.scan_what_is_due();
    }

    /// Closed until the user chooses, or gone when it never was open.
    pub fn kept_closed(&mut self, id: &TunnelId, reason: ClosedReason, here: Option<Here>) {
        let Some(run) = self.runs.remove(id) else {
            return;
        };
        log("an exposed port stays closed until the user chooses");
        if reason == ClosedReason::ProgramChanged {
            // The list of ports still shows the one from before.
            self.scan_this_machine(None);
        }
        let leaves = !run.stop_askers.is_empty() || run.new;
        reply_all(&mut self.replies, run.stop_askers, &done());
        let error = Error::Closed {
            reason: reason.clone(),
            tunnel_id: (!leaves).then(|| id.clone()),
        };
        let outcome = failed(error, ForeignText::default());
        reply_all(&mut self.replies, run.open_askers, &outcome);
        if leaves {
            return self.end_tunnel(id);
        }
        let exposed = run.watch.and_then(|watch| watch.behind);
        if let Some(tunnel) = self.tunnel(id) {
            shut(tunnel, TunnelStatus::Closed { reason });
            if let Some(now) = here.and_then(|here| here.behind) {
                show_program(tunnel, exposed.as_ref(), &now);
            }
        }
    }

    /// Its port did not open to anyone, because it could have been for another program than the
    /// agreed one. Who has asked for it hears that. One that comes back by itself waits: the
    /// first scan that can tell opens it, or shows that it is another program.
    pub fn no_scan_can_tell(&mut self, id: &TunnelId) {
        if !self.is_tried_again(id, &Refusal::Other, false) {
            let port = self.tunnel(id).map_or(0, |tunnel| tunnel.local_port);
            return self.refused(id, Refusal::Other, cannot_look(port));
        }
        let run = self.runs.get_mut(id);
        let Some(run) = run else { return };
        if let Some(watch) = &mut run.watch {
            watch.waits_for_scan = true;
        }
        // It can have been one bad moment. If not, the next scans come at their pace.
        if run.tries <= 1 {
            self.scan_this_machine(None);
        }
    }

    // Scans

    /// What a scan of the server says about who can connect. It takes our own ports out of it,
    /// and leaves other programs that have the same port on another address. Whether it was the
    /// first one for an adopted port, so that this machine is worth a look now.
    pub fn look_at_exposed(
        &mut self,
        id: &HostId,
        scan: &mut Scan,
        started: Option<Instant>,
    ) -> bool {
        let mut is_first = false;
        // Without addresses, the whole port.
        let mut ours: BTreeMap<u16, Vec<Label>> = BTreeMap::new();
        let probe = self.links.get(id).and_then(|link| link.probe.as_ref());
        let probe = probe.filter(|probe| probe.closed.is_none() || started < probe.closed);
        ours.extend(probe.map(|probe| (probe.server_port, vec![])));
        for tunnel in &mut self.state.tunnels {
            let Some(watch) = watch_of(&mut self.runs, &tunnel.id) else {
                continue;
            };
            if tunnel.host_id != *id {
                continue;
            }
            // The last scan counts and no earlier one, also when it could not tell.
            if tunnel.status == TunnelStatus::Open && watch.counts(started) {
                is_first |= std::mem::take(&mut watch.is_adopted);
                watch.find_ours(scan, tunnel.server_port);
                set_who(tunnel, who_still_can(scan, tunnel.server_port, &watch.ours));
            }
            if who(tunnel) != Some(WhoCanConnect::Nobody) {
                ours.insert(tunnel.server_port, watch.ours.clone());
            }
        }
        if let Scan::Done { ports, .. } = scan {
            ports.retain_mut(|row| {
                let Some(ours) = ours.get(&row.port) else {
                    return true;
                };
                row.addresses.retain(|address| !ours.contains(address));
                !ours.is_empty() && !row.addresses.is_empty()
            });
        }
        is_first
    }

    /// What a scan of this machine says about the programs behind the open exposes. Whether it is
    /// worth to scan again at once.
    pub fn look_behind_exposed(&mut self, scan: &Scan, started: Option<Instant>) -> bool {
        let mut is_unsure = false;
        let mut to_close = Vec::new();
        for tunnel in &mut self.state.tunnels {
            let Some(run) = self.runs.get_mut(&tunnel.id) else {
                continue;
            };
            let Some(watch) = &mut run.watch else {
                continue;
            };
            if !run.sent {
                // It opens again when its connection is back, for the same program only.
                let before = watch.behind.as_ref();
                let here = Here::look(scan, tunnel.local_port, watch.address, before);
                let is_gone = here.behind.is_none() && matches!(scan, Scan::Done { .. });
                watch.was_gone |= is_gone && watch.has_no_name();
                if watch.waits_for_scan {
                    let here = Here::look_first(scan, tunnel.local_port, watch.behind.as_ref());
                    watch.waits_for_scan = here.is_blind();
                    if !watch.waits_for_scan {
                        // Now, and not only after the pause.
                        run.due = None;
                    }
                }
                continue;
            }
            if tunnel.status != TunnelStatus::Open || !watch.counts(started) || watch.is_adopted {
                continue;
            }
            let before = watch.behind.as_ref();
            let here = Here::look(scan, tunnel.local_port, watch.address, before);
            tunnel.answering = here.answering;
            let here_is_blind = here.is_blind();
            let Some(now) = here.behind else {
                let has_no_name = before.is_some_and(|before| before.program.is_none());
                // Also when the tool may have missed it: another one can have come meanwhile.
                watch.was_gone |= has_no_name && matches!(scan, Scan::Done { .. });
                let is_public = who(tunnel).is_some_and(WhoCanConnect::maybe_anyone);
                if !here_is_blind || !is_public || !watch.is_for_one() {
                    watch.blind = None;
                } else if watch.is_blind_too_long(started) {
                    log("no scan can tell which program has a port that is open to anyone");
                    watch.closing = Some(Closing::Blind);
                    to_close.push((tunnel.host_id.clone(), tunnel.id.clone()));
                }
                continue;
            };
            watch.blind = None;
            let Some(before) = before else {
                // The first one ever: there was none when the user opened the port.
                show_program(tunnel, None, &now);
                watch.behind = Some(now);
                continue;
            };
            let lost_name = before.program.is_some() && now.program.is_none();
            if lost_name && !watch.is_unsure {
                // A scan can miss the name of a program that starts at that moment.
                watch.is_unsure = true;
                is_unsure = true;
                continue;
            }
            watch.is_unsure = false;
            let is_other = *before != now || watch.was_gone;
            show_program(tunnel, Some(before), &now);
            watch.was_gone = false;
            if is_other && who(tunnel).is_some_and(WhoCanConnect::maybe_anyone) {
                log("another program has a port that is open to anyone");
                watch.closing = Some(Closing::Until(ClosedReason::ProgramChanged));
                to_close.push((tunnel.host_id.clone(), tunnel.id.clone()));
            }
        }
        if !to_close.is_empty() {
            log("closing it");
            self.write_journal();
        }
        for (host_id, tunnel) in to_close {
            if let Some(link) = self.links.get(&host_id) {
                if let Some(watch) = watch_of(&mut self.runs, &tunnel) {
                    watch.cancel_at_once(&link.master);
                }
                let _ = link.jobs.send(Job::Close { tunnel });
            }
        }
        is_unsure
    }

    /// This machine is scanned for them, also without a screen.
    pub fn exposes_something(&self) -> bool {
        self.runs.values().any(|run| run.watch.is_some())
    }

    /// Whether another program could get a port that is open to anyone, or that opens to anyone
    /// again with its connection.
    pub fn exposes_to_anyone(&self) -> bool {
        self.state.tunnels.iter().any(|tunnel| {
            let is_asked = matches!(
                tunnel.direction,
                Direction::Expose {
                    asked_for: OpenTo::Anyone,
                    ..
                }
            );
            is_asked && self.runs.contains_key(&tunnel.id)
                || who(tunnel).is_some_and(WhoCanConnect::maybe_anyone)
        })
    }
}

fn watch_of<'a>(runs: &'a mut super::hosts::Runs, id: &TunnelId) -> Option<&'a mut Watch> {
    runs.get_mut(id)
        .and_then(|run: &mut Run| run.watch.as_mut())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::state::ListeningPort;

    #[test]
    fn a_scan_that_is_cut_off_never_says_which_address_is_ours() {
        let row = |program: &str, address: &str| ListeningPort {
            port: 3000,
            addresses: vec![address.into()],
            program: Some(program.into()),
            usually: None,
            system: false,
            not_reached: false,
        };
        let full = Scan::done(0, vec![row("nginx", "127.0.0.1"), row("sshd", "::")]);
        let mut cut = full.clone();
        let Scan::Done {
            ports,
            ports_left_out,
            ..
        } = &mut cut
        else {
            panic!("not done");
        };
        ports.truncate(1);
        *ports_left_out = 1;

        let mut watch = Watch::default();
        watch.find_ours(&cut, 3000);
        assert!(watch.ours.is_empty());
        let who = |scan, watch: &Watch| who_still_can(scan, 3000, &watch.ours);
        assert_eq!(who(&cut, &watch), WhoCanConnect::NotConfirmed);
        watch.find_ours(&full, 3000);
        assert_eq!(who(&full, &watch), WhoCanConnect::Anyone);
        // Known once, it stays.
        watch.find_ours(&Scan::done(0, vec![row("sshd", "::1")]), 3000);
        assert_eq!(watch.ours, ["127.0.0.1".into(), "::".into()]);
    }
}
