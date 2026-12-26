//! One command's talk with the daemon, and the words for what it answers.

use std::io::Write;

use crate::NAME;
use crate::client::{self, Start, Update};
use crate::paths::Paths;
use crate::proto::action::Action;
use crate::proto::reply::{Error, Field};
use crate::proto::state::{
    CannotTell, ClosedReason, ConnectFailure, Host, PortUser, Refusal, Scan, State, Tunnel,
};
use crate::proto::{ClientKind, DaemonMessage, ForeignText, HostId, Outcome, TunnelId};

pub struct Session {
    connection: client::Connection,
    /// The newest one.
    pub state: State,
}

/// Why a command fails.
pub enum Failure {
    /// The daemon said no.
    Outcome(Error, ForeignText),
    /// Seen here, before the daemon was asked. The words say more than the error.
    Known(Error, String),
    /// There is no answer of the daemon.
    Other(String),
}

impl Session {
    /// Starts the daemon if none runs.
    pub fn start(paths: &Paths) -> Result<Self, String> {
        let mut connection = client::connect(
            paths,
            ClientKind::Command,
            Start::IfNeeded,
            say_why_it_waits,
        )
        .map_err(|e| match e {
            client::Error::UpdateNeeded(update) => update_needed(update),
            client::Error::Failed(message) => message,
        })?;
        loop {
            if let DaemonMessage::State(state) = next(&mut connection)? {
                return Ok(Self { connection, state });
            }
        }
    }

    /// Returns when the action has ended. The state then shows its result.
    pub fn act(&mut self, action: Action) -> Result<Option<TunnelId>, Failure> {
        let sent = self.connection.writer.act(action);
        let ours = sent.map_err(|e| Failure::Other(lost(e)))?;
        loop {
            match next(&mut self.connection).map_err(Failure::Other)? {
                DaemonMessage::State(state) => self.state = state,
                DaemonMessage::Reply { id, outcome } if id == ours => {
                    return match outcome {
                        Outcome::Done { tunnel_id, .. } => Ok(tunnel_id),
                        Outcome::Failed { error, ssh_text } => {
                            Err(Failure::Outcome(error, ssh_text))
                        }
                    };
                }
                _ => {}
            }
        }
    }

    pub fn host_id(&self, name: &str) -> Result<HostId, Failure> {
        let host = self.state.hosts.iter().find(|h| h.name.as_str() == name);
        let unknown = || {
            let text = format!(
                "no host named {name}: use a name from your SSH config, or add the host in the \
                 terminal screen, which is {NAME} without a command"
            );
            Failure::Known(Error::NotFound, text)
        };
        host.map(|host| host.id.clone()).ok_or_else(unknown)
    }

    pub fn host(&self, id: &HostId) -> Option<&Host> {
        self.state.hosts.iter().find(|host| host.id == *id)
    }

    pub fn host_name(&self, id: &HostId) -> &str {
        self.host(id).map_or("?", |host| host.name.as_str())
    }

    /// For a person, on a line of its own after the command name.
    pub fn explain(&self, error: &Error) -> String {
        match error {
            Error::NeedsLogin => {
                format!("this host needs a login, which a command cannot ask for: open {NAME}")
            }
            Error::NotConnected { reason } => not_connected(*reason),
            Error::Refused { reason, .. } => self.refused(reason),
            Error::Closed { reason, tunnel_id } => {
                let mut tunnels = self.state.tunnels.iter();
                let tunnel = tunnels.find(|tunnel| Some(&tunnel.id) == tunnel_id.as_ref());
                closed(reason, tunnel)
            }
            Error::LoginElsewhere { client, .. } => {
                let place = match client {
                    ClientKind::Tui => "the terminal screen",
                    ClientKind::MenuBar => "the menu bar app",
                    ClientKind::Command => "another command",
                };
                format!("a login to this host is open in {place}, finish it there first")
            }
            Error::LoginCancelled { .. } => {
                "cancelled, the connection was closed meanwhile: try again".into()
            }
            Error::NotFound => format!("it is not there any more, {NAME} status shows what is"),
            Error::NotPossible => {
                format!("that is not possible now, {NAME} status shows what goes on")
            }
            Error::CannotSave => "it could not be saved in the state folder, so nothing was \
                                  changed: check that the disk has room, then try again"
                .into(),
            Error::InvalidValue {
                field: Field::ScanEverySeconds,
                ..
            } => "the ports can be read every 5 to 3600 seconds, give a number in between".into(),
            _ => format!("it did not work, open {NAME} to see more"),
        }
    }

    fn refused(&self, reason: &Refusal) -> String {
        let instead = |port: &Option<u16>| match port {
            Some(port) => format!(": use another one, {port} is free"),
            None => ": use another one".to_string(),
        };
        match reason {
            Refusal::LocalPortTaken { used_by, free_port } => {
                let user = self.port_user(used_by);
                format!("the local port is in use by {user}{}", instead(free_port))
            }
            Refusal::ServerPortTaken { used_by } => {
                let user = self.port_user(used_by);
                format!("the port of the server is in use by {user}: use another one")
            }
            Refusal::ServerPortNeedsRoot => {
                "a port below 1024 on the server needs a root login: use a higher one".into()
            }
            Refusal::ServerSaidNo => "the server refused the port and gave no reason, reverse \
                                      tunnels are probably turned off there: ask who runs it"
                .into(),
            Refusal::LocalPortNeedsAdmin { free_port } => format!(
                "a local port below 1024 needs administrator rights{}",
                instead(free_port)
            ),
            Refusal::Other => {
                "ssh could not open the tunnel: try again, or use another port".into()
            }
        }
    }

