//! What a question is about, as it was when the user read it. The state changes on its own, and a
//! yes must never mean another tunnel or another program than the one on the screen.

use super::lists;
use super::words::tunnels as words;
use crate::proto::action::{OpenTo, ShownProgram};
use crate::proto::state::{
    CannotTell, ClosedReason, Connection, Direction, Scan, Tunnel, TunnelStatus,
};
use crate::proto::{Action, HostId, Label, State, TunnelId};

/// A tunnel of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Subject {
    pub id: TunnelId,
    pub host_id: HostId,
    pub is_forward: bool,
    /// Missing for a forward.
    pub asked_for: Option<OpenTo>,
    pub local_port: u16,
    pub server_port: u16,
    status: TunnelStatus,
    pub program: Option<Label>,
    program_before: Option<Label>,
}

impl Subject {
    pub fn of(tunnel: &Tunnel) -> Self {
        Self {
            id: tunnel.id.clone(),
            host_id: tunnel.host_id.clone(),
            is_forward: tunnel.direction == Direction::Forward,
            asked_for: match tunnel.direction {
                Direction::Forward => None,
                Direction::Expose { asked_for, .. } => Some(asked_for),
            },
            local_port: tunnel.local_port,
            server_port: tunnel.server_port,
            status: tunnel.status.clone(),
            program: tunnel.program.clone(),
            program_before: tunnel.program_before.clone(),
        }
    }

    /// A saved tunnel that does not run leaves the list with this.
    pub fn forget(&self) -> Action {
        Action::ChangeTunnel {
            tunnel_id: self.id.clone(),
            saved: Some(false),
            auto_reconnect: None,
            start_at_login: None,
        }
    }

    /// Why the question does not fit any more.
    pub fn changed(&self, state: &State) -> Option<String> {
        let Some(tunnel) = state.tunnels.iter().find(|tunnel| tunnel.id == self.id) else {
            return Some(words::GONE.into());
        };
        let now = Self::of(tunnel);
        if now == *self {
            return None;
        }
        let names = |it: &Self| (it.program.clone(), it.program_before.clone());
        let is_other_program = names(&now) != names(self) && now.status == self.status;
        Some(match is_other_program {
            true => words::other_program(self.local_port),
            false => words::CHANGED.into(),
        })
    }

    /// Another tunnel of the list, running or not, that has this port on the side where this one
    /// would open it.
    pub fn other_with<'a>(&self, port: u16, state: &'a State) -> Option<&'a Tunnel> {
        let is_forward = self.is_forward;
        state.tunnels.iter().find(|other| {
            let other_is_forward = other.direction == Direction::Forward;
            other.id != self.id
                && other_is_forward == is_forward
                && match is_forward {
                    true => other.local_port == port,
                    false => other.host_id == self.host_id && other.server_port == port,
                }
        })
    }
}

/// Whether to open a port of a server to anyone, or to maybe anyone. The one question of its kind:
/// a yes counts only by the rule in [`super::seen`].
#[derive(Debug, Clone, PartialEq)]
pub struct Anyone {
    pub target: Target,
    /// What the check has found. Missing when the user asks for it before any check.
    pub reason: Option<ClosedReason>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// For a tunnel that is not in the list.
    New {
        host_id: HostId,
        local_port: u16,
        server_port: u16,
        program: Behind,
    },
    /// For one that is kept closed.
    Closed(Subject, Behind),
    /// For one that may be open to anyone and gets another port.
    OtherPort(Subject, u16),
}

/// What listens on a port of this machine, as far as anybody sees it.
#[derive(Debug, Clone, PartialEq)]
pub enum Behind {
    Nothing,
    /// Without a name when it is not visible.
    Program(Option<Label>),
}

impl Behind {
    /// What a yes to this means, for the daemon. For `Nothing` it is the first one that comes.
    fn shown(&self) -> Option<ShownProgram> {
        match self {
            Self::Nothing => None,
            Self::Program(name) => Some(ShownProgram { name: name.clone() }),
        }
    }

    /// The one that the list of tunnels shows, else the one that the scan shows.
    fn closed(state: &State, tunnel: &Subject) -> Self {
        match &tunnel.program {
            Some(program) => Self::Program(Some(program.clone())),
            None => Self::now(state, tunnel.local_port),
        }
    }

    fn name(&self) -> Option<&Label> {
        match self {
            Self::Nothing => None,
            Self::Program(name) => name.as_ref(),
        }
    }

