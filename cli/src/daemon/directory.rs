//! Which hosts there are and what can be said about them without a connection: the SSH config,
//! the hosts added by hand, the hidden ones, the settings of each, and which can be reached.
//!
//! The files are read here, on the daemon's own thread. `ssh -G` and the checks run in threads,
//! a few at once, and come back in groups, because each answer means a new state for everybody.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, mpsc::SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use super::hosts::{done, failed};
use super::{Asker, Daemon, Event, log};
use crate::paths::Paths;
use crate::proto::reply::{Error, Field, ValueProblem};
use crate::proto::state::{
    Connection, FileProblem, Host, HostSource, Reach, Scan, Tunnel, TunnelStatus,
};
use crate::proto::{ClientKind, ForeignText, HostId, Label, Outcome};
use crate::ssh::added::{AddedHost, HostsFile};
use crate::ssh::hosts::expand_home;
use crate::ssh::settings::{self, Settings};
use crate::ssh::{self, Trial, reach};

const SETTINGS_AT_ONCE: usize = 4;
const CHECKS_AT_ONCE: usize = 8;

/// Not more often than this, a host is checked, and settings that could not be read are tried
/// again. Servers can block an address that connects too often without a login.
const NOT_BEFORE: Duration = Duration::from_secs(60);

/// A host that did not answer has not seen anything to block.
const UNREACHABLE_NOT_BEFORE: Duration = Duration::from_secs(15);

/// How long answers are collected before they go out together.
const COLLECT: Duration = Duration::from_millis(200);

/// For the way through jump hosts. More is a mistake.
const MAX_JUMPS: usize = 16;

#[derive(Default)]
pub struct Directory {
    /// What was there at the last look, to notice a change.
    seen: Option<(u64, Result<HostsFile, FileProblem>)>,
    /// Empty when it cannot be used.
    file: HostsFile,
    /// Reading the settings of a host runs commands of the config, so only the ones that the
    /// user picks are read.
    runs_commands: bool,
    /// In the config or added. The others are only in the list until they are disconnected.
    listed: BTreeSet<HostId>,
    entries: BTreeMap<HostId, Entry>,
    /// Goes up when the files change. Settings that were asked for before that do not count.
    round: Arc<AtomicU64>,
    reads_settings: bool,
    checks: bool,
    /// Goes up when the answers from before do not count any more.
    checks_round: u64,
    /// Some client has the list on its screen.
    is_shown: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Entry {
    settings: Option<Settings>,
    failed: Option<Instant>,
    checked: Option<Checked>,
}

struct Checked {
    when: Instant,
    address: String,
    port: u16,
    reach: Reach,
}

impl Checked {
    fn new(address: String, port: u16, reach: Reach) -> Self {
        Self {
            when: Instant::now(),
            address,
            port,
            reach,
        }
    }

    fn is_about(&self, place: Option<(&str, u16)>) -> bool {
        place == Some((&self.address, self.port))
    }

    fn is_old(&self) -> bool {
        self.when.elapsed()
            >= match self.reach {
                Reach::Unreachable => UNREACHABLE_NOT_BEFORE,
                _ => NOT_BEFORE,
            }
    }
}

impl Directory {
    pub fn entry(&self, id: &HostId) -> Option<&Entry> {
        self.entries.get(id)
    }
}

impl Entry {
    pub fn settings(&self) -> Option<&Settings> {
        self.settings.as_ref()
    }

    /// Nobody knows its settings, and that does not change soon.
    pub fn has_failed(&self) -> bool {
        self.failed.is_some()
    }

    /// Where to check, if a check says anything about the host.
    fn address(&self) -> Option<(&str, u16)> {
        let settings = self.settings.as_ref()?;
        (settings.is_direct()).then_some((settings.address.as_str(), settings.port))
    }