    fn port_user(&self, user: &PortUser) -> String {
        match user {
            PortUser::Tunnel { tunnel_id } => {
                let mut tunnels = self.state.tunnels.iter();
                let host = tunnels
                    .find(|tunnel| tunnel.id == *tunnel_id)
                    .map_or("?", |tunnel| self.host_name(&tunnel.host_id));
                format!("a tunnel to {host}")
            }
            PortUser::Program { name: Some(name) } => name.as_str().to_string(),
            PortUser::Program { name: None } => "another program".to_string(),
        }
    }
}

fn next(connection: &mut client::Connection) -> Result<DaemonMessage, String> {
    match connection.reader.read() {
        Ok(Some(DaemonMessage::Closing { .. }) | None) => Err("the daemon ended, try again".into()),
        Ok(Some(message)) => Ok(message),
        Err(e) => Err(lost(e)),
    }
}

fn lost(e: impl std::fmt::Display) -> String {
    format!("cannot talk to the daemon, try again: {e}")
}

/// There is no question on the command line, so it ends here.
fn closed(reason: &ClosedReason, tunnel: Option<&Tunnel>) -> String {
    let what = match reason {
        ClosedReason::WouldOpenToAnyone => {
            "the server would open the port to anyone who can reach it, so nothing was opened"
        }
        ClosedReason::CannotTell {
            cause: CannotTell::NoScan,
        } => {
            "the server cannot be scanned, so nobody can tell who could connect, and the port is \
             closed"
        }
        ClosedReason::CannotTell {
            cause: CannotTell::UnclearScan,
        } => "the scan cannot tell who could connect, so the port is closed",
        ClosedReason::OpenedToAnyone => {
            "the server opened the port to anyone for a moment, so it was closed at once"
        }
        ClosedReason::ProgramChanged if tunnel.is_some_and(Tunnel::has_no_names) => {
            "nobody can tell which program has the local port now, so the port of the server is \
             closed"
        }
        ClosedReason::ProgramChanged => {
            "another program has the local port now, so the port of the server is closed"
        }
    };
    format!("{what}. To open it to anyone, add --anyone --yes")
}

fn not_connected(reason: ConnectFailure) -> String {
    let what = match reason {
        ConnectFailure::Unreachable => {
            "the host does not answer: check that it is on, and that you are on the right \
             network or VPN"
        }
        ConnectFailure::PortClosed => {
            "the host answers, but not on its SSH port: check the port in your SSH config"
        }
        ConnectFailure::NameNotFound => {
            "the address of the host is not known: check it in your SSH config, and your network"
        }
        ConnectFailure::LoginRefused => {
            "the server refused the login: check the user and the key in your SSH config"
        }
        ConnectFailure::HostKeyChanged => {
            return format!(
                "the host key has changed, so the connection is blocked: open {NAME} to see what \
                 changed"
            );
        }
        ConnectFailure::Other => return format!("there is no connection: open {NAME} to see why"),
    };
    what.into()
}

/// Why there is no port list.
pub fn no_scan(scan: &Scan) -> &'static str {
    match scan {
        Scan::NoShell => {
            "the server runs no commands, so its ports cannot be listed: forward one by its number"
        }
        Scan::NoTool => {
            "the server has no `ss`, `netstat` or `lsof`, so its ports cannot be listed: forward \
             one by its number"
        }
        _ => "the scan did not work: try again",
    }
}

fn update_needed(update: Update) -> String {
    let older = match update {
        Update::UseTheNewerOne => format!("this {NAME} is older than the running daemon"),
        _ => format!("the running daemon is older than this {NAME}"),
    };
    let what_to_do = match update {
        Update::UseTheNewerOne => format!("Use the newer {NAME}."),
        Update::InstallApp => {
            format!("Run macos/{NAME}-install-app to update the menu bar app.")
        }
        Update::BuildWithScript => format!("Only a build made by cli/{NAME} can replace it."),
    };
    format!("Update needed: {older}. {what_to_do}")
}

/// Else a command would stand still without a word.
fn say_why_it_waits() {
    let text = "an older daemon is still running, and a login is open in it: waiting for its end";
    // `eprintln` panics when the terminal is gone.
    let _ = writeln!(std::io::stderr(), "{NAME}: {text}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_names_the_program_that_helps() {
        let text = update_needed(Update::InstallApp);
        assert!(text.contains("daemon is older") && text.contains("macos/fwd-install-app"));
        assert!(update_needed(Update::BuildWithScript).contains("cli/fwd"));
        assert!(update_needed(Update::UseTheNewerOne).contains("this fwd is older"));
    }

    #[test]
    fn only_a_known_program_is_called_another_one() {
        let tunnel = |names: &str| -> Tunnel {
            let text = format!(
                r#"{{"id":"t1","host_id":"h1","direction":{{"type":"forward"}},"local_port":1,
                "server_port":2,"status":{{"type":"open"}},"answering":"yes",{names}"saved":false,
                "auto_reconnect":false,"start_at_login":false,"needs_look":false}}"#
            );
            serde_json::from_str(&text).unwrap()
        };
        let text = |names| closed(&ClosedReason::ProgramChanged, Some(&tunnel(names)));
        let another = "another program has the local port now";
        assert!(closed(&ClosedReason::ProgramChanged, None).starts_with(another));
        for names in [r#""program":"a","#, r#""program_before":"a","#] {
            assert!(text(names).starts_with(another));
        }
        let unknown = "nobody can tell which program has the local port now, so the port of the \
                       server is closed. To open it";
        assert!(text("").starts_with(unknown));
    }
}
