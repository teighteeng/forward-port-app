//! The start after a crash: goes on with the connections that are in the journal and still
//! answer, ends every other ssh of an earlier daemon, and brings back what is lost.
//!
//! The rule is the same everywhere: when nobody knows whether a port is open, its whole connection
//! goes. So a connection stays only if the journal says of all its ports that they are open, and
//! not that one was about to open or to close.
//!
//! All this happens before the daemon handles its first event, so no client ever sees a state
//! without a port that is open. A client waits 5 seconds for its welcome. That is enough for each
//! thing that takes time here: a connection that hangs gets 3, and without a list of processes it
//! is 2 for that list and 1 for all the old sockets together. What is left goes on afterwards.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::expose::Watch;
use super::hosts::{Link, Run};
use super::journal::{self, Entry, Found, Phase, Session};
use super::link::{self, Forward, OpenForward, Opened, Spec};
use super::probe::{self, Forwarded};
use super::{Daemon, Event, claim, log, set_by_a_test};
use crate::paths::Paths;
use crate::proto::action::OpenTo;
use crate::proto::state::{
    Answering, ClosedReason, Connection, Direction, FileProblem, Tunnel, TunnelStatus,
    WhoCanConnect,
};
use crate::proto::{HostId, TunnelId};
use crate::scan::local::is_held;
use crate::ssh::master::Master;
use crate::ssh::processes::{self, Folder};
use crate::ssh::{self, run::run};

/// For a master without a process that we can see.
const EXIT_LIMIT: Duration = Duration::from_secs(1);

/// On a machine that is very busy, the list of processes comes too late, and until one comes, a
/// port from before can be open that nobody shows. So this goes on until it has worked: every
/// second, and later less often.
const AGAIN_EVERY: Duration = Duration::from_secs(1);
const AGAIN_LATER: Duration = Duration::from_secs(30);
const OFTEN: u32 = 60;

/// Repeats this until it says true.
fn until_done(mut is_done: impl FnMut() -> bool) {
    let mut tries = 0;
    while !is_done() {
        tries += 1;
        thread::sleep(match tries {
            ..OFTEN => AGAIN_EVERY,
            _ => AGAIN_LATER,
        });
    }
}

/// Ends all that is there, unless another daemon runs. For when no daemon can be started again.
pub fn close_everything(paths: &Paths) {
    let mut is_first = true;
    until_done(|| {
        // Another daemon does the same at its start. So this one must not hold it up in between.
        let Some(_lock) = claim::lock_if_free(paths) else {
            return true;
        };
        if std::mem::take(&mut is_first) {
            // What it says made the daemon crash, for all we know.
            journal::delete(paths);
            let ended = Folder::new(&paths.state_dir).end_others(&[]);
            end_sockets_but(paths, &[]);
            return ended;
        }
        Folder::new(&paths.state_dir).end_others(&[])
    });
}

/// Asks what still has a socket there to end, all at the same time, and takes the sockets away.
fn end_sockets_but(paths: &Paths, kept: &[Arc<Master>]) {
    let files = fs::read_dir(paths.sockets()).into_iter().flatten();
    let is_kept = |name| kept.iter().any(|master| name == master.socket_name());
    let others = files.flatten().filter(|file| !is_kept(file.file_name()));
    let end = |socket: &Path| {
        if UnixStream::connect(socket).is_ok() {
            // Its process is not in the list, or there was no list.
            let mut command = ssh::control(socket);
            command.args(["-O", "exit"]).args(ssh::ANY_HOST);
            let _ = run(command, b"", EXIT_LIMIT);
        }
        let _ = fs::remove_file(socket);
    };
    thread::scope(|scope| {
        for file in others {
            let started = thread::Builder::new().spawn_scoped(scope, move || end(&file.path()));
            if let Err(e) = started {
                log(&format!("cannot end an ssh of an earlier daemon: {e}"));
            }
        }
    });
}

fn pids_of(masters: &[Arc<Master>]) -> Vec<u32> {
    masters.iter().filter_map(|master| master.pid()).collect()
}

/// The connections to go on with.
fn find_masters(
    paths: &Paths,
    session: &Session,
    rows: &[processes::Row],
) -> Vec<(HostId, Arc<Master>)> {
    let tunnels_of = |host: &HostId| -> Vec<&Entry> {
        let tunnels = session.tunnels.iter();
        tunnels.filter(|entry| entry.host_id == *host).collect()
    };
    let adopt = |connection: &journal::Connection| {
        let host = &connection.host_id;
        let tunnels = tunnels_of(host);
        let is_known = |entry: &&Entry| matches!(entry.phase, Phase::Open | Phase::Waiting);
        if connection.probe.is_some() || !tunnels.iter().all(is_known) {
            return None;
        }
        let master = Master::adopt(paths, &host.0, connection.pid, rows)?;
        let is_there = |entry: &&Entry| {
            entry.phase != Phase::Open || entry.expose.is_some() || is_held(entry.local_port)
        };
        (tunnels.iter().all(is_there)).then(|| (host.clone(), master))
    };
    thread::scope(|scope| {
        let connections = session.connections.iter();
        let tries: Vec<_> = connections
            .map(|connection| scope.spawn(|| adopt(connection)))
            .collect();
        let found = tries.into_iter().filter_map(|it| it.join().ok().flatten());
        found.collect()
    })
}