    fn is_check_due(&self) -> bool {
        let is_due = |checked: &Checked| checked.is_old() || !checked.is_about(self.address());
        self.address().is_some() && self.checked.as_ref().is_none_or(is_due)
    }
}

/// What the threads send back.
pub enum Found {
    Settings {
        round: u64,
        hosts: Vec<(HostId, Result<Settings, String>)>,
    },
    AllSettings,
    Reach {
        round: u64,
        hosts: Vec<(HostId, String, u16, Reach)>,
    },
    AllReach,
    /// An added host, tried out. Not in the list yet.
    Tried {
        asker: Asker,
        host: Box<AddedHost>,
        result: Result<Box<Settings>, (Error, String)>,
    },
}

impl Daemon {
    /// Looks at the files. Cheap when nothing has changed.
    pub fn read_hosts(&mut self) {
        let config = ssh::hosts::read(&self.paths);
        let file = HostsFile::read(&self.paths);
        let now = Some((config.fingerprint, file.clone()));
        if self.directory.seen == now {
            return;
        }
        let problem = file.as_ref().err().copied();
        if problem.is_some() && problem != self.state.hosts_file_problem {
            log(match problem {
                Some(FileProblem::NeedsNewerBuild) => {
                    "hosts.json is from a newer build: left alone, added hosts are not listed"
                }
                _ => "hosts.json cannot be read: left alone, added hosts are not listed",
            });
        }
        self.state.hosts_file_problem = problem;
        let directory = &mut self.directory;
        directory.seen = now;
        directory.file = file.unwrap_or_default();
        directory.runs_commands = config.runs_commands;
        directory.round.fetch_add(1, Ordering::Relaxed);

        // An added host comes first in our own config, so it is the one that ssh connects to
        // when the user's config gets the same name later.
        let added: BTreeSet<_> = (directory.file.added.iter())
            .map(|h| h.name.clone())
            .collect();
        let (twice, configured): (BTreeSet<_>, Vec<_>) = {
            let names = config.names.into_iter();
            let (twice, configured): (Vec<_>, _) = names.partition(|name| added.contains(name));
            (twice.into_iter().collect(), configured)
        };
        directory.listed = (configured.iter().chain(&added))
            .map(|name| HostId(name.clone()))
            .collect();
        let listed = &directory.listed;
        directory.entries.retain(|id, _| listed.contains(id));
        for entry in directory.entries.values_mut() {
            (entry.settings, entry.failed) = (None, None);
        }

        let mut old: BTreeMap<_, _> = (std::mem::take(&mut self.state.hosts).into_iter())
            .map(|host| (host.id.clone(), host))
            .collect();
        let hidden = &self.directory.file.hidden;
        let mut host = |name: &String, source| {
            let id = HostId(name.clone());
            let mut host = old.remove(&id).unwrap_or_else(|| new_host(name));
            (host.source, host.hidden) = (source, hidden.contains(name));
            host.also_in_ssh_config = twice.contains(name);
            host
        };
        let mut hosts: Vec<_> = (configured.iter())
            .map(|name| host(name, HostSource::SshConfig))
            .collect();
        let added = self.directory.file.added.iter();
        let added: Vec<_> = (added.map(|h| host(&h.name, HostSource::Added))).collect();
        hosts.extend(old.into_values());
        hosts.extend(added);
        self.state.hosts = hosts;
        self.drop_gone_hosts();

        if self.directory.runs_commands {
            // Nobody reads them again, so they would stay as they were before the change.
            let picked = self.picked_hosts();
            for host in &mut self.state.hosts {
                if !picked.contains(&host.id) {
                    (host.target, host.reach) = (None, Reach::NotChecked);
                }
            }
        }
    }

    /// A tunnel from an earlier daemon can have a host that has left the config meanwhile.
    pub fn ensure_host(&mut self, id: &HostId) {
        if !self.knows(id) {
            self.state.hosts.push(new_host(&id.0));
        }
    }

    /// For when ssh gets another environment, which counts for the settings too.
    pub fn forget_settings(&mut self) {
        self.directory.seen = None;
        self.read_hosts();
    }

    /// Whether ssh knows it. A host in the list can have left the config.
    pub fn is_listed(&self, id: &HostId) -> bool {
        self.directory.listed.contains(id)
    }

    /// One that has left the config stays for as long as something of it is there, so that no
    /// open port loses its row.
    pub fn drop_gone_hosts(&mut self) {
        let (listed, links, tunnels) = (&self.directory.listed, &self.links, &self.state.tunnels);
        self.state.hosts.retain(|host| {
            listed.contains(&host.id)
                || links.contains_key(&host.id)
                || self.retries.contains_key(&host.id)
                || tunnels.iter().any(|tunnel| tunnel.host_id == host.id)
        });
    }

