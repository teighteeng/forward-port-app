//! The fields for port numbers: a new tunnel on a port that the user picks, or another port for one
//! that does not run.

use std::time::{Duration, Instant};

use super::subject::{Anyone, Subject};
use super::words;
use crate::proto::action::OpenTo;
use crate::proto::{Action, HostId, State};

/// An enter this soon after a dialog opened by itself was meant for what was there before.
const TOO_SOON: Duration = Duration::from_secs(1);

/// What a key does to a field.
#[derive(Clone, Copy)]
pub enum Edit {
    Type(char),
    Erase,
    Empty,
}

/// A field for a number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Number {
    pub text: String,
    /// A suggestion: the first digit replaces it.
    pub suggested: bool,
}

impl Number {
    pub fn suggest(number: u32) -> Self {
        Self {
            text: number.to_string(),
            suggested: true,
        }
    }

    pub fn empty() -> Self {
        Self {
            text: String::new(),
            suggested: true,
        }
    }

    fn push(&mut self, c: char) {
        if !c.is_ascii_digit() {
            return;
        }
        if std::mem::take(&mut self.suggested) {
            self.text.clear();
        }
        // More than 65535 has: a port that is too high gets its message.
        if self.text.len() < 6 {
            self.text.push(c);
        }
    }

    pub fn edit(&mut self, edit: Edit) {
        match edit {
            Edit::Type(c) => return self.push(c),
            Edit::Erase => drop(self.text.pop()),
            Edit::Empty => self.text.clear(),
        }
        self.suggested = false;
    }

    fn port(&self) -> Option<u16> {
        self.text.parse().ok().filter(|&port| port > 0)
    }
}

/// What the ports are for.
#[derive(Debug, Clone, PartialEq)]
pub enum Goal {
    /// The program is on this host.
    Forward(HostId),
    /// The program is on this machine, and the port opens on this host for the server only.
    Expose(HostId),
    /// Another port for this tunnel, which starts on it.
    Change(Subject),
}

pub enum Next {
    Send(Action),
    /// The new port opens to anyone too, so an enter is not enough.
    Ask(Anyone),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PortForm {
    pub goal: Goal,
    pub title: String,
    pub text: String,
    /// It asks because another port did not work.
    pub is_warning: bool,
    /// The port of the program. Missing when it is known.
    pub program: Option<Number>,
    program_port: u16,
    /// The port that the program gets on the other side.
    pub port: Number,
    /// When it opened without a key of the user, see [`TOO_SOON`].
    opened_by_itself: Option<Instant>,
    /// Which of the two gets the keys.
    pub on_port: bool,
    pub problem: Option<String>,
}

impl PortForm {
    /// For a program on a known port, with this suggestion for the other side.
    pub fn new(goal: Goal, (title, text): (String, String), program_port: u16, port: u16) -> Self {
        Self {
            goal,
            title,
            text,
            is_warning: false,
            program: None,
            program_port,
            port: Number::suggest(port.into()),
            opened_by_itself: None,
            on_port: true,
            problem: None,
        }
    }

    /// For a program that no scan shows.
    pub fn by_number(goal: Goal, texts: (String, String)) -> Self {
        Self {
            program: Some(Number::empty()),
            port: Number::empty(),
            on_port: false,
            ..Self::new(goal, texts, 0, 0)
        }
    }

    /// Because of something that went wrong.
    pub fn warning(self) -> Self {
        Self {
            is_warning: true,
            ..self
        }
    }

    /// Without a key of the user.
    pub fn by_itself(self, now: Instant) -> Self {
        Self {
            opened_by_itself: Some(now),
            ..self
        }
    }

    /// Whether the port that the user picks is one of this machine.
    pub fn picks_local(&self) -> bool {
        match &self.goal {
            Goal::Forward(_) => true,
            Goal::Expose(_) => false,
            Goal::Change(tunnel) => tunnel.is_forward,
        }
    }

    pub fn next_field(&mut self) {
        self.on_port = self.program.is_none() || !self.on_port;
    }

    pub fn edit(&mut self, edit: Edit) {
        self.problem = None;
        match &mut self.program {
            Some(program) if !self.on_port => {
                program.edit(edit);
                // The same port on both sides, until the user wants another one there.
                if self.port.suggested {
                    self.port.text.clone_from(&program.text);
                }
            }
            _ => self.port.edit(edit),
        }
    }

    /// What comes next, if nothing is wrong with the numbers.
    pub fn submit(&mut self, state: &State, now: Instant) -> Option<Next> {
        if (self.opened_by_itself).is_some_and(|opened| now.duration_since(opened) < TOO_SOON) {
            return None;
        }
        let program = match &self.program {
            Some(program) => program.port(),
            None => Some(self.program_port),
        };
        let (Some(program), Some(port)) = (program, self.port.port()) else {
            self.problem = Some(words::WRONG_PORT.into());
            return None;
        };
        Some(Next::Send(match &self.goal {
            Goal::Forward(host_id) => Action::Forward {
                host_id: host_id.clone(),
                server_port: program,
                local_port: port,
            },
            Goal::Expose(host_id) => Action::Expose {
                host_id: host_id.clone(),
                local_port: program,
                server_port: port,
                open_to: OpenTo::ServerOnly,
                program: None,
            },
            Goal::Change(tunnel) => {
                if let Some(other) = tunnel.other_with(port, state) {
                    self.problem = Some(words::tunnels::port_of_another(port, other, state));
                    return None;
                }
                if tunnel.asked_for == Some(OpenTo::Anyone) {
                    return Some(Next::Ask(Anyone::other_port(tunnel.clone(), port)));
                }
                Action::ChangePort {
                    tunnel_id: tunnel.id.clone(),
                    port,
                }
            }
        }))
    }
}
