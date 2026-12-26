//! What the dialogs say that ask something during a login, or about the list of hosts.

use super::{label, short};
use crate::proto::prompt::{Prompt, Question};
use crate::proto::reply::{Field, ValueProblem};
use crate::proto::state::{Connection, Host, State, TunnelStatus};
use crate::proto::{ForeignText, Label};
use crate::tui::text::cut_middle;

// Login

pub const NOTHING_SHOWS: &str = "Nothing shows while you type. Used once and not saved.";

pub const TOO_EARLY: &str = "! That key came too early. Read the question, then answer it.";

pub const DROPPED: &str =
    "! Keys from before this question do not count. Press ctrl-u, then type all of it.";

pub const FORGOTTEN: &str =
    "! What you had typed was thrown away, because the question was gone. Type all of it.";

pub const SEVERAL_LINES: &str =
    "! The pasted text has a line break or a control character, so none of it was used.";

pub const TOO_LONG: &str = "! That is longer than ssh can read, so it was not used.";

pub const NOTHING_TYPED: &str = "! Nothing was typed yet.";

pub const LOGIN_ENDED: &str = "The login has ended, so its question was closed.";

/// In place of the question.
pub fn sent(prompt: &Prompt, touch_key: Option<&Label>) -> String {
    match touch_key {
        Some(key) => touch(key),
        None => format!(
            "Your answer is on its way. {} has not said yes or no yet.",
            label(&prompt.login_host)
        ),
    }
}

pub const TOUCH: &str = "Touch your security key";

pub fn touch(key: &Label) -> String {
    format!("Touch your security key. {}", waits_for_key(key))
}

pub fn waits_for_key(key: &Label) -> String {
    format!("ssh is waiting for it: {}", key.as_str())
}

/// What a question looks like. The parts come in this order.
pub struct Ask {
    pub title: String,
    pub text: String,
    /// Its lines. Never our own words.
    pub quote: Vec<String>,
    pub field: &'static str,
    /// When the answer before this one was not accepted.
    pub wrong: &'static str,
    pub warning: String,
    pub send: &'static str,
}

/// `name` is the host that the user wants to reach. `None` for a new host key.
pub fn question(prompt: &Prompt, name: &str) -> Option<Ask> {
    let server = label(&prompt.login_host);
    let is_on_the_way = prompt.login_host.as_str() != name;
    let on_the_way = match is_on_the_way {
        true => format!(" This login is needed on the way to {}.", short(name)),
        false => String::new(),
    };
    let title = format!(
        "Log in to {} as {}",
        cut_middle(prompt.login_host.as_str(), 28),
        cut_middle(prompt.login_user.as_str(), 14)
    );
    Some(match &prompt.question {
        Question::NewHostKey { .. } => return None,
        Question::KeyPassphrase { key_file } => Ask {
            title: "Enter the passphrase for your key".into(),
            text: format!(
                "Your key {} is locked. ssh on this machine needs its passphrase to log in to \
                 {server}.{on_the_way}",
                key_file.as_str()
            ),
            quote: vec![],
            field: "Passphrase",
            wrong: "! That did not unlock the key. Try again.",
            warning: String::new(),
            send: "unlock",
        },
        Question::Password => Ask {
            title,
            text: format!(
                "{server} asks for the password of {}.{on_the_way}",
                label(&prompt.login_user)
            ),
            quote: vec![],
            field: "Password",
            wrong: "! The server did not accept that. Try again.",
            warning: format!("This goes to {server}, so never type the passphrase of a key here."),
            send: "send",
        },
        Question::ServerSays { server_text } if prompt.from_proxy_command == Some(true) => Ask {
            title: format!(
                "A question on the way to {}",
                cut_middle(prompt.login_host.as_str(), 28)
            ),
            text: format!(
                "A program in your SSH config asks this on the way to {server}. It may come from \
                 another server. It asks:"
            ),
            quote: quote(server_text),
            field: "Your answer",
            wrong: "! That was not accepted. Try again.",
            warning: "Nobody knows which server gets this answer. If it asks for the passphrase \
                      of a key, press esc, run ssh-add in a terminal for that key, and try again."
                .into(),
            send: "send",
        },
        Question::ServerSays { server_text } => Ask {
            title,
            text: format!("The server says:{on_the_way}"),
            quote: quote(server_text),
            field: "Your answer",
            wrong: "! The server did not accept that. Try again.",
            warning: format!(
                "This question comes from {server}, so never answer with the passphrase of a key."
            ),
            send: "send",
        },
    })
}

/// The first line opens it, the last one closes it.
fn quote(text: &ForeignText) -> Vec<String> {
    let mut lines = text.lines().to_vec();
    match lines.first_mut() {
        None => return vec!["(no text)".into()],
        Some(first) => first.insert(0, '"'),
    }
    lines.iter_mut().last().expect("there is one").push('"');
    lines
}

pub fn new_key_title(prompt: &Prompt) -> String {
    let host = cut_middle(prompt.login_host.as_str(), 40);
    format!("Is this really {host}?")
}

