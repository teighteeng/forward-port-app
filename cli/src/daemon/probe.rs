//! Opens a port of this machine on the server, like `ssh -R`, and finds out who can connect to
//! it. With `GatewayPorts yes` on the server, a port is open to anyone from its first moment, so
//! a probe that leads nowhere goes first. Runs in the thread of a connection, see [`link`].
//!
//! [`link`]: super::link

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::journal::{Entry, Exposed, Phase};
use super::link::{Report, Reporter, is_refusal, text, why_unknown};
use super::log;
use crate::proto::action::{OpenTo, ShownProgram};
use crate::proto::state::{
    Answering, CannotTell, ClosedReason, PortUser, Refusal, Scan, WhoCanConnect,
};
use crate::proto::{ForeignText, Label, TunnelId};
use crate::scan;
use crate::ssh::master::Master;

/// Nothing listens there, and if something did, it would be no program of the user.
const NOWHERE: &str = "127.0.0.1:1";

/// For the server to let go of the port that this expose had on an earlier connection.
const RELEASE_LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Expose {
    pub local_port: u16,
    pub server_port: u16,
    pub open_to: OpenTo,
    /// The program that the user exposed. Missing when they do it now.
    pub behind: Option<Behind>,
    /// It was open before, and somebody waits for it: gives the server a moment to let go of the
    /// port. When nobody waits, the daemon tries again later, and other tunnels do not wait.
    pub waits_for_release: bool,
    /// It is for one program, or it starts at login, so nobody would notice another one in its
    /// place. It opens to anyone only when a scan can tell which program is there, or that none is.
    pub has_to_see: bool,
    /// Set when somebody stops it, so that it does not have to come to its end first.
    pub stopped: Arc<AtomicBool>,
}

impl Expose {
    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    /// Closing needs exactly the same text.
    fn argument(&self, server_port: u16, target: &str) -> String {
        let address = match self.open_to {
            OpenTo::ServerOnly => "localhost",
            OpenTo::Anyone => "*",
        };
        format!("{address}:{server_port}:{target}")
    }
}

/// The program that has the local port. By its name: a dev server gets another process number
/// with every restart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Behind {
    /// Missing when it is not visible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<Label>,
}

impl From<ShownProgram> for Behind {
    fn from(shown: ShownProgram) -> Self {
        Self {
            program: shown.name,
        }
    }
}

/// What a scan of this machine says about the local port of an expose.
#[derive(Debug, Clone, PartialEq)]
pub struct Here {
    pub answering: Answering,
    pub behind: Option<Behind>,
    /// Where the tunnel leads. Missing when nothing listened as it opened: then it is
    /// `localhost`, which can be both.
    pub address: Option<IpAddr>,
}

impl Here {
    /// `address` is where the tunnel leads. If two programs can answer, the one that was not
    /// there `before` counts.
    pub fn look(scan: &Scan, port: u16, address: Option<IpAddr>, before: Option<&Behind>) -> Self {
        let mut rows = Vec::new();
        match address {
            Some(address) => rows.extend(scan::listens_on(scan, port, address)),
            None => {
                let both: [IpAddr; 2] = [[127, 0, 0, 1].into(), [0, 0, 0, 0, 0, 0, 0, 1].into()];
                rows.extend(both.iter().filter_map(|&a| scan::listens_on(scan, port, a)));
            }
        }
        let is_new = |program: &Option<Label>| before.is_some_and(|b| b.program != *program);
        let row = rows.iter().find(|row| is_new(&row.program));
        let row = row.or(rows.first());
        Self {
            answering: match row {
                Some(_) => Answering::Yes,
                None if scan::is_complete_for(scan, port) => Answering::No,
                None => Answering::NotChecked,
            },
            behind: row.map(|row| Behind {
                program: row.program.clone(),
            }),
            address,
        }
    }

    /// Before the port opens, when it is not decided yet where it leads.
    fn first_look(spec: &Expose) -> Self {
        let here = Self::first_look_once(spec);
        let had_name = |behind: &Behind| behind.program.is_some();
        let has_lost_name = spec.behind.as_ref().is_some_and(had_name)
            && !here.behind.as_ref().is_none_or(had_name);
        // A scan can miss the name of a program that starts at that moment, or fail once.
        match has_lost_name || here.is_blind_for(spec) {
            true => Self::first_look_once(spec),
            false => here,
        }
    }