    /// Shown by a client, connected, or on its way back.
    fn picked_hosts(&self) -> BTreeSet<HostId> {
        let shown = self.clients.values().filter_map(|c| c.shows.as_ref());
        let connected = self.links.keys().chain(self.retries.keys());
        shown.chain(connected).cloned().collect()
    }

    /// Starts whatever is due: reading settings while there is a screen, and checks while one
    /// shows the list.
    pub fn look_up_hosts(&mut self) {
        let mut screens = (self.clients.values())
            .filter(|client| client.kind != ClientKind::Command)
            .peekable();
        if screens.peek().is_none() {
            return self.directory.is_shown.store(false, Ordering::Relaxed);
        }
        let is_shown = screens.any(|client| client.shows_list);
        self.directory.is_shown.store(is_shown, Ordering::Relaxed);
        self.read_hosts();
        self.read_settings();
        // Not in between, or the first few would hold up the rest.
        if is_shown && !self.directory.reads_settings {
            self.check_reach();
        }
    }

    /// Without a screen, only for the hosts that come back by themselves: whether two of them have
    /// the same jump host.
    pub fn read_settings(&mut self) {
        let directory = &self.directory;
        if directory.reads_settings {
            return;
        }
        let has_screen = (self.clients.values()).any(|c| c.kind != ClientKind::Command);
        let picked = self.picked_hosts();
        let mut due: Vec<_> = (self.state.hosts.iter())
            .map(|host| &host.id)
            .filter(|id| {
                let is_due = |entry: &Entry| {
                    entry.settings.is_none()
                        && entry.failed.is_none_or(|when| when.elapsed() >= NOT_BEFORE)
                };
                (has_screen || self.retries.contains_key(id))
                    && directory.listed.contains(id)
                    && directory.entries.get(id).is_none_or(is_due)
                    && (!directory.runs_commands || picked.contains(id))
            })
            .cloned()
            .collect();
        if due.is_empty() {
            return;
        }
        due.sort_by_key(|id| !picked.contains(id));
        let (paths, current) = (self.paths.clone(), directory.round.clone());
        let round = current.load(Ordering::Relaxed);
        let read = move |id: HostId| {
            // After a change, there may be a command now that was not there before.
            if current.load(Ordering::Relaxed) != round {
                return None;
            }
            let settings = match ssh::command(&paths) {
                Ok(command) => settings::read(command, &id.0),
                Err(e) => Err(e.to_string()),
            };
            Some((id, settings))
        };
        let found = move |hosts| Found::Settings { round, hosts };
        let events = self.events.clone();
        self.directory.reads_settings = in_groups(
            due,
            SETTINGS_AT_ONCE,
            read,
            events,
            found,
            Found::AllSettings,
        );
    }

    fn check_reach(&mut self) {
        if self.directory.checks {
            return;
        }
        let entries = &self.directory.entries;
        let due: Vec<_> = (self.state.hosts.iter())
            // A connected one is reachable, and a hidden one is not in the list.
            .filter(|host| !host.hidden && !self.links.contains_key(&host.id))
            .filter_map(|host| {
                let entry = entries.get(&host.id).filter(|entry| entry.is_check_due())?;
                let (address, port) = entry.address()?;
                Some((host.id.clone(), address.to_string(), port))
            })
            .collect();
        if due.is_empty() {
            return;
        }
        let is_shown = self.directory.is_shown.clone();
        let check = move |(id, address, port): (HostId, String, u16)| {
            let is_wanted = is_shown.load(Ordering::Relaxed);
            is_wanted.then(|| {
                let reach = reach::check(&address, port);
                (id, address, port, reach)
            })
        };
        let round = self.directory.checks_round;
        let found = move |hosts| Found::Reach { round, hosts };
        let events = self.events.clone();
        self.directory.checks =
            in_groups(due, CHECKS_AT_ONCE, check, events, found, Found::AllReach);
    }

