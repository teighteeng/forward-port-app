//! What a client asks the daemon to do.

use serde::{Deserialize, Serialize};

use super::ids::{HostId, TunnelId};

/// Sent because the user did something, except for the last two. A login only ever starts
/// from one of the others.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Also "Log In", "Reconnect" and "Try Again".
    Connect {
        host_id: HostId,
    },
    /// Its tunnels stop.
    Disconnect {
        host_id: HostId,
    },
    /// This client now shows this host, or none. The daemon keeps shown hosts connected and
    /// scanned. It does not connect.
    ShowHost {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host_id: Option<HostId>,
        /// Whether this client's list of hosts is on the screen now. Only then the daemon
        /// checks which hosts can be reached, so a client that shows it says so right after the
        /// first state, and again when that changes. Missing counts as no.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shows_list: Option<bool>,
    },
    /// Look again now: at this machine's ports and which hosts can be reached, and at the
    /// host's ports if one is named.
    Scan {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host_id: Option<HostId>,
    },
    /// Like `ssh -L`. Listens on 127.0.0.1 only.
    Forward {
        host_id: HostId,
        server_port: u16,
        local_port: u16,
    },
    /// Like `ssh -R`. The daemon checks first; when the user has to choose, nothing stays
    /// open and the reply says why. To go on, send it again with `anyone`.
    Expose {
        host_id: HostId,
        local_port: u16,
        server_port: u16,
        open_to: OpenTo,
        /// Only with `anyone`: the program that the user saw on the local port when they agreed.
        /// When another one has it by now, nothing opens and the reply is `closed` with
        /// `program_changed`. Missing when the client shows none, or when nothing listens: then
        /// it is the one that is there when the port opens.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        program: Option<ShownProgram>,
    },
    /// Start a saved tunnel, or try a refused or stopped one again.
    Start {
        tunnel_id: TunnelId,
    },
    /// Stop, cancel, remove or keep closed: a saved tunnel becomes `not_running`, another
    /// one leaves the list.
    Stop {
        tunnel_id: TunnelId,
    },
    /// "Open to Anyone" and "Open Anyway" on a `closed` tunnel. Remembered with a saved one.
    AllowAnyone {
        tunnel_id: TunnelId,
        /// As in `expose`. Missing means the one that the state shows at that moment.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        program: Option<ShownProgram>,
    },
    /// Try again on another port: the local one of a forward, the server's of an expose. For a
    /// tunnel that is refused, stopped or not running.
    ChangePort {
        tunnel_id: TunnelId,
        port: u16,
    },
    /// A field that is left out stays as it is. `saved: false` on a tunnel that is not
    /// running removes it. Only a saved one can start at login, so `saved: false` ends that too.
    ChangeTunnel {
        tunnel_id: TunnelId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        saved: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auto_reconnect: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_at_login: Option<bool>,
    },
    /// Never written to the user's SSH config.
    AddHost {
        name: String,
        address: String,
        port: u16,
        user: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key_file: Option<String>,
        /// The name of another host.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        jump_host: Option<String>,
    },
    /// Only a host with the source `added`.
    RemoveHost {
        host_id: HostId,
    },
    HideHost {
        host_id: HostId,
        hidden: bool,
    },
    /// A field that is left out stays as it is. The scan time can be 5 to 3600 seconds.
    ChangeSettings {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scan_every_seconds: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auto_reconnect: Option<bool>,
    },
    /// Before a quit that leaves nothing running.
    StopAll,
    /// The network changed or the machine woke up: test every connection now.
    CheckConnections {
        cause: CheckCause,
    },
    /// The client's own values, for when the login shell gives none that work. Every client
    /// sends it once, right after `accepted`.
    ReportEnvironment {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ssh_auth_sock: Option<String>,
    },
}

/// A program as a client shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownProgram {
    /// Missing when a program is there and its name is not visible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<super::Label>,
}

/// Who the user wants to let in. What the server did is [`super::state::WhoCanConnect`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenTo {
    ServerOnly,
    /// The user agreed to it, also when the scan cannot tell.
    Anyone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckCause {
    NetworkChanged,
    WokeUp,
}