    /// Whether no scan can tell which program has the port, or that none has.
    pub fn is_blind(&self) -> bool {
        self.answering == Answering::NotChecked
    }

    fn is_blind_for(&self, spec: &Expose) -> bool {
        spec.has_to_see && spec.open_to == OpenTo::Anyone && self.is_blind()
    }

    fn first_look_once(spec: &Expose) -> Self {
        Self::look_first(&scan::this_machine(), spec.local_port, spec.behind.as_ref())
    }

    /// Where a tunnel would lead that opens now, and what is there.
    pub fn look_first(scan: &Scan, port: u16, before: Option<&Behind>) -> Self {
        let address = scan::reached_by(scan, port).map(|(_, address)| address);
        Self::look(scan, port, address, before)
    }
}

/// What ssh has to close. Shared, so that a port stops answering at once, and not only when the
/// thread of the connection gets to it.
pub struct Forwarded {
    argument: String,
    cancelled: OnceLock<bool>,
}

impl Forwarded {
    pub fn new(argument: String) -> Arc<Self> {
        Arc::new(Self {
            argument,
            cancelled: OnceLock::new(),
        })
    }

    /// Whether ssh had nothing to say about it. Only the first call asks it: a second one would
    /// hear that there is no such port. The others wait for that answer.
    pub fn cancel(&self, master: &Master) -> bool {
        *(self.cancelled).get_or_init(|| is_cancelled(master, &self.argument))
    }
}

/// A port that is open on the server.
pub struct Opened {
    forwarded: Arc<Forwarded>,
    server_port: u16,
    /// Where it listens, from the scan right after it opened.
    ours: Vec<Label>,
    /// Otherwise a scan without the port proves nothing: some tools see no port at all.
    tool_sees: bool,
}

impl Opened {
    /// One from an earlier daemon.
    pub fn adopted(forwarded: Arc<Forwarded>, server_port: u16, ours: Vec<Label>) -> Self {
        Self {
            forwarded,
            server_port,
            tool_sees: !ours.is_empty(),
            ours,
        }
    }
}

pub struct Open {
    pub opened: Opened,
    pub who: WhoCanConnect,
    pub here: Here,
    /// Where the port listens on the server. Empty when no scan showed it.
    pub ours: Vec<Label>,
    /// Scans that started before this moment say nothing about the port.
    pub since: Instant,
}

/// Nothing is left of it on the server.
pub struct NotOpen {
    pub why: Why,
    /// The whole connection had to be closed to be sure of that.
    pub connection_ended: bool,
}

pub enum Why {
    Refused(Refusal, ForeignText),
    Closed(ClosedReason, Here),
    /// No scan could tell which program has the local port. Nothing was opened, also no probe.
    Blind,
    Stopped,
}

impl NotOpen {
    fn new(why: Why) -> Self {
        Self {
            why,
            connection_ended: false,
        }
    }

    fn refused(reason: Refusal, ssh_text: &str) -> Self {
        Self::new(Why::Refused(reason, ForeignText::new(ssh_text)))
    }

    fn connection_ended(ssh_text: &str) -> Self {
        Self {
            connection_ended: true,
            ..Self::refused(Refusal::Other, ssh_text)
        }
    }
}

