//! How an action ended.

use serde::{Deserialize, Serialize};

use super::hello::ClientKind;
use super::ids::{ClientId, HostId, TunnelId};
use super::state::{ClosedReason, ConnectFailure, Refusal};
use super::text::ForeignText;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Outcome {
    Done {
        /// The tunnel the action made or changed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tunnel_id: Option<TunnelId>,
        /// The host the action added.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host_id: Option<HostId>,
    },
    Failed {
        error: Error,
        #[serde(default, skip_serializing_if = "ForeignText::is_empty")]
        ssh_text: ForeignText,
    },
}

/// The client picks the words. Where a tunnel or a connection can be in the same trouble,
/// the reason is the same type as in the state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Error {
    /// The tunnel cannot open. Without `tunnel_id` it is not in the list either.
    Refused {
        reason: Refusal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tunnel_id: Option<TunnelId>,
    },
    /// Nothing is open until the user chooses. Without `tunnel_id` the tunnel is not in the
    /// list: ask, then send `expose` again with `anyone`. With it, use `allow_anyone`.
    Closed {
        reason: ClosedReason,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tunnel_id: Option<TunnelId>,
    },
    NotConnected {
        reason: ConnectFailure,
    },
    /// The user cancelled, or the client that held the login left.
    LoginCancelled {
        /// True when nobody did: the question was open for almost 2 minutes, and then a server
        /// ends the login.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timed_out: Option<bool>,
    },
    /// Another client is logging in to this host.
    LoginElsewhere {
        client_id: ClientId,
        client: ClientKind,
    },
    /// The host needs a login, and this client is a command, which is never asked.
    NeedsLogin,
    /// The host or tunnel is gone from the list.
    NotFound,
    /// It does not fit what the host or tunnel is now, for example `allow_anyone` on a
    /// tunnel that is not closed.
    NotPossible,
    /// A value in `add_host` or `change_settings` is wrong.
    InvalidValue {
        field: Field,
        problem: ValueProblem,
    },
    /// The state folder cannot be written, so nothing was done: what the daemon opens or
    /// saves has to be on disk first.
    CannotSave,
    /// Only `ssh_text` says more, if there is any.
    Other,
}

/// Named like the field of the action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Name,
    Address,
    Port,
    User,
    KeyFile,
    JumpHost,
    ScanEverySeconds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueProblem {
    Empty,
    /// Another host has this name.
    Taken,
    /// No such file or host.
    NotFound,
    NotAllowed,
}
