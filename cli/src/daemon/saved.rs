//! The saved tunnels and the settings: what is in `saved.json` and `settings.json`, the actions
//! that change it, and the tunnels that start at login.
//!
//! **First the file, then everything else.** An action changes the state only when its change is on
//! the disk, so nobody ever hears "saved" of something that a power cut can take back.
//!
//! Whether a saved tunnel runs is not in the file but in the journal, like for every other tunnel.
//! So one that was stopped stays stopped after a crash, and after a restart of the system only the
//! ones that start at login open.
//!
//! # Nobody is there at login
//!
//! A tunnel that starts at login opens a port, maybe to anyone, without a person in front of the
//! screen. It goes the same way as every other expose, with the probe and the scans, and:
//!
//! - The file has the program that the user agreed to. When another one has the port at login, or
//!   takes it first, the port closes and the user is asked.
//! - Without a name, nobody can tell whether it is the same program. So a tunnel open to anyone
//!   then stays closed until the user chooses, and so does one that never had a program: "the first
//!   one counts" is only for a user who has just asked for it.
//! - While a scan cannot tell which program has the port, it does not open either.
//! - It happens once for each start of the system. The file says for which one it was done, and that
//!   is written before anything opens. Else a daemon that ended because nobody needed it would open
//!   at its next start what the user has stopped.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::hosts::{Run, done, failed, shut};
use super::journal;
use super::probe::Behind;
use super::store::Store;
use super::{Daemon, log};
use crate::paths::Paths;
use crate::proto::action::OpenTo;
use crate::proto::reply::{Error, Field, ValueProblem};
use crate::proto::state::{
    Answering, ClosedReason, Connection, Direction, FileProblem, Settings, Tunnel, TunnelStatus,
    Warning, WhoCanConnect,
};
use crate::proto::{ForeignText, HostId, Outcome, TunnelId};

/// Until a change that no action has made is written again, after that has failed.
const AGAIN_AFTER: Duration = Duration::from_secs(30);

const SCAN_TIMES: RangeInclusive<u32> = 5..=3600;

const DEFAULTS: Settings = Settings {
    scan_every_seconds: 10,
    auto_reconnect: true,
};

/// What is in `saved.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct List {
    /// The start of the system for which the tunnels have started that do so at login. Missing
    /// when there was none yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    boot: Option<String>,
    /// In the order of the state.
    tunnels: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    id: TunnelId,
    host_id: HostId,
    pub local_port: u16,
    pub server_port: u16,
    /// Missing for a forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expose: Option<Agreement>,
    pub auto_reconnect: bool,
    pub start_at_login: bool,
}

/// What the user has agreed to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Agreement {
    open_to: OpenTo,
    /// For which program. One without a name counts as another one at login. Missing when nothing
    /// had the port so far: then the first one is meant, but not at login.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    behind: Option<Behind>,
}

impl List {
    fn is_fine(&self) -> bool {
        let mut ids = BTreeSet::new();
        self.tunnels
            .iter()
            .all(|it| it.local_port > 0 && it.server_port > 0 && ids.insert(&it.id))
    }

    fn get(&self, id: &TunnelId) -> Option<&Entry> {
        self.tunnels.iter().find(|entry| entry.id == *id)
    }

    fn get_mut(&mut self, id: &TunnelId) -> Option<&mut Entry> {
        self.tunnels.iter_mut().find(|entry| entry.id == *id)
    }
}

impl Entry {
    fn tunnel(&self) -> Tunnel {
        Tunnel {
            id: self.id.clone(),
            host_id: self.host_id.clone(),
            direction: match &self.expose {
                None => Direction::Forward,
                Some(agreement) => Direction::Expose {
                    asked_for: agreement.open_to,
                    who_can_connect: WhoCanConnect::Nobody,
                },
            },
            local_port: self.local_port,
            server_port: self.server_port,
            status: TunnelStatus::NotRunning,
            answering: Answering::NotChecked,
            program: self.behind().and_then(|behind| behind.program),
            program_before: None,
            saved: true,
            auto_reconnect: self.auto_reconnect,
            start_at_login: self.start_at_login,
            needs_look: false,
        }
    }

    fn behind(&self) -> Option<Behind> {
        self.expose.as_ref()?.behind.clone()
    }

