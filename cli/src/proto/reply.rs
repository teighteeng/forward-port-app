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

const CANNOT_LOOK: &str =
    "This machine could not be scanned, so Forward Port cannot tell which program has port";

/// The daemon's own sentence, in `ssh_text` with [`Refusal::Other`]: a port that is to be open to
/// anyone for one program did not open, because no scan could tell whether it is that one.
pub fn cannot_look(local_port: u16) -> ForeignText {
    ForeignText::new(&format!("{CANNOT_LOOK} {local_port}. Nothing was opened."))
}

/// The daemon's own sentence, in `ssh_text` with [`Error::Other`], as the reply to `stop`,
/// `disconnect` and `stop_all`: it is done, but not remembered.
const UNTIL_A_CRASH: &str = "Closed. But Forward Port cannot write to its state folder, so after \
                             a crash, what was open can open again.";

pub fn closed_until_a_crash() -> ForeignText {
    ForeignText::new(UNTIL_A_CRASH)
}

/// Whether it is that one. Clients show it as it is, and not as a quote of ssh.
pub fn is_closed_until_a_crash(error: &Error, ssh_text: &ForeignText) -> bool {
    *error == Error::Other && *ssh_text == closed_until_a_crash()
}

/// That sentence. Clients show it as it is, and not as a quote of ssh.
pub fn own_words<'a>(reason: &Refusal, ssh_text: &'a ForeignText) -> Option<&'a str> {
    match ssh_text.lines() {
        [line] if *reason == Refusal::Other => Some(line.as_str()),
        _ => None,
    }
    .filter(|line| line.starts_with(CANNOT_LOOK))
}