impl Daemon {
    /// While the daemon does its work: what it starts meanwhile is left alone. Nothing comes back
    /// before the end of this, or it would find its own old port taken.
    fn go_on_ending(&mut self, kept: Vec<u32>) {
        // Also without a thread: until they are gone, nobody may hear that everything is closed.
        self.leftovers_since.get_or_insert_with(Instant::now);
        let left = kept.clone();
        let folder = Folder::new(&self.paths.state_dir);
        let events = self.events.clone();
        let work = move || {
            until_done(|| folder.end_others(&kept));
            log("every ssh of an earlier daemon has ended");
            let _ = events.send(Event::LeftoversGone);
        };
        let started = match set_by_a_test(&self.paths, "no-thread") {
            Some(_) => Err(io::ErrorKind::WouldBlock.into()),
            None => thread::Builder::new().spawn(work),
        };
        if let Err(e) = started {
            log(&format!("cannot try again yet: {e}"));
            self.kept_by_leftovers = Some(left);
        }
    }

    /// Now and then, when there was no thread for it.
    pub fn end_leftovers(&mut self) {
        if let Some(kept) = self.kept_by_leftovers.take() {
            self.go_on_ending(kept);
        }
    }

    pub fn recover(&mut self, found: Found) {
        let boot = super::this_boot(&self.paths);
        let session = match found {
            // That build knows more about these tunnels than this one.
            _ if self.saved.problem() == Some(FileProblem::NeedsNewerBuild) => {
                log("saved.json is from a newer build: every connection from before is closed");
                Session::default()
            }
            Found::Session(session) => session,
            Found::Nothing => Session::default(),
            Found::NeedsNewerBuild => {
                log("session.json is from a newer build: every connection from before is closed");
                Session::default()
            }
            Found::Damaged => {
                log("session.json cannot be read: every connection from before is closed");
                Session::default()
            }
        };
        let rows = processes::list();
        let masters = (rows.as_ref()).map(|rows| find_masters(&self.paths, &session, rows));
        let masters = masters.unwrap_or_default();
        let kept: Vec<_> = masters.iter().map(|(_, master)| master.clone()).collect();
        // Without a list now, another one would most likely come too late as well.
        let folder = Folder::new(&self.paths.state_dir);
        let ended = rows.is_some() && folder.end_others(&pids_of(&kept));
        end_sockets_but(&self.paths, &kept);
        if !ended {
            log("cannot tell whether every ssh of an earlier daemon has ended: trying again");
            self.go_on_ending(pids_of(&kept));
        }

        // After a restart of the system, the user starts again too.
        let is_same_boot = boot.is_some() && session.boot == boot;
        let is_adopted = |host: &HostId| masters.iter().any(|(it, _)| it == host);
        let mut tunnels = session.tunnels;
        tunnels.retain_mut(|entry| {
            if is_adopted(&entry.host_id) && entry.phase == Phase::Open {
                return true;
            }
            // It is not open, and it comes back if the user has not stopped it.
            let is_wanted = is_same_boot && entry.was_open && entry.phase != Phase::Closing;
            entry.phase = Phase::Waiting;
            is_wanted
        });
        self.read_hosts();
        let mut open: BTreeMap<HostId, Vec<(TunnelId, Opened)>> = BTreeMap::new();
        tunnels.retain(|entry| {
            let (is_kept, opened) = self.restore(entry);
            if let Some(opened) = opened {
                let of_host = open.entry(entry.host_id.clone()).or_default();
                of_host.push((entry.id.clone(), opened));
            }
            is_kept
        });

        let started = self.list_saved(boot.as_ref(), &mut tunnels);

        let mut waiting: Vec<_> = (tunnels.iter())
            .map(|entry| entry.host_id.clone())
            .filter(|host| !is_adopted(host))
            .collect();
        waiting.dedup();
        let mut connections = Vec::new();
        let mut links = Vec::new();
        for (host_id, master) in &masters {
            let mut before = session.connections.iter();
            let before = before.find(|it| it.host_id == *host_id);
            let needs_somebody = before.and_then(|it| it.needs_somebody).unwrap_or(true);
            self.last_number += 1;
            links.push((self.last_number, needs_somebody));
            connections.push(journal::Connection {
                host_id: host_id.clone(),
                pid: master.pid().unwrap_or(0),
                probe: None,
                needs_somebody: Some(needs_somebody),
                number: self.last_number,
            });
        }
        self.journal.begin(Session {
            boot,
            connections,
            tunnels,
        });
        // After the journal: in a crash right now, they still start.
        self.save_start(&started);
        if !masters.is_empty() {
            log(&format!("going on with {} connections", masters.len()));
        }
        for ((host_id, master), (number, needs_somebody)) in masters.into_iter().zip(links) {
            let open = open.remove(&host_id).unwrap_or_default();
            if !self.adopt(&host_id, master, number, open) {
                waiting.push(host_id);
            } else if let Some(link) = self.links.get_mut(&host_id) {
                link.needs_somebody = needs_somebody;
            }
        }
        for host_id in waiting {
            if self.links.contains_key(&host_id) || self.is_retrying(&host_id) {
                continue;
            }
            match self.has_wanted_tunnel(&host_id) {
                true => self.bring_back(&host_id),
                false => self.host(&host_id).connection = self.at_rest(&host_id),
            }
        }
    }