    /// Open to anyone for a program that nobody can tell from others, or for none so far.
    fn is_for_an_unknown_program(&self) -> bool {
        (self.expose.as_ref()).is_some_and(|agreement| {
            let has_no_name = |behind: &Behind| behind.program.is_none();
            agreement.open_to == OpenTo::Anyone && agreement.behind.as_ref().is_none_or(has_no_name)
        })
    }
}

const NO_NAME: Behind = Behind { program: None };

/// Which program counts when nobody knows it. It only matters for a port that is open to anyone.
fn if_anyone(open_to: OpenTo) -> Option<Behind> {
    (open_to == OpenTo::Anyone).then_some(NO_NAME)
}

/// The program that the user sees, if it has a name.
pub fn shown(tunnel: &Tunnel) -> Option<Behind> {
    let program = (tunnel.program_before.as_ref()).or(tunnel.program.as_ref());
    program.map(|program| Behind {
        program: Some(program.clone()),
    })
}

pub struct Saved {
    store: Store<List>,
    /// What should be in the file. It is not when a write has failed.
    list: List,
    failed: Option<Instant>,
    settings: Store<Settings>,
}

impl Saved {
    /// Also the settings.
    pub fn open(paths: &Paths) -> (Self, Settings) {
        let (store, list) = Store::open(paths.saved_file(), List::default(), List::is_fine);
        let is_fine = |settings: &Settings| SCAN_TIMES.contains(&settings.scan_every_seconds);
        let (settings_store, settings) = Store::open(paths.settings_file(), DEFAULTS, is_fine);
        let saved = Self {
            store,
            list,
            failed: None,
            settings: settings_store,
        };
        (saved, settings)
    }

    pub fn problem(&self) -> Option<FileProblem> {
        self.store.problem
    }

    pub fn settings_problem(&self) -> Option<FileProblem> {
        self.settings.problem
    }

    /// What the file has about a tunnel from the journal.
    pub fn get(&self, id: &TunnelId) -> Option<&Entry> {
        self.list.get(id)
    }

    /// Whether the file says what it should. Not whether it is there: without a saved tunnel
    /// nobody needs it, and a damaged one stays as it is until something is saved.
    fn is_written(&self) -> bool {
        if self.store.is_unsure() {
            return false;
        }
        let Some(written) = self.store.written() else {
            return self.list.tunnels.is_empty();
        };
        // As long as none starts at login, nobody has to know when that was done.
        let needs_boot = self.list.tunnels.iter().any(|entry| entry.start_at_login);
        written.tunnels == self.list.tunnels && (!needs_boot || written.boot == self.list.boot)
    }

    /// Changes it only when the new one is in the file.
    fn replace(&mut self, list: List) -> Result<(), Error> {
        self.store.write(&list)?;
        self.list = list;
        Ok(())
    }

    /// Before a host goes. What was there, for [`Saved::bring_back`].
    pub fn remove_host(&mut self, host: &HostId) -> Result<Removed, Error> {
        let before = self.list.clone();
        let mut list = before.clone();
        list.tunnels.retain(|entry| entry.host_id != *host);
        if list != before {
            self.replace(list)?;
        }
        Ok(Removed(before))
    }

    /// The host did not go after all.
    pub fn bring_back(&mut self, removed: Removed) {
        // If that fails, it is tried again later.
        let _ = self.store.write(&removed.0);
        self.list = removed.0;
    }
}

/// What the list was before.
pub struct Removed(List);

impl Daemon {
    /// The program that the user has agreed to for this tunnel, as far as anybody knows.
    pub fn agreed(&self, tunnel: &Tunnel) -> Option<Behind> {
        let watch = self.runs.get(&tunnel.id).and_then(|run| run.watch.as_ref());
        match (watch, self.saved.list.get(&tunnel.id)) {
            (Some(watch), _) if watch.behind.is_some() => watch.behind.clone(),
            (_, Some(entry)) => entry.behind(),
            // Without a name, nobody can tell whether another program is the same one. Not the
            // same as no agreement: then the first program would count.
            _ => shown(tunnel).or_else(|| match tunnel.direction {
                Direction::Expose { asked_for, .. } => if_anyone(asked_for),
                Direction::Forward => None,
            }),
        }
    }