    pub fn now(state: &State, local_port: u16) -> Self {
        let sees_all = matches!(
            state.local_scan,
            Scan::Done {
                may_miss_ports: false,
                ..
            }
        );
        match lists::behind(&state.local_scan, local_port) {
            None if sees_all => Self::Nothing,
            None => Self::Program(None),
            Some(row) => Self::Program(row.program.clone()),
        }
    }
}

impl Anyone {
    pub fn new(
        state: &State,
        host_id: HostId,
        (local_port, server_port): (u16, u16),
        reason: Option<ClosedReason>,
    ) -> Self {
        Self {
            target: Target::New {
                host_id,
                local_port,
                server_port,
                program: Behind::now(state, local_port),
            },
            reason,
        }
    }

    pub fn closed(state: &State, tunnel: &Tunnel) -> Self {
        let tunnel = Subject::of(tunnel);
        let program = Behind::closed(state, &tunnel);
        Self {
            target: Target::Closed(tunnel, program),
            reason: None,
        }
    }

    pub fn other_port(tunnel: Subject, port: u16) -> Self {
        Self {
            target: Target::OtherPort(tunnel, port),
            reason: None,
        }
    }

    pub fn host_id(&self) -> &HostId {
        match &self.target {
            Target::New { host_id, .. } => host_id,
            Target::Closed(tunnel, _) | Target::OtherPort(tunnel, _) => &tunnel.host_id,
        }
    }

    pub fn local_port(&self) -> u16 {
        match &self.target {
            Target::New { local_port, .. } => *local_port,
            Target::Closed(tunnel, _) | Target::OtherPort(tunnel, _) => tunnel.local_port,
        }
    }

    pub fn server_port(&self) -> u16 {
        match &self.target {
            Target::New { server_port, .. } => *server_port,
            Target::Closed(tunnel, _) => tunnel.server_port,
            Target::OtherPort(_, port) => *port,
        }
    }

    /// The name of the program that people would reach.
    pub fn program(&self) -> Option<&Label> {
        match &self.target {
            Target::New { program, .. } | Target::Closed(_, program) => program.name(),
            Target::OtherPort(tunnel, _) => tunnel.program.as_ref(),
        }
    }

    pub fn nothing_listens(&self) -> bool {
        match &self.target {
            Target::New { program, .. } | Target::Closed(_, program) => *program == Behind::Nothing,
            Target::OtherPort(..) => false,
        }
    }

    /// Whether only the server could not be scanned.
    pub fn has_no_scan(&self) -> bool {
        let cause = CannotTell::NoScan;
        self.reason == Some(ClosedReason::CannotTell { cause })
    }

    pub fn yes(&self) -> Action {
        match &self.target {
            Target::New { .. } => self.expose(OpenTo::Anyone),
            Target::Closed(tunnel, program) => Action::AllowAnyone {
                tunnel_id: tunnel.id.clone(),
                program: program.shown(),
            },
            Target::OtherPort(tunnel, port) => Action::ChangePort {
                tunnel_id: tunnel.id.clone(),
                port: *port,
            },
        }
    }

    /// The other choice, as long as nobody knows that it does not work.
    pub fn server_only(&self) -> Option<Action> {
        let is_new = matches!(self.target, Target::New { .. });
        (is_new && self.reason.is_none()).then(|| self.expose(OpenTo::ServerOnly))
    }

    fn expose(&self, open_to: OpenTo) -> Action {
        Action::Expose {
            host_id: self.host_id().clone(),
            local_port: self.local_port(),
            server_port: self.server_port(),
            open_to,
            program: match (&self.target, open_to) {
                (Target::New { program, .. }, OpenTo::Anyone) => program.shown(),
                _ => None,
            },
        }
    }

    /// Why the question does not fit any more. A yes would count for the program that has the port
    /// by then, and nobody has asked about that one.
    pub fn changed(&self, state: &State) -> Option<String> {
        let (host_id, local_port, program) = match &self.target {
            Target::Closed(tunnel, program) => {
                return tunnel.changed(state).or_else(|| {
                    let is_other = Behind::closed(state, tunnel) != *program;
                    is_other.then(|| words::other_program(tunnel.local_port))
                });
            }
            Target::OtherPort(tunnel, _) => return tunnel.changed(state),
            Target::New {
                host_id,
                local_port,
                program,
                ..
            } => (host_id, *local_port, program),
        };
        let Some(host) = lists::host(state, host_id) else {
            return Some(super::words::host_gone(None));
        };
        if !matches!(host.connection, Connection::Connected { .. }) {
            return Some(super::words::not_connected_any_more(Some(&host.name)));
        }
        (Behind::now(state, local_port) != *program).then(|| words::other_program(local_port))
    }
}
