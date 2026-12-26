//! `session.json`: what this daemon has open, for the next one after a crash. ssh cannot list the
//! ports of a connection, so what is not in here is open and nobody knows it.
//!
//! - **Before** ssh is asked to open or to close a port, that is written here, and without that
//!   nothing opens. A port that is `opening` or `closing` after a crash may be open or not, and so
//!   may a probe: nobody knows, so the next daemon closes its whole connection.
//! - The thread of a connection writes what it is about to open. All the rest comes from the
//!   daemon's own thread, in [`Daemon::write_journal`], after every event and before any client
//!   hears of it.
//! - A file that cannot be written is deleted: without one, the next daemon closes everything. In
//!   a folder that cannot be written, the text is put into the old file. If even that fails, the old
//!   one still says that a port is open, so a stop is not answered with "done", and every 2
//!   seconds it is tried again.
//! - One from a newer build is replaced like a damaged one: every connection from before is closed
//!   by then, so nothing in it is true any more. Left alone, it would make that newer build open
//!   ports again that the user has closed meanwhile.
//!
//! The file does not have to survive a crash of the system, because no connection does.

use std::fs;
use std::io::{self, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use super::expose::Closing;
use super::probe::Behind;
use super::{Daemon, log};
use crate::paths::{Paths, replace_file_fast};
use crate::proto::action::OpenTo;
use crate::proto::state::{Direction, Tunnel, TunnelStatus};
use crate::proto::{HostId, Label, TunnelId};

/// Raise it when an older build could not read the file or would not know that something is open.
const VERSION: u64 = 1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// Which start of the system it is from. Missing when the system does not tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot: Option<String>,
    pub connections: Vec<Connection>,
    /// In the order they were made.
    pub tunnels: Vec<Entry>,
}

/// One that is logged in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    pub host_id: HostId,
    /// Of its ssh.
    pub pid: u32,
    /// The `-R` text of a probe that may be open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<String>,
    /// Whether somebody had to type or touch something for its login. Missing when that is not
    /// known, and then it counts as yes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_somebody: Option<bool>,
    /// Tells it from earlier ones of the same host. Only for this daemon.
    #[serde(skip)]
    pub number: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: TunnelId,
    pub host_id: HostId,
    pub phase: Phase,
    /// It was open before, so the user has seen it and wants it back, or it is a saved one that
    /// starts at login.
    pub was_open: bool,
    pub local_port: u16,
    pub server_port: u16,
    /// What ssh got after `-L` or `-R`. Closing needs exactly the same text.
    pub argument: String,
    /// Where it leads, as the machine there sees it. Missing for `localhost`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<IpAddr>,
    /// Missing for a forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expose: Option<Exposed>,
    /// Its own setting. Missing when an older build wrote it, and then it counts as yes. For a
    /// saved tunnel, `saved.json` has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_reconnect: Option<bool>,
    /// It starts at login and was not open since, see [`super::hosts::Run::starting`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starting: bool,
}

impl Entry {
    /// Of a saved one that starts at login. ssh has not been asked for anything yet.
    pub fn waiting(tunnel: &Tunnel, behind: Option<Behind>) -> Self {
        let exposed = |open_to| Exposed {
            open_to,
            behind,
            ours: vec![],
        };
        Self {
            id: tunnel.id.clone(),
            host_id: tunnel.host_id.clone(),
            phase: Phase::Waiting,
            was_open: true,
            local_port: tunnel.local_port,
            server_port: tunnel.server_port,
            argument: String::new(),
            address: None,
            expose: match tunnel.direction {
                Direction::Forward => None,
                Direction::Expose { asked_for, .. } => Some(exposed(asked_for)),
            },
            auto_reconnect: Some(tunnel.auto_reconnect),
            starting: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Its connection is not there yet, so the port is closed.
    Waiting,
    Opening,
    Open,
    Closing,
}

/// What protects an expose, see [`super::expose::Watch`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exposed {
    pub open_to: OpenTo,
    /// The program that the user agreed to. Missing when there was none yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<Behind>,
    /// Where the port listens on the server. Empty when no scan has shown it.
    pub ours: Vec<Label>,
}

#[derive(Serialize)]
struct Stored<'a> {
    version: u64,
    #[serde(flatten)]
    session: &'a Session,
}

#[derive(Deserialize)]
struct Version {
    version: u64,
}

#[derive(Debug, PartialEq)]
pub enum Found {
    Session(Session),
    Nothing,
    NeedsNewerBuild,
    Damaged,
}

fn parse(text: &[u8]) -> Found {
    let Ok(Version { version }) = serde_json::from_slice(text) else {
        return Found::Damaged;
    };
    if version > VERSION {
        return Found::NeedsNewerBuild;
    }
    serde_json::from_slice(text).map_or(Found::Damaged, Found::Session)
}

pub fn read(paths: &Paths) -> Found {
    match fs::read(paths.session_file()) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Found::Nothing,
        Err(_) => Found::Damaged,
    }
}

