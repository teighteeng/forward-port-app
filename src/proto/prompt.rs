//! A question for the user during a login, and the answer.

use serde::{Deserialize, Serialize};

use super::ids::{ActionId, HostId, PromptId};
use super::secret::Secret;
use super::text::{ForeignText, Label};

/// Goes only to the client whose action started the login. A new one for the same action
/// replaces the one before it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prompt {
    pub id: PromptId,
    /// The action that is waiting for this login.
    pub action_id: ActionId,
    /// The host the user wants to reach.
    pub host_id: HostId,
    /// Where this login goes, and as whom: the host itself, or its jump host.
    pub login_host: Label,
    pub login_user: Label,
    /// The answer before this one was not accepted.
    pub wrong_answer: bool,
    pub question: Question,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Question {
    /// ssh on this machine needs the passphrase of this key. Only for ssh's own wording that
    /// names a key file the login uses.
    KeyPassphrase { key_file: Label },
    /// ssh's own question for the password of the login user.
    Password,
    /// First connection: is this the right server?
    NewHostKey {
        /// As ssh names it: `192.0.2.17`, or `[203.0.113.5]:2222`.
        address: Label,
        key_type: Label,
        fingerprint: Label,
        /// Where ssh saves the key if the user trusts it.
        known_hosts_file: Label,
    },
    /// Everything else. The server may have written it, so it can imitate any other question.
    ServerSays { server_text: ForeignText },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    /// To every question except a new host key.
    Text {
        #[serde(serialize_with = "Secret::send")]
        text: Secret,
    },
    /// Only to a new host key.
    TrustHostKey,
    /// Ends the login.
    Cancel,
}