/// Above and below the fingerprint.
pub fn new_key(prompt: &Prompt, name: &str, address: &Label, file: &Label) -> [String; 2] {
    let on_the_way = match prompt.login_host.as_str() == name {
        true => String::new(),
        false => format!(" It is a server on the way to {}.", short(name)),
    };
    [
        format!(
            "This machine has not connected to {} before.{on_the_way} Compare this fingerprint \
             with one from the person who runs the server.",
            label(address)
        ),
        format!("If you trust it, it is saved in {}.", file.as_str()),
    ]
}

// A changed host key

/// `is_narrow` when there is no room for the name.
pub fn key_changed_title(host: &Label, is_narrow: bool) -> String {
    match is_narrow {
        true => "! Host key changed".into(),
        false => {
            let host = cut_middle(host.as_str(), 28);
            format!("! The host key of {host} changed")
        }
    }
}

pub fn key_changed(host: &Label, jump_host: Option<&Label>) -> String {
    match jump_host {
        None => "Not connected. The server may have been reinstalled, or someone may be \
                 intercepting the connection."
            .into(),
        Some(jump) => format!(
            "Not connected to {}. {}, a server on the way there, may have been reinstalled, or \
             someone may be intercepting the connection.",
            label(host),
            label(jump)
        ),
    }
}

pub const NO_SAVED_KEY: &str = "It cannot be read.";

pub const REMOVE_KEY: &str = "Ask the person who runs the server. If the change is expected, \
                              remove the old key, then connect again:";

pub const COPIED: &str = "The command was sent to the clipboard. If pasting it gives nothing, \
                          your terminal does not allow that: select it with the mouse.";

// Add and remove a host

pub const ADD_HOST: &str = "It is saved in Forward Port only. Your ~/.ssh/config is not changed.";

pub const MAY_STAY_EMPTY: &str = "Key file and Connect through may stay empty.";

pub const ADDING: &str = "Adding it.";

pub fn field(field: Field) -> &'static str {
    match field {
        Field::Name => "Name in the list",
        Field::Address => "Address",
        Field::Port => "Port",
        Field::User => "User",
        Field::KeyFile => "Key file",
        Field::JumpHost => "Connect through",
        Field::ScanEverySeconds => "Scan every",
    }
}

pub fn wrong_field(field: Field, problem: ValueProblem) -> String {
    let what = match field {
        Field::Name => "name",
        Field::Address => "address",
        Field::Port => return "Type a port number from 1 to 65535.".into(),
        Field::User => "user",
        Field::KeyFile => "key file",
        Field::JumpHost => "host to connect through",
        Field::ScanEverySeconds => "time",
    };
    match (problem, field) {
        (ValueProblem::Empty, Field::Address) => "Type an address.".into(),
        (ValueProblem::Empty, _) => format!("Type a {what}."),
        (ValueProblem::Taken, _) => format!("Another host already has this {what}."),
        (ValueProblem::NotFound, Field::KeyFile) => "There is no such file.".into(),
        (ValueProblem::NotFound, _) => "There is no host with this name.".into(),
        (ValueProblem::NotAllowed, Field::KeyFile) => {
            "This key file is not allowed. Start its path with / or ~/.".into()
        }
        (ValueProblem::NotAllowed, _) => format!("This {what} is not allowed."),
    }
}

pub const CANNOT_ADD: &str = "The host cannot be added right now.";

pub const NEEDED_BY_ANOTHER: &str = "Another host may connect through it.";

pub fn remove_title(host: &Host) -> String {
    format!("! Remove {}?", cut_middle(host.name.as_str(), 28))
}

pub fn remove(tunnels: usize) -> String {
    let what = match tunnels {
        0 => "It leaves your list.",
        1 => "It leaves your list, and its tunnel with it.",
        _ => "It leaves your list, and its tunnels with it.",
    };
    format!("{what} Nothing changes on the server.")
}

/// Why the daemon would not remove this host now.
pub fn cannot_remove(state: &State, host: &Host) -> Option<String> {
    if let Some(problem) = state.hosts_file_problem {
        return Some(super::hosts_file(problem));
    }
    match host.connection {
        Connection::Connected { .. } | Connection::Reconnecting { .. } => {
            return Some("Disconnect it before you remove it.".into());
        }
        Connection::Connecting | Connection::LoggingIn { .. } => {
            return Some("It is connecting. Cancel that first.".into());
        }
        _ => {}
    }
    // The ones that have ended go away with the host.
    let runs = (state.tunnels.iter()).any(|tunnel| {
        tunnel.host_id == host.id
            && matches!(
                tunnel.status,
                TunnelStatus::Opening
                    | TunnelStatus::Checking
                    | TunnelStatus::Open
                    | TunnelStatus::Reconnecting
            )
    });
    if runs {
        return Some("Stop its tunnels before you remove it.".into());
    }
    let goes_through = |other: &&Host| {
        let jumps = other.target.as_ref().and_then(|it| it.jump_host.as_ref());
        jumps.is_some_and(|jumps| {
            crate::ssh::settings::jumps(jumps.as_str()).any(|jump| jump.name == host.id.0)
        })
    };
    let other = state.hosts.iter().find(goes_through)?;
    Some(format!("{} connects through it.", label(&other.name)))
}