pub fn open(
    master: &Master,
    tunnel: &TunnelId,
    spec: &Expose,
    reporter: &Reporter,
) -> Result<Open, NotOpen> {
    let here = Here::first_look(spec);
    if here.is_blind_for(spec) {
        log("no scan can tell which program has the local port: it stays closed");
        return Err(NotOpen::new(Why::Blind));
    }
    // The agreement was about another program.
    let is_other = spec.open_to == OpenTo::Anyone
        && match (&spec.behind, &here.behind) {
            (Some(before), Some(now)) => before != now,
            _ => false,
        };

    let before = scan_when_released(master, spec);
    if let Some(user) = taken(&before, spec.server_port) {
        return Err(NotOpen::refused(user, ""));
    }
    // Trying again does not help there.
    let cannot_scan = matches!(before, Scan::NoTool | Scan::NoShell);
    let look = || match cannot_scan {
        true => before.clone(),
        false => scan::server(master),
    };
    if spec.is_stopped() {
        return Err(NotOpen::new(Why::Stopped));
    }

    let (who, saw_probe) = try_out(master, spec, &before, look, reporter)?;
    if spec.is_stopped() {
        return Err(NotOpen::new(Why::Stopped));
    }
    let cannot_tell = ClosedReason::CannotTell {
        cause: match cannot_scan {
            true => CannotTell::NoScan,
            false => CannotTell::UnclearScan,
        },
    };
    let reason = match (who, spec.open_to) {
        (WhoCanConnect::ServerOnly, _) => None,
        (_, OpenTo::Anyone) => is_other.then_some(ClosedReason::ProgramChanged),
        (WhoCanConnect::NotConfirmed, OpenTo::ServerOnly) => Some(cannot_tell.clone()),
        (_, OpenTo::ServerOnly) => Some(ClosedReason::WouldOpenToAnyone),
    };
    if let Some(reason) = reason {
        return Err(NotOpen::new(Why::Closed(reason, here)));
    }

    let target = scan::target(here.address, spec.local_port);
    let forwarded = Forwarded::new(spec.argument(spec.server_port, &target));
    let written = reporter.opens(Entry {
        id: tunnel.clone(),
        host_id: reporter.host_id.clone(),
        phase: Phase::Opening,
        was_open: false,
        local_port: spec.local_port,
        server_port: spec.server_port,
        argument: forwarded.argument.clone(),
        address: here.address,
        expose: Some(Exposed {
            open_to: spec.open_to,
            behind: spec.behind.clone().or_else(|| here.behind.clone()),
            ours: vec![],
        }),
        auto_reconnect: None,
        starting: false,
    });
    written.map_err(|text| NotOpen::refused(Refusal::Other, &text))?;
    if let Err(text) = remote_forward(master, &forwarded.argument)? {
        return Err(why_refused(master, spec, &look(), &text));
    }
    let since = Instant::now();
    reporter.send(Report::Unchecked(tunnel.clone(), forwarded.clone()));
    // Its time limit is also the one for a port that nobody has confirmed.
    let now = look();
    let who = scan::who_can_connect(&before, &now, spec.server_port);
    let ours = scan::opened_since(&before, &now, spec.server_port);
    let opened = Opened {
        forwarded,
        server_port: spec.server_port,
        // When it is stopped meanwhile, it can be gone before the scan. Then the probe tells
        // whether the tool sees anything.
        tool_sees: !ours.is_empty() || (spec.is_stopped() && saw_probe),
        ours,
    };
    let reason = match (who, spec.open_to) {
        _ if spec.is_stopped() => None,
        (WhoCanConnect::Anyone | WhoCanConnect::NotConfirmed, OpenTo::Anyone) if is_other => {
            Some(ClosedReason::ProgramChanged)
        }
        (WhoCanConnect::ServerOnly, _) | (_, OpenTo::Anyone) => {
            return Ok(Open {
                ours: opened.ours.clone(),
                opened,
                who,
                here,
                since,
            });
        }
        (WhoCanConnect::NotConfirmed, _) => Some(cannot_tell),
        _ => Some(ClosedReason::OpenedToAnyone),
    };
    // The port is closed when this is over, whatever the server says.
    let connection_ended = !close(master, &opened);
    if connection_ended {
        master.close();
    }
    let why = reason.map_or(Why::Stopped, |reason| Why::Closed(reason, here));
    Err(NotOpen {
        why,
        connection_ended,
    })
}

/// Whether nothing is left of the port for certain. ssh can fail here and still exit with 0
/// (tested), and it never hears whether the server did it. A connection through the port that is
/// still open survives all this.
pub fn close(master: &Master, opened: &Opened) -> bool {
    opened.forwarded.cancel(master)
        && opened.tool_sees
        && scan::is_port_unused(master, opened.server_port, &opened.ours) == Some(true)
}

fn is_cancelled(master: &Master, argument: &str) -> bool {
    let output = master.control(&["-O", "cancel", "-R", argument]);
    output.is_ok_and(|output| output.status.success() && text(&output).trim().is_empty())
}