    /// What the file has to say about a tunnel.
    fn entry_of(&self, tunnel: &Tunnel) -> Entry {
        let is_other = tunnel.status
            == TunnelStatus::Closed {
                reason: ClosedReason::ProgramChanged,
            };
        let before = self.saved.list.get(&tunnel.id);
        let expose = match tunnel.direction {
            Direction::Forward => None,
            Direction::Expose { asked_for, .. } => Some(Agreement {
                open_to: asked_for,
                behind: match (self.now_behind(tunnel), before) {
                    (Some(behind), _) => behind,
                    // To change a setting is no new agreement.
                    (None, Some(before)) => before.behind(),
                    // The one that has the port now is the one that nobody has agreed to.
                    (None, None) if is_other => Some(Behind {
                        program: tunnel.program_before.clone(),
                    }),
                    // When nobody knows it, that is not enough to open it to anyone at login.
                    (None, None) => self.agreed(tunnel),
                },
            }),
        };
        Entry {
            id: tunnel.id.clone(),
            host_id: tunnel.host_id.clone(),
            local_port: tunnel.local_port,
            server_port: tunnel.server_port,
            expose,
            auto_reconnect: tunnel.auto_reconnect,
            start_at_login: tunnel.start_at_login,
        }
    }

    /// For which program the port is open right now. `None` when it is not open.
    fn now_behind(&self, tunnel: &Tunnel) -> Option<Option<Behind>> {
        let watch = self.runs.get(&tunnel.id)?.watch.as_ref()?;
        let Direction::Expose { asked_for, .. } = tunnel.direction else {
            return None;
        };
        if tunnel.status != TunnelStatus::Open {
            return None;
        }
        // Only a scan that shows for certain that nothing is there means "the first one".
        let is_free = tunnel.answering == Answering::No;
        let behind = watch.behind.clone();
        Some(behind.or(if_anyone(asked_for).filter(|_| !is_free)))
    }

    /// What an open tunnel is for can change without an action: when the first program comes to a
    /// port that was exposed before anything listened there.
    pub fn update_saved(&mut self) {
        let mut found = Vec::new();
        for tunnel in self.state.tunnels.iter().filter(|tunnel| tunnel.saved) {
            if let Some(behind) = self.now_behind(tunnel) {
                found.push((tunnel.id.clone(), behind));
            }
        }
        for (id, behind) in found {
            let entry = self.saved.list.get_mut(&id);
            if let Some(agreement) = entry.and_then(|entry| entry.expose.as_mut()) {
                agreement.behind = behind;
            }
        }
        let is_too_early = |failed: Instant| failed.elapsed() < AGAIN_AFTER;
        if self.saved.is_written() || self.saved.failed.is_some_and(is_too_early) {
            return;
        }
        let list = self.saved.list.clone();
        let written = self.saved.store.write(&list);
        self.saved.failed = written.is_err().then(Instant::now);
    }

    /// A file that could not be used is replaced by the first write, and a copy of a damaged one is
    /// there by then.
    pub fn update_file_problems(&mut self) {
        let is_newer = |warning: &Warning| *warning == Warning::SavedTunnelsNeedNewerBuild;
        if self.saved.problem().is_none() {
            self.state.saved_file_problem = None;
            self.state.warnings.retain(|warning| !is_newer(warning));
        }
        self.state.settings_file_problem = self.saved.settings_problem();
    }

    // Actions