    pub fn on_found(&mut self, found: Found) {
        match found {
            Found::Settings { round, hosts } => {
                if round == self.directory.round.load(Ordering::Relaxed) {
                    self.take_settings(hosts);
                }
            }
            Found::AllSettings => {
                self.directory.reads_settings = false;
                self.look_up_hosts();
            }
            Found::Reach { round, hosts } => {
                if round == self.directory.checks_round {
                    self.take_reach(hosts);
                }
            }
            Found::AllReach => {
                self.directory.checks = false;
                self.look_up_hosts();
            }
            Found::Tried {
                asker,
                host,
                result,
            } => {
                let outcome = match result {
                    Ok(settings) => self.keep_added(*host, *settings),
                    Err((error, text)) => failed(error, ForeignText::new(&text)),
                };
                self.reply(asker, outcome);
            }
        }
    }

    fn take_settings(&mut self, found: Vec<(HostId, Result<Settings, String>)>) {
        let mut found: BTreeMap<_, _> = found.into_iter().collect();
        for host in &mut self.state.hosts {
            let Some(settings) = found.remove(&host.id) else {
                continue;
            };
            let entry = self.directory.entries.entry(host.id.clone()).or_default();
            entry.failed = settings.is_err().then(Instant::now);
            entry.settings = settings.ok();
            host.target = entry.settings.as_ref().map(Settings::target);
            let checked = entry.checked.as_ref();
            // What a check found is about another address now.
            if checked.is_none_or(|checked| !checked.is_about(entry.address())) {
                host.reach = Reach::NotChecked;
            }
        }
    }

    fn take_reach(&mut self, found: Vec<(HostId, String, u16, Reach)>) {
        let mut found: BTreeMap<_, _> = (found.into_iter())
            .map(|(id, address, port, reach)| (id, (address, port, reach)))
            .collect();
        for host in &mut self.state.hosts {
            let Some((address, port, reach)) = found.remove(&host.id) else {
                continue;
            };
            let Some(entry) = self.directory.entries.get_mut(&host.id) else {
                continue;
            };
            // Without settings they are being read again, which decides whether this counts.
            if entry.settings.is_none() || entry.address() == Some((&address, port)) {
                host.reach = reach;
            }
            entry.checked = Some(Checked::new(address, port, reach));
        }
    }

    /// On another network, or after a sleep, other hosts can be reached.
    pub fn forget_reach(&mut self) {
        self.directory.checks_round += 1;
        for entry in self.directory.entries.values_mut() {
            entry.checked = None;
        }
        for host in &mut self.state.hosts {
            host.reach = Reach::NotChecked;
        }
    }

    /// It is connected, so a check would say the same.
    pub fn is_reached(&mut self, id: &HostId) {
        let Some(entry) = self.directory.entries.get_mut(id) else {
            return;
        };
        let address = entry
            .address()
            .map(|(address, port)| (address.to_string(), port));
        if let Some((address, port)) = address {
            entry.checked = Some(Checked::new(address, port, Reach::Reachable));
            if let Some(host) = self.state.hosts.iter_mut().find(|host| host.id == *id) {
                host.reach = Reach::Reachable;
            }
        }
    }

    /// The user wants a fresh look, so settings that could not be read are tried again. Checks
    /// keep their limit.
    pub fn look_again(&mut self) {
        for entry in self.directory.entries.values_mut() {
            entry.failed = None;
        }
        self.look_up_hosts();
    }

    // Added and hidden hosts

    pub fn add_host(&mut self, host: AddedHost, asker: Asker) {
        self.read_hosts();
        if let Err(error) = self.may_add(&host) {
            return self.reply(asker, failed(error, ForeignText::default()));
        }
        let (paths, events) = (self.paths.clone(), self.events.clone());
        let late = asker.clone();
        let started = thread::Builder::new().spawn(move || {
            let tried = catch_unwind(AssertUnwindSafe(|| try_out(&paths, &host)));
            let result = tried.unwrap_or_else(|_| Err((Error::Other, String::new())));
            let _ = events.send(Event::Found(Found::Tried {
                asker: late,
                host: Box::new(host),
                result: result.map(Box::new),
            }));
        });
        if let Err(e) = started {
            self.reply(
                asker,
                failed(Error::Other, ForeignText::new(&e.to_string())),
            );
        }
    }