/// Opens a port that leads nowhere at the same listening address, looks who could connect, and
/// closes it again. Also tells whether the scan showed it at all.
fn try_out(
    master: &Master,
    spec: &Expose,
    before: &Scan,
    look: impl Fn() -> Scan,
    reporter: &Reporter,
) -> Result<(WhoCanConnect, bool), NotOpen> {
    let argument = spec.argument(0, NOWHERE);
    let cannot_write = |text: String| NotOpen::refused(Refusal::Other, &text);
    (reporter.probes(Some(&argument))).map_err(cannot_write)?;
    let printed = match remote_forward(master, &argument)? {
        Ok(printed) => printed,
        Err(text) => {
            let _ = reporter.probes(None);
            return Err(NotOpen::refused(Refusal::ServerSaidNo, &text));
        }
    };
    let port: Option<u16> = printed
        .split_whitespace()
        .find_map(|word| word.parse().ok());
    let Some(port) = port else {
        // It is open, but nobody knows where.
        master.close();
        return Err(NotOpen::connection_ended(&printed));
    };
    reporter.send(Report::Probe(port));
    let now = look();
    let who = scan::who_can_connect(before, &now, port);
    let probe = scan::addresses(&now, port);
    // With the port that it got, ssh would leave it open (tested).
    let is_closed = is_cancelled(master, &argument)
        // It leads nowhere, so a scan that cannot tell is no reason to close the connection. Nor
        // is another program that got the port right after it: that has other addresses.
        && !still_listens(&probe, &scan::addresses(&look(), port));
    if !is_closed {
        log("a probe may still be open: closing its connection");
        master.close();
        return Err(NotOpen::connection_ended(""));
    }
    let _ = reporter.probes(None);
    reporter.send(Report::ProbeClosed);
    Ok((who, !probe.is_empty()))
}

/// If nobody saw the probe, whatever listens there now can be it.
fn still_listens(probe: &[Label], after: &[Label]) -> bool {
    !after.is_empty() && probe.iter().all(|address| after.contains(address))
}

/// What ssh printed, or its text when the server said no.
fn remote_forward(master: &Master, argument: &str) -> Result<Result<String, String>, NotOpen> {
    let result = master.control_server(&["-O", "forward", "-R", argument]);
    match result {
        Ok(output) if output.status.success() => {
            Ok(Ok(String::from_utf8_lossy(&output.stdout).into_owned()))
        }
        Ok(output) if is_refusal(&output) => Ok(Err(text(&output))),
        result => {
            // It may have opened it, or do that later, when nobody knows about it any more.
            master.close();
            Err(NotOpen::connection_ended(&why_unknown(result)))
        }
    }
}

/// The scan before anything opens.
fn scan_when_released(master: &Master, spec: &Expose) -> Scan {
    let deadline = Instant::now() + RELEASE_LIMIT;
    loop {
        let scan = scan::server(master);
        let is_ours = spec.waits_for_release && taken(&scan, spec.server_port).is_some();
        if !is_ours || spec.is_stopped() || Instant::now() > deadline {
            return scan;
        }
        thread::sleep(Duration::from_millis(300));
    }
}

/// Also when only one of IPv4 and IPv6 has it: the server would then open the other one, and
/// say that all is well.
fn taken(scan: &Scan, port: u16) -> Option<Refusal> {
    let Scan::Done { ports, .. } = scan else {
        return None;
    };
    let row = ports.iter().find(|row| row.port == port)?;
    Some(Refusal::ServerPortTaken {
        used_by: PortUser::Program {
            name: row.program.clone(),
        },
    })
}

/// The server gives no reason. It did open the probe, so it is about this port.
fn why_refused(master: &Master, spec: &Expose, now: &Scan, ssh_text: &str) -> NotOpen {
    let reason = match taken(now, spec.server_port) {
        Some(taken) => taken,
        None if spec.server_port < 1024 && scan::is_root(master) != Some(true) => {
            Refusal::ServerPortNeedsRoot
        }
        None if scan::is_complete_for(now, spec.server_port) => Refusal::ServerSaidNo,
        // Most likely taken, but nobody can see that.
        None => Refusal::Other,
    };
    NotOpen::refused(reason, ssh_text)
}