    pub fn change_tunnel(
        &mut self,
        id: &TunnelId,
        saved: Option<bool>,
        auto_reconnect: Option<bool>,
        start_at_login: Option<bool>,
    ) -> Outcome {
        let refuse = |error| failed(error, ForeignText::default());
        let Some(before) = self.tunnel(id).cloned() else {
            return refuse(Error::NotFound);
        };
        let mut new = before.clone();
        new.saved = saved.unwrap_or(before.saved);
        new.auto_reconnect = auto_reconnect.unwrap_or(before.auto_reconnect);
        if start_at_login == Some(true) && !new.saved {
            return refuse(Error::NotPossible);
        }
        new.start_at_login = new.saved && start_at_login.unwrap_or(before.start_at_login);
        if before.saved || new.saved {
            let mut list = self.saved.list.clone();
            list.tunnels.retain(|entry| entry.id != *id);
            if new.saved {
                list.tunnels.push(self.entry_of(&new));
            }
            let place = |id: &TunnelId| self.state.tunnels.iter().position(|it| it.id == *id);
            list.tunnels.sort_by_key(|entry| place(&entry.id));
            if let Err(error) = self.saved.replace(list) {
                return refuse(error);
            }
        }
        if !new.saved && new.status == TunnelStatus::NotRunning {
            self.state.tunnels.retain(|tunnel| tunnel.id != *id);
            return done();
        }
        if let Some(run) = self.runs.get_mut(id).filter(|_| new.saved) {
            // It stays in the list, whatever happens to it.
            run.new = false;
        }
        let reconnects = new.auto_reconnect;
        if let Some(tunnel) = self.tunnel(id) {
            *tunnel = new;
        }
        if reconnects != before.auto_reconnect {
            self.reconnect_changed(id, reconnects);
        }
        Outcome::Done {
            tunnel_id: Some(id.clone()),
            host_id: None,
        }
    }

    /// Together with "anyone", as the user sees the tunnel now. Nothing to do for one that is not
    /// saved.
    pub fn save_agreement(&mut self, tunnel: &Tunnel) -> Result<(), Error> {
        let mut list = self.saved.list.clone();
        let entry = list.get_mut(&tunnel.id);
        let Some(agreement) = entry.and_then(|entry| entry.expose.as_mut()) else {
            return Ok(());
        };
        *agreement = Agreement {
            open_to: OpenTo::Anyone,
            behind: Some(Behind {
                program: tunnel.program.clone(),
            }),
        };
        self.saved.replace(list)
    }

    /// The same for its ports.
    pub fn save_ports(&mut self, tunnel: &Tunnel) -> Result<(), Error> {
        let mut list = self.saved.list.clone();
        let Some(entry) = list.get_mut(&tunnel.id) else {
            return Ok(());
        };
        (entry.local_port, entry.server_port) = (tunnel.local_port, tunnel.server_port);
        self.saved.replace(list)
    }

    pub fn change_settings(
        &mut self,
        scan_every_seconds: Option<u32>,
        auto_reconnect: Option<bool>,
    ) -> Outcome {
        let refuse = |error| failed(error, ForeignText::default());
        if scan_every_seconds.is_some_and(|seconds| !SCAN_TIMES.contains(&seconds)) {
            return refuse(Error::InvalidValue {
                field: Field::ScanEverySeconds,
                problem: ValueProblem::NotAllowed,
            });
        }
        if scan_every_seconds.is_none() && auto_reconnect.is_none() {
            return done();
        }
        let now = &self.state.settings;
        let new = Settings {
            scan_every_seconds: scan_every_seconds.unwrap_or(now.scan_every_seconds),
            auto_reconnect: auto_reconnect.unwrap_or(now.auto_reconnect),
        };
        if let Err(error) = self.saved.settings.write(&new) {
            if self.saved.settings.is_unsure() {
                let _ = self.saved.settings.write(&self.state.settings);
            }
            return refuse(error);
        }
        self.state.settings = new;
        self.scan_what_is_due();
        done()
    }

    // The start of the daemon

    /// Puts the saved tunnels that do not run into the list, and starts the ones that start at
    /// login if that was not done since the start of the system. What waits for its connection then
    /// is added to the journal, which is not written here.
    pub fn list_saved(
        &mut self,
        boot: Option<&String>,
        waiting: &mut Vec<journal::Entry>,
    ) -> Vec<TunnelId> {
        let is_there = |id: &TunnelId| self.state.tunnels.iter().any(|it| it.id == *id);
        let entries = self.saved.list.tunnels.clone();
        let entries: Vec<_> = (entries.into_iter())
            .filter(|entry| !is_there(&entry.id))
            .collect();
        for entry in &entries {
            self.ensure_host(&entry.host_id);
            self.state.tunnels.push(entry.tunnel());
        }
        // The others were made later.
        let list = &self.saved.list.tunnels;
        let place = |id: &TunnelId| list.iter().position(|it| it.id == *id);
        (self.state.tunnels).sort_by_key(|tunnel| place(&tunnel.id).unwrap_or(usize::MAX));

        let Some(boot) = boot else {
            log("the system does not tell when it started, so nothing starts at login");
            return vec![];
        };
        if self.saved.list.boot.as_ref() == Some(boot) {
            return vec![];
        }
        self.saved.list.boot = Some(boot.clone());
        let entries = entries.iter().filter(|entry| entry.start_at_login);
        let mut started = Vec::new();
        for entry in entries {
            waiting.extend(self.start_at_login(entry));
            started.push(entry.id.clone());
        }
        started
    }