/// For when nobody is left who could go on with it.
pub fn delete(paths: &Paths) {
    let _ = fs::remove_file(paths.session_file());
}

/// Not in one step: half of it counts as damaged, and then the next daemon closes everything.
fn overwrite(file: &Path, text: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(file)?;
    // Without room for it, the file is at least empty now.
    let _ = file.write_all(text);
    Ok(())
}

/// Shared with the threads of the connections.
pub struct Journal {
    file: PathBuf,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    session: Session,
    /// The file does not say the same.
    is_unwritten: bool,
    /// And it still has tunnels that the next daemon would open again.
    is_misleading: bool,
    /// Nothing may open any more.
    is_over: bool,
}

impl Journal {
    /// Leaves the file as it is until something changes.
    pub fn new(paths: &Paths) -> Self {
        Self {
            file: paths.session_file(),
            now: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An error means that the change is not in the file.
    fn change(&self, change: impl FnOnce(&mut Session)) -> io::Result<()> {
        let mut now = self.lock();
        if now.is_over {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let before = now.session.clone();
        change(&mut now.session);
        match now.is_unwritten || now.session != before {
            true => self.write(&mut now),
            false => Ok(()),
        }
    }

    fn write(&self, now: &mut Now) -> io::Result<()> {
        let stored = Stored {
            version: VERSION,
            session: &now.session,
        };
        let mut text = serde_json::to_vec_pretty(&stored)?;
        text.push(b'\n');
        let written = replace_file_fast(&self.file, &text);
        now.is_misleading = false;
        if let Err(e) = &written {
            // The old one would let a daemon trust what is not true any more.
            if fs::remove_file(&self.file).is_err() && overwrite(&self.file, &text).is_err() {
                let left = fs::read(&self.file).map(|text| parse(&text));
                now.is_misleading =
                    matches!(left, Ok(Found::Session(left)) if !left.tunnels.is_empty());
            }
            if !now.is_unwritten {
                log(&format!("cannot write session.json, so nothing opens: {e}"));
            }
        }
        now.is_unwritten = written.is_err();
        written
    }

    /// Whether a daemon after a crash would open again what is closed.
    pub fn is_misleading(&self) -> bool {
        self.lock().is_misleading
    }

    /// What the last daemon has left and this one goes on with.
    pub fn begin(&self, session: Session) {
        let mut now = self.lock();
        now.session = session;
        let _ = self.write(&mut now);
    }

    /// Somebody ends the daemon, so the next one must not open anything again.
    pub fn end(&self) {
        let mut now = self.lock();
        now.session = Session::default();
        now.is_over = true;
        let _ = self.write(&mut now);
    }

    /// The login of this connection has worked.
    pub fn connected(&self, host_id: &HostId, number: u64, pid: u32) {
        let _ = self.change(|session| {
            session.connections.retain(|it| it.host_id != *host_id);
            session.connections.push(Connection {
                host_id: host_id.clone(),
                pid,
                probe: None,
                // The daemon knows it a moment later.
                needs_somebody: None,
                number,
            });
        });
    }

    /// Only for a connection that is still the one of its host.
    fn about_to(
        &self,
        host_id: &HostId,
        number: u64,
        change: impl FnOnce(&mut Session, usize),
    ) -> io::Result<()> {
        let mut has_it = false;
        self.change(|session| {
            let mut connections = session.connections.iter();
            let place = connections.position(|it| it.host_id == *host_id && it.number == number);
            if let Some(place) = place {
                has_it = true;
                change(session, place);
            }
        })?;
        match has_it {
            true => Ok(()),
            false => Err(io::ErrorKind::NotConnected.into()),
        }
    }

    /// Nothing may open if this fails.
    pub fn opens(&self, number: u64, entry: Entry) -> io::Result<()> {
        self.about_to(&entry.host_id.clone(), number, |session, _| {
            let mut tunnels = session.tunnels.iter_mut();
            match tunnels.find(|it| it.id == entry.id) {
                Some(before) => {
                    *before = Entry {
                        was_open: before.was_open,
                        auto_reconnect: before.auto_reconnect,
                        starting: before.starting,
                        ..entry
                    };
                }
                None => session.tunnels.push(entry),
            }
        })
    }

    /// The same for a probe. None when it is closed for certain.
    pub fn probes(&self, host_id: &HostId, number: u64, probe: Option<&str>) -> io::Result<()> {
        self.about_to(host_id, number, |session, place| {
            session.connections[place].probe = probe.map(String::from);
        })
    }
}

impl Daemon {
    /// Brings the journal to what the state says. Only what is about to open is not here, but in
    /// [`Journal::opens`].
    pub fn write_journal(&self) {
        let _ = self.journal.change(|session| {
            session.connections.retain_mut(|it| {
                let link = self.links.get(&it.host_id);
                let Some(link) = link.filter(|link| link.number == it.number) else {
                    return false;
                };
                if link.is_connected() {
                    it.needs_somebody = Some(link.needs_somebody);
                }
                true
            });
            session.tunnels.retain_mut(|entry| {
                let Some(run) = self.runs.get(&entry.id) else {
                    return false;
                };
                (entry.was_open, entry.starting) = (!run.new, run.starting);
                let mut tunnels = self.state.tunnels.iter();
                let tunnel = tunnels.find(|it| it.id == entry.id);
                let is_open = tunnel.is_some_and(|it| it.status == TunnelStatus::Open);
                entry.auto_reconnect = tunnel.map(|it| it.auto_reconnect);
                let why = run.watch.as_ref().and_then(|watch| watch.closing.as_ref());
                if !run.sent {
                    entry.phase = Phase::Waiting;
                } else if !run.stop_askers.is_empty() || matches!(why, Some(Closing::Until(_))) {
                    entry.phase = Phase::Closing;
                } else if why.is_some() {
                    // It may be open or not, like one that closes, but it comes back.
                    entry.phase = Phase::Opening;
                } else if is_open {
                    entry.phase = Phase::Open;
                }
                // Its port can have changed since. Also when it is sent: until its job starts, this
                // entry is still the one from before.
                if let (Phase::Waiting, Some(tunnel)) = (entry.phase, tunnel) {
                    entry.local_port = tunnel.local_port;
                    entry.server_port = tunnel.server_port;
                }
                // Before that, the watch does not know it yet.
                if let (Phase::Open, Some(exposed), Some(watch)) =
                    (entry.phase, &mut entry.expose, &run.watch)
                {
                    exposed.behind.clone_from(&watch.behind);
                    exposed.ours.clone_from(&watch.ours);
                }
                true
            });
        });
    }
}

/// Which start of the system this is. No connection survives the end of one.
#[cfg(target_os = "macos")]
pub fn this_boot() -> Option<String> {
    let mut text = [0u8; 64];
    let mut size = text.len();
    // SAFETY: the name ends with a zero, and the call writes at most `size` bytes into `text`.
    let result = unsafe {
        libc::sysctlbyname(
            c"kern.bootsessionuuid".as_ptr(),
            text.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    let text = std::ffi::CStr::from_bytes_until_nul(&text).ok()?;
    let text = text.to_str().ok().filter(|text| !text.is_empty())?;
    (result == 0).then(|| text.to_string())
}

#[cfg(not(target_os = "macos"))]
pub fn this_boot() -> Option<String> {
    let text = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(text.trim().to_string()).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(expose: Option<Exposed>) -> Entry {
        Entry {
            id: "t1".into(),
            host_id: "rig".into(),
            phase: Phase::Open,
            was_open: true,
            local_port: 3000,
            server_port: 3001,
            argument: "localhost:3001:[::1]:3000".into(),
            address: Some("::1".parse().unwrap()),
            expose,
            auto_reconnect: Some(false),
            starting: false,
        }
    }

    fn session() -> Session {
        // A program without a name is not the same as no program.
        let exposed = |behind| Exposed {
            open_to: OpenTo::Anyone,
            behind,
            ours: vec!["127.0.0.1".into()],
        };
        let name = |program| Some(Behind { program });
        Session {
            boot: Some("x".into()),
            connections: vec![Connection {
                host_id: "rig".into(),
                pid: 12,
                probe: Some("localhost:0:127.0.0.1:1".into()),
                needs_somebody: Some(false),
                number: 0,
            }],
            tunnels: vec![
                entry(None),
                entry(Some(exposed(None))),
                entry(Some(exposed(name(None)))),
                entry(Some(exposed(name(Some("node".into()))))),
            ],
        }
    }

    #[test]
    fn what_was_written_is_read_again() {
        let text = |version| {
            let session = &session();
            serde_json::to_string(&Stored { version, session }).unwrap()
        };
        let ours = text(VERSION);
        assert_eq!(parse(ours.as_bytes()), Found::Session(session()));
        // From a build that did not have the setting yet.
        let older = ours.replace(",\"auto_reconnect\":false", "");
        let Found::Session(read) = parse(older.as_bytes()) else {
            panic!("{older}");
        };
        assert!(read.tunnels.iter().all(|it| it.auto_reconnect.is_none()));
        let newer = text(VERSION + 1);
        assert_eq!(parse(newer.as_bytes()), Found::NeedsNewerBuild);
        // Even if nothing else in it makes sense here.
        let newer = br#"{"version":2,"tunnels":"x"}"#;
        assert_eq!(parse(newer), Found::NeedsNewerBuild);
        let unknown = ours.replace("\"open\"", "\"ajar\"");
        for bad in ["", "[]", "{}", r#"{"version":1}"#, &ours[..200], &unknown] {
            assert_eq!(parse(bad.as_bytes()), Found::Damaged, "{bad}");
        }
        assert!(this_boot().is_some());
        assert_eq!(this_boot(), this_boot());
    }
}