    /// Whether there was a thread for it.
    fn adopt(
        &mut self,
        host_id: &HostId,
        master: Arc<Master>,
        number: u64,
        open: Vec<(TunnelId, Opened)>,
    ) -> bool {
        self.ensure_host(host_id);
        let reporter = self.new_reporter(host_id, number);
        let ids: Vec<_> = open.iter().map(|(id, _)| id.clone()).collect();
        match link::adopt(master.clone(), open, reporter) {
            Ok(jobs) => {
                self.masters.add(master.clone());
                self.links
                    .insert(host_id.clone(), Link::new(number, master, jobs));
                // Until its thread has measured the way.
                self.host(host_id).connection = Connection::Connecting;
                true
            }
            Err(e) => {
                log(&format!("cannot go on with a connection: {e}"));
                master.give_up();
                for id in ids {
                    if let Some(run) = self.runs.get_mut(&id) {
                        run.sent = false;
                    }
                    self.shut_tunnel(&id, TunnelStatus::Reconnecting);
                }
                false
            }
        }
    }

    /// Back into the list. Whether the journal has to keep it, and what closes its port if that
    /// is open.
    fn restore(&mut self, entry: &Entry) -> (bool, Option<Opened>) {
        self.ensure_host(&entry.host_id);
        let is_open = entry.phase == Phase::Open;
        let saved = self.saved.get(&entry.id);
        let is_saved = saved.is_some();
        let (auto_reconnect, start_at_login) = match saved {
            Some(saved) => (saved.auto_reconnect, saved.start_at_login),
            None => (entry.auto_reconnect.unwrap_or(true), false),
        };
        // That file is written first when the user picks another port.
        let (local_port, server_port) = match saved.filter(|_| !is_open) {
            Some(saved) => (saved.local_port, saved.server_port),
            None => (entry.local_port, entry.server_port),
        };
        let is_held = !is_open && !auto_reconnect && !entry.starting;
        let forwarded = Forwarded::new(entry.argument.clone());
        let mut opened = None;
        let mut status = match is_open {
            true => TunnelStatus::Open,
            false if is_held => TunnelStatus::Stopped,
            false => TunnelStatus::Reconnecting,
        };
        let (direction, program) = match &entry.expose {
            None => (Direction::Forward, None),
            Some(expose) => {
                let direction = Direction::Expose {
                    asked_for: expose.open_to,
                    who_can_connect: match is_open {
                        true => WhoCanConnect::NotConfirmed,
                        false => WhoCanConnect::Nobody,
                    },
                };
                (direction, expose.behind.clone().and_then(|it| it.program))
            }
        };
        let tunnel = Tunnel {
            id: entry.id.clone(),
            host_id: entry.host_id.clone(),
            direction,
            local_port,
            server_port,
            status: status.clone(),
            answering: Answering::NotChecked,
            program,
            program_before: None,
            saved: is_saved,
            auto_reconnect,
            start_at_login,
            needs_look: false,
        };
        let run = match &entry.expose {
            None => {
                opened = is_open.then(|| {
                    Opened::Forward(OpenForward {
                        argument: entry.argument.clone(),
                        local_port: entry.local_port,
                    })
                });
                let spec = Forward {
                    local_port,
                    address: entry.address,
                    server_port,
                };
                Some(Run::restored(Spec::Forward(spec), None, is_open))
            }
            Some(expose) => {
                let behind = expose.behind.clone();
                let (spec, mut watch) = Self::plan_expose(&tunnel, expose.open_to, behind);
                let has_no_name = (expose.behind.as_ref()).is_some_and(|it| it.program.is_none());
                if is_open {
                    let stopped = watch.stopped.clone();
                    let (ours, port) = (expose.ours.clone(), entry.server_port);
                    opened = Some(Opened::Expose(probe::Opened::adopted(
                        forwarded.clone(),
                        port,
                        ours,
                    )));
                    watch = Watch::adopted(expose.clone(), entry.address, forwarded);
                    watch.stopped = stopped;
                }
                if !is_open && has_no_name && expose.open_to == OpenTo::Anyone {
                    // It can be another program by now, and nobody could tell.
                    status = TunnelStatus::Closed {
                        reason: ClosedReason::ProgramChanged,
                    };
                    None
                } else {
                    Some(Run::restored(spec, Some(watch), is_open))
                }
            }
        };
        self.state.tunnels.push(Tunnel { status, ..tunnel });
        let runs = run.is_some();
        if let Some(mut run) = run {
            (run.held, run.starting) = (is_held, entry.starting);
            self.runs.insert(entry.id.clone(), run);
        }
        (runs, opened)
    }
}