    /// None when it cannot start. The tunnel then says why.
    fn start_at_login(&mut self, entry: &Entry) -> Option<journal::Entry> {
        let mut tunnel = entry.tunnel();
        let reason = match entry.is_for_an_unknown_program() {
            true => Some(TunnelStatus::Closed {
                reason: ClosedReason::ProgramChanged,
            }),
            false => {
                let ssh_text = ForeignText::default();
                let taken = self.port_of_another(&tunnel);
                taken.map(|reason| TunnelStatus::Refused { reason, ssh_text })
            }
        };
        if let Some(status) = reason {
            log("a saved tunnel does not start at login: the list says why");
            self.shut_tunnel(&entry.id, status);
            return None;
        }
        log("a saved tunnel starts at login");
        shut(&mut tunnel, TunnelStatus::Reconnecting);
        let (spec, watch) = self.plan(&tunnel, entry.behind());
        let mut run = Run::restored(spec, watch, false);
        run.starting = true;
        self.runs.insert(entry.id.clone(), run);
        self.shut_tunnel(&entry.id, TunnelStatus::Reconnecting);
        Some(journal::Entry::waiting(&tunnel, entry.behind()))
    }

    /// Writes down for which start of the system these have started. Nothing has opened yet, and
    /// without that nothing does.
    pub fn save_start(&mut self, started: &[TunnelId]) {
        if started.is_empty() || self.saved.is_written() {
            return;
        }
        let list = self.saved.list.clone();
        if self.saved.store.write(&list).is_err() {
            log("so nothing starts at login");
            self.saved.failed = Some(Instant::now());
            for id in started {
                self.end_tunnel(id);
            }
        }
    }

    /// What a host shows whose connection is away and does not come back by itself.
    pub fn at_rest(&self, id: &HostId) -> Connection {
        match self.tunnels_that_run(id).is_empty() {
            true => Connection::NotConnected,
            false => Connection::Dropped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, expose: Option<Agreement>) -> Entry {
        Entry {
            id: id.into(),
            host_id: "rig".into(),
            local_port: 3000,
            server_port: 3001,
            expose,
            auto_reconnect: true,
            start_at_login: false,
        }
    }

    /// No program is not the same as one without a name.
    #[test]
    fn the_agreement_survives_the_file() {
        let agreed = |open_to, behind| Some(Agreement { open_to, behind });
        let named = Some(Behind {
            program: Some("node".into()),
        });
        let list = List {
            boot: Some("x".into()),
            tunnels: vec![
                entry("a", None),
                entry("b", agreed(OpenTo::Anyone, None)),
                entry("c", agreed(OpenTo::Anyone, Some(NO_NAME))),
                entry("d", agreed(OpenTo::Anyone, named)),
                entry("e", agreed(OpenTo::ServerOnly, Some(NO_NAME))),
            ],
        };
        let text = serde_json::to_string(&list).unwrap();
        assert_eq!(serde_json::from_str::<List>(&text).unwrap(), list);
        let unknown = list.tunnels.iter().map(Entry::is_for_an_unknown_program);
        let unknown: Vec<_> = unknown.collect();
        assert_eq!(unknown, [false, true, true, false, false]);
        assert!(list.is_fine());
    }

    #[test]
    fn a_list_with_an_id_twice_or_without_a_port_is_damaged() {
        let list = |tunnels| List {
            boot: None,
            tunnels,
        };
        assert!(!list(vec![entry("a", None), entry("a", None)]).is_fine());
        for ports in [(0, 1), (1, 0)] {
            let mut bad = entry("a", None);
            (bad.local_port, bad.server_port) = ports;
            assert!(!list(vec![bad]).is_fine());
        }
    }
}
