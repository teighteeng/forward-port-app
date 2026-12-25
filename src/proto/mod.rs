//! Messages between the daemon and its clients: the contract that the Rust side and the
//! Swift app both build on. `tests/fixtures/` holds an example of every message.
//!
//! One JSON object per line over a private Unix socket (see [`frame`]):
//!
//! 1. The client sends `hello`, the daemon answers `welcome`.
//! 2. The daemon sends the full `state`, then again after every change. No partial updates.
//! 3. The client sends `action`s, each with an id of its own choice, and gets exactly one
//!    `reply` to each when the action has ended. A reply comes after the `state` that shows
//!    its result.
//! 4. While an action logs in, the daemon can send `prompt`s to that client only. The reply
//!    to the action also closes a prompt that is still open, and an answer to a closed
//!    prompt is ignored.
//! 5. The daemon says `closing` before it ends a connection itself.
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
//! # Rules for change
//!
//! - **A new optional field is fine.** Every reader ignores fields it does not know. In Rust
//!   that is `Option`, or `#[serde(default)]`; never use `deny_unknown_fields`.
//! - **Everything else raises [`PROTOCOL`]:** a new variant or code, a field that is new and
//!   required, renamed, removed, or has a new meaning.
//! - **An unknown "who can connect" counts as open to anyone**, should a client ever meet one.
//! - **`hello`, `welcome` and the askpass messages never change**, not even with a new number:
//!   builds of different ages read them. Tests hold their exact text.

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
    /// A newer build takes over: connect again in a moment.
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
