//! Everything the screens show, sent whole after every change. The same for every client.
//!
//! What only one screen knows stays out: the selected row, filters, open dialogs, and forms
//! that are not sent yet.

use serde::{Deserialize, Serialize};

use super::action::OpenTo;
use super::hello::ClientKind;
use super::ids::{ClientId, HostId, TunnelId};
use super::text::{ForeignText, Label};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// In the order of the SSH config, then the added ones. Hidden hosts are included.
    pub hosts: Vec<Host>,
    /// Of all hosts, running or saved, in the order they were made. The host of each one is in
    /// `hosts`: a host that leaves the SSH config stays there while it has a tunnel.
    pub tunnels: Vec<Tunnel>,
    /// The programs listening on this machine, without the ports of our own forwards.
    pub local_scan: Scan,
    pub settings: Settings,
    pub warnings: Vec<Warning>,
    /// Why no added host is listed and no host is hidden: `hosts.json` cannot be used. It is
    /// left alone, and until it can be used, adding and hiding fail with `cannot_save`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosts_file_problem: Option<FileProblem>,
    /// Only ever `damaged`: `saved.json` could not be read when the daemon started, so the tunnels
    /// that were saved in it are not listed. Before anything is saved again, a copy of it is made
    /// next to it (`saved.damaged-<time>.json`), and then this goes away. A file from a newer
    /// build is the warning `saved_tunnels_need_newer_build` instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_file_problem: Option<FileProblem>,
    /// Why `settings` are the defaults: `settings.json` could not be used. A damaged one
    /// is treated like a damaged `saved.json`. One from a newer build is left alone, and until it
    /// can be used, changing a setting fails with `cannot_save`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_file_problem: Option<FileProblem>,
}

/// Why a file in the state folder cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileProblem {
    NeedsNewerBuild,
    /// It cannot be read, or it has a value that the action for it would refuse. Also every
    /// problem that this build does not know.
    #[serde(other)]
    Damaged,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// From 5 to 3600.
    pub scan_every_seconds: u32,
    /// Whether a new tunnel reconnects by itself. Each tunnel has its own setting after that.
    pub auto_reconnect: bool,
}

/// About the app as a whole. In the list for as long as it is true.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Warning {
    /// macOS may be blocking the local network. These hosts could not be checked.
    LocalNetwork { host_ids: Vec<HostId> },
    /// `PATH` and the key agent come from a client instead of the login shell.
    LoginShell { problem: LoginShellProblem },
    /// `saved.json` is from a newer build. It is left alone and no saved tunnel is listed. Saving
    /// one fails with `cannot_save`.
    SavedTunnelsNeedNewerBuild,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginShellProblem {
    TimedOut,
    Failed,
}

// Hosts

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Host {
    pub id: HostId,
    pub name: Label,
    pub source: HostSource,
    /// For an added host: the SSH config also has a host with this name, and this one is used.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub also_in_ssh_config: bool,
    pub hidden: bool,
    /// Missing when the settings are not read, because reading them can run commands from
    /// the SSH config.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    pub reach: Reach,
    pub connection: Connection,
    /// ssh waits until somebody touches this security key, named by its type and fingerprint.
    /// Only a notice: there is nothing to answer, and it goes away by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub touch_key: Option<Label>,
    /// The programs listening on the server, without the ports of our own exposes.
    pub scan: Scan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostSource {
    SshConfig,
    /// By hand in this program, so it can be removed.
    Added,
}

/// The settings ssh ends up with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub user: Label,
    pub address: Label,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jump_host: Option<Label>,
}

/// Whether the SSH port answers, checked without a login. Says nothing about the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// Not yet, or not possible, for example behind a jump host.
    NotChecked,
    Reachable,
    Unreachable,
}