    fn may_add(&self, host: &AddedHost) -> Result<(), Error> {
        let invalid = |field, problem| Err(Error::InvalidValue { field, problem });
        if self.state.hosts_file_problem.is_some() {
            return Err(Error::CannotSave);
        }
        let id = HostId(host.name.clone());
        // Also by one that has left the config and is still connected: it has the same id.
        if self.knows(&id) || self.is_listed(&id) {
            return invalid(Field::Name, ValueProblem::Taken);
        }
        if let Err((field, problem)) = host.check() {
            return invalid(field, problem);
        }
        match &host.jump_host {
            Some(jump) if !self.is_listed(&HostId(jump.clone())) => {
                invalid(Field::JumpHost, ValueProblem::NotFound)
            }
            _ => Ok(()),
        }
    }

    fn keep_added(&mut self, host: AddedHost, settings: Settings) -> Outcome {
        self.read_hosts();
        // Again: something else can have changed while it was tried out.
        if let Err(error) = self.may_add(&host) {
            return failed(error, ForeignText::default());
        }
        let id = HostId(host.name.clone());
        let mut file = self.directory.file.clone();
        // From an earlier host of this name.
        file.hidden.remove(&host.name);
        file.added.push(host);
        if let Err(error) = self.save(file) {
            return failed(error, ForeignText::default());
        }
        self.take_settings(vec![(id.clone(), Ok(settings))]);
        self.look_up_hosts();
        Outcome::Done {
            tunnel_id: None,
            host_id: Some(id),
        }
    }

    pub fn remove_host(&mut self, id: &HostId) -> Outcome {
        self.read_hosts();
        let refuse = |error| failed(error, ForeignText::default());
        let Some(host) = self.state.hosts.iter().find(|host| host.id == *id) else {
            return refuse(Error::NotFound);
        };
        let is_added = host.source == HostSource::Added && self.is_listed(id);
        // A stopped one only waits for its connection, which would need this host.
        let is_active = |tunnel: &Tunnel| {
            self.runs.contains_key(&tunnel.id) && tunnel.status != TunnelStatus::Stopped
        };
        let runs = self.links.contains_key(id)
            || self.is_retrying(id)
            || (self.state.tunnels.iter()).any(|it| it.host_id == *id && is_active(it));
        let mut file = self.directory.file.clone();
        let goes_through = |entry: &Entry| {
            let settings = entry.settings.as_ref();
            settings.is_some_and(|settings| settings.jump_names().any(|name| name == id.0))
        };
        let is_needed = (file.added.iter()).any(|host| host.jump_host.as_ref() == Some(&id.0))
            || self.directory.entries.values().any(goes_through);
        if !is_added || runs || is_needed {
            return refuse(Error::NotPossible);
        }
        file.added.retain(|host| host.name != id.0);
        file.hidden.remove(&id.0);
        // The tunnels first: if this ends in between, none is left for another host that gets the
        // same name later.
        let removed = match self.saved.remove_host(id) {
            Ok(removed) => removed,
            Err(error) => return refuse(error),
        };
        if let Err(error) = self.save(file) {
            self.saved.bring_back(removed);
            return refuse(error);
        }
        // Without the host they can never start again.
        for tunnel in self.tunnels_that_run(id) {
            self.runs.remove(&tunnel);
        }
        self.state.tunnels.retain(|tunnel| tunnel.host_id != *id);
        self.drop_gone_hosts();
        done()
    }

    pub fn hide_host(&mut self, id: &HostId, hidden: bool) -> Outcome {
        self.read_hosts();
        let refuse = |error| failed(error, ForeignText::default());
        if !self.knows(id) {
            return refuse(Error::NotFound);
        }
        if self.state.hosts_file_problem.is_some() {
            return refuse(Error::CannotSave);
        }
        let mut file = self.directory.file.clone();
        let changed = match hidden {
            true => file.hidden.insert(id.0.clone()),
            false => file.hidden.remove(&id.0),
        };
        if changed && let Err(error) = self.save(file) {
            return refuse(error);
        }
        self.look_up_hosts();
        done()
    }

