//! Messages between the daemon and its clients: the contract that the Rust side and the
//! Swift app both build on. `fixtures/` holds an example of every message.
//!
//! One JSON object per line over a private Unix socket (see [`frame`]):
//!
//! 1. The client sends `hello`, the daemon answers `welcome`. Right after `accepted`, every
//!    client sends the action `report_environment`, once. A connection without a `hello`
//!    within 5 seconds is closed without a word.
//! 2. The daemon sends the full `state`, then again after every change. No partial updates.
//! 3. The client sends `action`s, each with an id of its own choice, and gets exactly one
//!    `reply` to each when the action has ended. A reply comes after the `state` that shows
//!    its result.
//! 4. While an action logs in, the daemon can send `prompt`s to that client only. One action
//!    has at most one open prompt: a new one replaces the old one. The reply to the action
//!    also closes a prompt that is still open, and an answer to a closed prompt is ignored.
//! 5. The daemon says `closing` before it ends a connection itself. After the reason
//!    `handover` a client tries to connect again for about 10 seconds and never starts a
//!    daemon itself: only the client that got `handing_over` starts one. A connection that
//!    ends without `closing` is a crash, or a daemon that has replaced itself because its
//!    parent process is gone: then any client may start one. Two starts at once are safe.
//!
//! The askpass helper sends `askpass` instead of `hello` and gets one answer (see [`askpass`]).
//!
//! # Form
//!
//! - Names and codes are `snake_case`. A variant with data is an object with a "type"; a
//!   variant that never has data is a plain string.
//! - A field without a value is left out, never `null`.
//! - Ids are strings that mean nothing by themselves. Times are Unix seconds (`..._at`) or
//!   whole seconds (`..._seconds`).
//! - The daemon sends codes and values, never sentences. Text that ssh or a server wrote is
//!   always in `ssh_text` or `server_text`.
//!
//! # What always holds
//!
//! - **Every tunnel's host is in `hosts`.** A host that leaves the SSH config stays in the
//!   list while it has a tunnel.
//! - **A `HostId` and a `TunnelId` stay the same** when the daemon restarts.
//! - **`nobody` means that nobody can reach the program on this machine.** It says nothing
//!   about the server's port: after a drop, the server may hold it for a while.
//! - **A host with a running tunnel is scanned** even when no client shows it.
//! - **Which hosts can be reached is only checked while a client says `shows_list: true`** in
//!   `show_host`. Else a closed window would mean a connection to every host, all day.
//! - **An expose that has just opened is `checking` with `not_confirmed`:** the port is open
//!   and its first scan is running. When no scan can tell within about 10 seconds, the daemon
//!   closes a port that was asked for as `server_only`, with the reason `cannot_tell`.
//!
//! # Rules for change
//!
//! - **A new optional field is fine.** Every reader ignores fields it does not know. In Rust
//!   that is `Option`, or `#[serde(default)]`; never use `deny_unknown_fields`.
//! - **Everything else raises [`PROTOCOL`]:** a new variant or code, a field that is new and
//!   required, renamed, removed, or has a new meaning.
//! - **An unknown "who can connect" counts as open to anyone**, should a client ever meet one.
//! - **The fields of `hello` and `welcome` never change**, not even with a new number: builds
//!   of different ages read them. Only a new optional field is fine. Tests hold their text.
//! - **The askpass messages never change at all**, not even by an optional field.

pub mod action;
pub mod askpass;
pub mod frame;
pub mod hello;
pub mod ids;
pub mod prompt;
pub mod reply;
pub mod secret;
pub mod state;
pub mod text;

use serde::{Deserialize, Serialize};

pub use action::Action;
pub use hello::{ClientKind, Hello, Verdict, Welcome};
pub use ids::{ActionId, ClientId, HostId, PromptId, TunnelId};
pub use prompt::{Answer, Prompt};
pub use reply::Outcome;
pub use secret::Secret;
pub use state::State;
pub use text::{ForeignText, Label};

/// Raise it by one for every change the rules above do not call fine.
pub const PROTOCOL: u32 = 1;

/// What a client sends.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello(Hello),
    Action { id: ActionId, action: Action },
    Answer { prompt_id: PromptId, answer: Answer },
}

/// What the daemon sends to a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonMessage {
    Welcome(Welcome),
    State(State),
    Reply { id: ActionId, outcome: Outcome },
    Prompt(Prompt),
    Closing { reason: ClosingReason },
}

/// Why the daemon ends the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClosingReason {
    /// A newer build takes over: connect again for about 10 seconds, and do not start a
    /// daemon. The client that got `handing_over` does that.
    Handover,
    /// The daemon ends.
    Stopping,
    /// A line was not a message of this protocol.
    BadMessage,
    /// A line from the client was above [`frame::MAX_LINE`].
    LineTooLong,
    /// The state itself is above [`frame::MAX_LINE`], so it cannot be sent. Connecting again
    /// does not help until something is smaller.
    StateTooLong,
}