/// The shared connection of a host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Connection {
    /// Nobody asked for one, or it was closed on request.
    NotConnected,
    Connecting,
    /// A question for the user is open at this client. Compare the id with the one from
    /// `welcome`: the same means here, another one means "from the terminal" and so on.
    LoggingIn {
        client_id: ClientId,
        client: ClientKind,
    },
    Connected {
        response_ms: u32,
    },
    /// It dropped and is being tried again, without questions.
    Reconnecting {
        attempt: u32,
        cause: DropCause,
    },
    /// It dropped and cannot come back without the user.
    NeedsLogin,
    /// It dropped and automatic reconnect is off.
    Dropped,
    Failed {
        reason: ConnectFailure,
        #[serde(default, skip_serializing_if = "ForeignText::is_empty")]
        ssh_text: ForeignText,
    },
    /// The host key is not the saved one. There is no way to accept it here.
    HostKeyChanged {
        key_type: Label,
        /// Missing when the saved key cannot be read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        saved_fingerprint: Option<Label>,
        fingerprint: Label,
        /// Removes the saved key. Ready to paste into a shell, quotes included.
        remove_command: Label,
        /// The jump host whose key it is. Missing when it is the key of the host itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        jump_host: Option<Label>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DropCause {
    ConnectionLost,
    NetworkChanged,
    WokeUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectFailure {
    /// No answer from the address.
    Unreachable,
    /// The machine answers, but not on this port.
    PortClosed,
    NameNotFound,
    /// The server accepted none of the keys or answers.
    LoginRefused,
    /// See [`Connection::HostKeyChanged`].
    HostKeyChanged,
    /// Only ssh's own text says more.
    Other,
}

// Scans

/// Which ports listen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Scan {
    /// No connection, or no reason to scan: no client shows the host and it has no running
    /// tunnel.
    NotScanned,
    /// The first one is running. A later one keeps the `done` before it.
    Scanning,
    Done {
        scanned_at: u64,
        /// By port number, then by address as text. A port is there twice when two programs
        /// have it on different addresses.
        ports: Vec<ListeningPort>,
        /// How many more there were that did not fit in [`Scan::MAX_BYTES`].
        ports_left_out: u32,
        /// The tool cannot see every port, so one that is missing may still be there. Left out
        /// when it can.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        may_miss_ports: bool,
    },
    /// The login works, but the server runs no commands.
    NoShell,
    /// No tool for it is installed: neither `ss` nor `netstat` nor `lsof`.
    NoTool,
    Failed {
        #[serde(default, skip_serializing_if = "ForeignText::is_empty")]
        ssh_text: ForeignText,
    },
}

impl Scan {
    /// For the ports of one scan, as JSON. Room for more than two thousand usual ones. What
    /// `not_reached` adds comes on top of it.
    pub const MAX_BYTES: usize = 256 * 1024;

    /// As it can be sent, see [`Scan::cut`].
    pub fn done(scanned_at: u64, ports: Vec<ListeningPort>) -> Self {
        Self::whole(scanned_at, ports).cut()
    }

    /// Sorted, with every port. The daemon judges with this one: what a cut list does not show, an
    /// open port could be for without anybody knowing it.
    pub fn whole(scanned_at: u64, mut ports: Vec<ListeningPort>) -> Self {
        ports.iter_mut().for_each(|port| port.addresses.sort());
        ports.sort_by(|a, b| (a.port, &a.addresses).cmp(&(b.port, &b.addresses)));
        Self::Done {
            scanned_at,
            ports,
            ports_left_out: 0,
            may_miss_ports: false,
        }
    }

    /// For the state: no more than [`Scan::MAX_BYTES`], so that a machine with very many ports or
    /// very long names cannot make it too long to send.
    pub fn cut(mut self) -> Self {
        let Self::Done {
            ports,
            ports_left_out,
            ..
        } = &mut self
        else {
            return self;
        };
        let mut bytes = 0;
        let fitting = ports.iter().take_while(|port| {
            bytes += serde_json::to_vec(port).map_or(usize::MAX / 2, |json| json.len() + 1);
            bytes <= Self::MAX_BYTES
        });
        let fitting = fitting.count();
        *ports_left_out += (ports.len() - fitting) as u32;
        ports.truncate(fitting);
        self
    }
}

/// One port of one program. Whether it has a tunnel is in [`State::tunnels`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListeningPort {
    pub port: u16,
    /// Plain IPv4 or IPv6 addresses, without brackets.
    pub addresses: Vec<Label>,
    /// Missing when the login cannot see it. Never a guess.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<Label>,
    /// Only without `program`: what a well-known port usually is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usually: Option<Label>,
    /// Belongs to the operating system: hidden until the user asks for it.
    pub system: bool,
    /// Another program has the same port on an address that ssh prefers, so a new tunnel to this
    /// port leads to that one and never here. One that was open before that one came can still
    /// lead here: [`Tunnel::program`] is then the program of this row. That one can be missing in
    /// the list, when it is a tunnel of ours. Left out when it is reached.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_reached: bool,
}

// Tunnels