    fn save(&mut self, file: HostsFile) -> Result<(), Error> {
        file.write(&self.paths).map_err(|e| {
            log(&format!("cannot write hosts.json: {e}"));
            Error::CannotSave
        })?;
        self.read_hosts();
        Ok(())
    }
}

fn new_host(name: &str) -> Host {
    Host {
        id: HostId(name.to_string()),
        name: Label::new(name),
        source: HostSource::SshConfig,
        also_in_ssh_config: false,
        hidden: false,
        target: None,
        reach: Reach::NotChecked,
        connection: Connection::NotConnected,
        touch_key: None,
        scan: Scan::NotScanned,
    }
}

/// Everything about a new host that takes time: whether the key file is there, and what ssh
/// makes of it all.
fn try_out(paths: &Paths, host: &AddedHost) -> Result<Settings, (Error, String)> {
    let invalid = |field, problem| (Error::InvalidValue { field, problem }, String::new());
    if let Some(file) = &host.key_file {
        // Only whether it is there. It is never opened.
        match expand_home(file).map(fs::metadata) {
            Some(Ok(info)) if info.is_dir() => {
                return Err(invalid(Field::KeyFile, ValueProblem::NotAllowed));
            }
            Some(Ok(_)) => {}
            _ => return Err(invalid(Field::KeyFile, ValueProblem::NotFound)),
        }
    }
    let trial = Trial::new(paths, host).map_err(|e: io::Error| {
        log(&format!("cannot try out a host: {e}"));
        (Error::CannotSave, String::new())
    })?;
    let read = |name: &str| settings::read(trial.command(), name);
    let settings = read(&host.name).map_err(|text| (Error::Other, text))?;
    if let Some(field) = host.differs(&settings) {
        return Err(invalid(field, ValueProblem::NotAllowed));
    }
    if host.jump_host.is_some() {
        let mut way = vec![host.name.clone()];
        let mut left = 100;
        let ends = follow_jumps(&settings, &mut way, &mut left, &read);
        if !ends.map_err(|text| (Error::Other, text))? {
            return Err(invalid(Field::JumpHost, ValueProblem::NotAllowed));
        }
    }
    Ok(settings)
}

/// Whether every way through the jump hosts ends. ssh would start itself again without end.
fn follow_jumps(
    settings: &Settings,
    way: &mut Vec<String>,
    left: &mut usize,
    read: &impl Fn(&str) -> Result<Settings, String>,
) -> Result<bool, String> {
    for name in settings.jump_names() {
        if way.len() > MAX_JUMPS || *left == 0 || way.iter().any(|before| before == name) {
            return Ok(false);
        }
        *left -= 1;
        // In a jump host's name, ssh finds options of its own.
        if name.starts_with('-') {
            return Ok(false);
        }
        way.push(name.to_string());
        if !follow_jumps(&read(name)?, way, left, read)? {
            return Ok(false);
        }
        way.pop();
    }
    Ok(true)
}

/// Works on the items in threads and sends what comes back in groups, then `last` in any case.
/// An item without a result is left out. Whether it was started.
fn in_groups<T: Send + 'static, R: Send + 'static>(
    items: Vec<T>,
    at_once: usize,
    work: impl Fn(T) -> Option<R> + Send + Sync + 'static,
    events: SyncSender<Event>,
    found: impl Fn(Vec<R>) -> Found + Send + 'static,
    last: Found,
) -> bool {
    let run = move || {
        let send = |found| {
            let _ = events.send(Event::Found(found));
        };
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let threads = at_once.min(items.len());
            let items = Mutex::new(items.into_iter());
            let next = || items.lock().unwrap_or_else(PoisonError::into_inner).next();
            let (results, collected) = channel();
            thread::scope(|scope| {
                for _ in 0..threads {
                    let (results, next, work) = (results.clone(), &next, &work);
                    let thread = move || {
                        while let Some(item) = next() {
                            if let Some(result) = work(item) {
                                let _ = results.send(result);
                            }
                        }
                    };
                    // With fewer threads it only takes longer, and without any it is tried
                    // again later.
                    let _ = thread::Builder::new().spawn_scoped(scope, thread);
                }
                drop(results);
                while let Ok(first) = collected.recv() {
                    let mut group = vec![first];
                    let until = Instant::now() + COLLECT;
                    while let Ok(more) =
                        collected.recv_timeout(until.saturating_duration_since(Instant::now()))
                    {
                        group.push(more);
                    }
                    send(found(group));
                }
            });
        }));
        send(last);
    };
    thread::Builder::new().spawn(run).is_ok()
}