/// Three facts that say nothing about each other: what the tunnel does (`status`), who can
/// connect (in `direction`), and whether the program behind it answers (`answering`). A
/// stopped program does not close a port, and an open tunnel does not mean "server only".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tunnel {
    pub id: TunnelId,
    pub host_id: HostId,
    pub direction: Direction,
    pub local_port: u16,
    pub server_port: u16,
    pub status: TunnelStatus,
    pub answering: Answering,
    /// The program behind the tunnel: on the server for a forward, here for an expose.
    /// Missing when its name is not visible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<Label>,
    /// Another program had the port when the user opened the tunnel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_before: Option<Label>,
    pub saved: bool,
    pub auto_reconnect: bool,
    pub start_at_login: bool,
    /// Belongs in the list of problems, see [`Tunnel::update_needs_look`]. Together with
    /// `reconnecting` and `nobody`, it is a port that was open to anyone and stays closed as long
    /// as no scan can tell which program has the local port, see [`Tunnel::waits_for_a_scan`].
    pub needs_look: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Direction {
    /// Like `ssh -L`: a port of the server on this machine. Only programs on this machine
    /// can connect, always.
    Forward,
    /// Like `ssh -R`: a port of this machine on the server.
    Expose {
        asked_for: OpenTo,
        who_can_connect: WhoCanConnect,
    },
}

/// Who can connect to an exposed port right now, as the scan saw it, never as it was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhoCanConnect {
    /// Nobody can reach the program on this machine through it. After a drop, the server may
    /// still hold the port for a while.
    Nobody,
    /// Confirmed: only programs on the server itself.
    ServerOnly,
    /// The port is open and no scan has told for whom. Treat it as open to anyone. Right
    /// after opening, together with `checking`, the first scan is still running.
    NotConfirmed,
    /// Also every value this build does not know: never show less than the worst case.
    #[serde(other)]
    Anyone,
}

impl WhoCanConnect {
    /// Whether to warn.
    pub fn maybe_anyone(self) -> bool {
        matches!(self, Self::Anyone | Self::NotConfirmed)
    }
}

/// What the tunnel does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TunnelStatus {
    /// Asked for, and waiting for the connection or for ssh.
    Opening,
    /// Finding out who could connect, before it opens and once more right after. "Nothing
    /// is open yet" is true only while `who_can_connect` is `nobody`. When the check after
    /// opening gets no answer for about 10 seconds, a tunnel that was asked for as
    /// `server_only` becomes `closed` with `cannot_tell`.
    Checking,
    Open,
    Reconnecting,
    /// Kept closed until the user chooses `allow_anyone` or `stop`.
    Closed {
        reason: ClosedReason,
    },
    /// It could not open. `start` tries again, `change_port` on another port.
    Refused {
        reason: Refusal,
        #[serde(default, skip_serializing_if = "ForeignText::is_empty")]
        ssh_text: ForeignText,
    },
    /// The connection dropped and does not come back by itself; the host says why.
    Stopped,
    /// Saved only.
    NotRunning,
}

/// Whether something answers behind the tunnel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answering {
    Yes,
    No,
    /// No scan can tell right now.
    NotChecked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClosedReason {
    /// The server would open the port to anyone.
    WouldOpenToAnyone,
    /// It may be open to anyone.
    CannotTell { cause: CannotTell },
    /// The check was fine, but the real port was open to anyone. It was closed at once.
    OpenedToAnyone,
    /// Another program took the local port of a tunnel open to anyone, see `program` and
    /// `program_before`. When both are missing, nobody can tell whether it is another one.
    ProgramChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CannotTell {
    /// The server has no scan tool or no shell.
    NoScan,
    /// The scan ran and does not show it.
    UnclearScan,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Refusal {
    LocalPortTaken {
        used_by: PortUser,
        /// Missing when none was found.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        free_port: Option<u16>,
    },
    /// Below 1024 on this machine.
    LocalPortNeedsAdmin {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        free_port: Option<u16>,
    },
    ServerPortTaken {
        used_by: PortUser,
    },
    /// Below 1024 on the server, without a root login.
    ServerPortNeedsRoot,
    /// The server said no without a reason. Probably remote forwarding is turned off.
    ServerSaidNo,
    /// ssh failed for a reason this build does not know. Only its own text says more.
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PortUser {
    Tunnel {
        tunnel_id: TunnelId,
    },
    Program {
        /// Missing when it is not visible.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<Label>,
    },
}

impl Tunnel {
    /// Whether nobody can tell which program it was or is.
    pub fn has_no_names(&self) -> bool {
        self.program.is_none() && self.program_before.is_none()
    }

    /// Whether the user has agreed to that, so that it does not ask again.
    pub fn asks_for_anyone(&self) -> bool {
        let Direction::Expose { asked_for, .. } = &self.direction else {
            return false;
        };
        *asked_for == OpenTo::Anyone
    }

    /// Its port is closed until a scan of this machine can tell which program has the local one.
    /// Only the daemon knows it, and says it with `needs_look`: nothing else sets that for a
    /// tunnel that is on its way back.
    pub fn waits_for_a_scan(&self) -> bool {
        let is_shut = matches!(
            self.direction,
            Direction::Expose {
                who_can_connect: WhoCanConnect::Nobody,
                ..
            }
        );
        is_shut && self.needs_look && self.status == TunnelStatus::Reconnecting
    }

    /// The one place that decides what counts as a problem, except for
    /// [`Tunnel::waits_for_a_scan`]. The daemon calls it before it sends a tunnel, so that every
    /// client sorts and marks the same ones.
    pub fn update_needs_look(&mut self) {
        let exposed = match self.direction {
            Direction::Forward => false,
            Direction::Expose {
                who_can_connect, ..
            } => who_can_connect.maybe_anyone(),
        };
        self.needs_look = match self.status {
            TunnelStatus::Closed { .. } | TunnelStatus::Refused { .. } | TunnelStatus::Stopped => {
                true
            }
            TunnelStatus::Open => exposed || self.answering == Answering::No,
            // The check ends within seconds and then says which of the others it is.
            TunnelStatus::Checking => false,
            TunnelStatus::Opening | TunnelStatus::Reconnecting | TunnelStatus::NotRunning => {
                exposed
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_who_can_connect_is_open_to_anyone() {
        let direction: Direction = serde_json::from_str(
            r#"{"type":"expose","asked_for":"server_only","who_can_connect":"friends"}"#,
        )
        .unwrap();
        let Direction::Expose {
            who_can_connect, ..
        } = direction
        else {
            panic!("not an expose");
        };
        assert_eq!(who_can_connect, WhoCanConnect::Anyone);
        assert!(who_can_connect.maybe_anyone());
        for (value, text) in [
            (WhoCanConnect::Nobody, "nobody"),
            (WhoCanConnect::ServerOnly, "server_only"),
            (WhoCanConnect::NotConfirmed, "not_confirmed"),
            (WhoCanConnect::Anyone, "anyone"),
        ] {
            assert_eq!(serde_json::to_value(value).unwrap(), text);
            assert_eq!(
                serde_json::from_value::<WhoCanConnect>(text.into()).unwrap(),
                value
            );
        }
    }

    #[test]
    fn the_same_port_is_sorted_by_address() {
        let port = |port, addresses: &[&str]| ListeningPort {
            port,
            addresses: addresses.iter().map(|a| Label::new(a)).collect(),
            program: None,
            usually: None,
            system: false,
            not_reached: false,
        };
        let scan = Scan::done(
            0,
            vec![
                port(80, &["::1"]),
                port(80, &["192.0.2.1", "127.0.0.1"]),
                port(22, &["::"]),
            ],
        );
        let Scan::Done { ports, .. } = scan else {
            panic!("not done");
        };
        let expected = [
            port(22, &["::"]),
            port(80, &["127.0.0.1", "192.0.2.1"]),
            port(80, &["::1"]),
        ];
        assert_eq!(ports, expected);
    }

    #[test]
    fn a_scan_is_sorted_and_has_a_limit() {
        let scan = |count, program: &str| {
            let ports = (1..=count).rev().map(|port| ListeningPort {
                port,
                addresses: vec!["127.0.0.1".into()],
                program: Some(program.into()),
                usually: None,
                system: false,
                not_reached: false,
            });
            let scan = Scan::done(0, ports.collect());
            assert!(serde_json::to_vec(&scan).unwrap().len() < Scan::MAX_BYTES + 100);
            let Scan::Done {
                ports,
                ports_left_out,
                ..
            } = scan
            else {
                panic!("not done");
            };
            assert_eq!(ports[0].port, 1);
            assert_eq!(ports.len() + ports_left_out as usize, usize::from(count));
            ports_left_out
        };
        assert_eq!(scan(2000, "postgres"), 0);
        assert!(scan(u16::MAX, "postgres") > 0);
        assert!(scan(2000, &"\"".repeat(5000)) > 0);
    }
}
