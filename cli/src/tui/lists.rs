//! What the lists hold and in which order. The screen and the keys both ask here, so that a key
//! always means the row that is drawn.

use crate::proto::state::{
    Connection, Direction, Host, ListeningPort, Scan, Tunnel, TunnelStatus, WhoCanConnect,
};
use crate::proto::{ClientId, HostId, State};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    NeedsLogin,
    Disconnected,
    Reconnecting,
    Connected,
    Other,
}

impl Group {
    const ALL: [Self; 5] = [
        Self::NeedsLogin,
        Self::Disconnected,
        Self::Reconnecting,
        Self::Connected,
        Self::Other,
    ];

    fn of(connection: &Connection) -> Self {
        match connection {
            Connection::NeedsLogin => Self::NeedsLogin,
            Connection::Dropped => Self::Disconnected,
            Connection::Reconnecting { .. } => Self::Reconnecting,
            Connection::Connected { .. } => Self::Connected,
            Connection::NotConnected
            | Connection::Connecting
            | Connection::LoggingIn { .. }
            | Connection::Failed { .. }
            | Connection::HostKeyChanged { .. } => Self::Other,
        }
    }
}

pub fn host<'a>(state: &'a State, id: &HostId) -> Option<&'a Host> {
    state.hosts.iter().find(|host| host.id == *id)
}

/// Everything except a saved tunnel that nobody started. Never without a port that is open to
/// anyone, whatever else the tunnel says.
pub fn is_active(tunnel: &Tunnel) -> bool {
    tunnel.status != TunnelStatus::NotRunning || maybe_anyone(tunnel)
}

/// The first scan right after opening does not count: it ends within seconds.
pub fn maybe_anyone(tunnel: &Tunnel) -> bool {
    match who(tunnel) {
        Some(WhoCanConnect::Anyone) => true,
        Some(WhoCanConnect::NotConfirmed) => tunnel.status != TunnelStatus::Checking,
        Some(WhoCanConnect::Nobody | WhoCanConnect::ServerOnly) | None => false,
    }
}

/// Whether there is a connection to end, also one that is still being made. The login of another
/// client is not ours to end.
pub fn can_disconnect(host: &Host, client: Option<&ClientId>) -> bool {
    match &host.connection {
        Connection::Connected { .. } | Connection::Connecting | Connection::Reconnecting { .. } => {
            true
        }
        Connection::LoggingIn { client_id, .. } => Some(client_id) == client,
        _ => false,
    }
}

/// `None` for a forward.
pub fn who(tunnel: &Tunnel) -> Option<WhoCanConnect> {
    match tunnel.direction {
        Direction::Forward => None,
        Direction::Expose {
            who_can_connect, ..
        } => Some(who_can_connect),
    }
}

pub fn needs_look(tunnel: &Tunnel) -> bool {
    tunnel.needs_look || maybe_anyone(tunnel)
}

/// Without the saved ones that do not run: open to anyone, then other problems, then the rest.
pub fn tunnels<'a>(state: &'a State, host: &HostId) -> Vec<&'a Tunnel> {
    let mut tunnels: Vec<_> = (state.tunnels.iter())
        .filter(|tunnel| tunnel.host_id == *host && is_active(tunnel))
        .collect();
    tunnels.sort_by_key(|tunnel| (!maybe_anyone(tunnel), !needs_look(tunnel)));
    tunnels
}

fn matches(filter: &str, values: &[&str]) -> bool {
    let wanted = filter.trim().to_lowercase();
    (values.iter()).any(|value| value.to_lowercase().contains(&wanted))
}

/// A hidden host with a running tunnel shows: that tunnel must not be out of sight.
pub fn visible_hosts(state: &State) -> impl Iterator<Item = &Host> {
    let has_tunnel = |host: &Host| {
        (state.tunnels.iter()).any(|tunnel| tunnel.host_id == host.id && is_active(tunnel))
    };
    (state.hosts.iter()).filter(move |host| !host.hidden || has_tunnel(host))
}

/// Never an empty group.
pub fn hosts<'a>(state: &'a State, filter: &str) -> Vec<(Group, Vec<&'a Host>)> {
    let shown: Vec<_> = visible_hosts(state)
        .filter(|host| {
            let target = host.target.as_ref();
            let user = target.map_or("", |target| target.user.as_str());
            let address = target.map_or("", |target| target.address.as_str());
            matches(filter, &[host.name.as_str(), user, address])
        })
        .collect();
    let group = |group| {
        let hosts = shown.iter().copied();
        let hosts: Vec<_> = (hosts.filter(|host| Group::of(&host.connection) == group)).collect();
        (!hosts.is_empty()).then_some((group, hosts))
    };
    Group::ALL.into_iter().filter_map(group).collect()
}

/// A row of a port list. The program belongs to it: when another one takes the port, the row
/// that the user has picked is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortId {
    pub port: u16,
    addresses: Vec<String>,
    program: Option<String>,
    /// Tells rows apart that are the same in all of these.
    copy: usize,
}

pub fn ports<'a>(scan: &'a Scan, filter: &str) -> Vec<(PortId, &'a ListeningPort)> {
    let Scan::Done { ports, .. } = scan else {
        return vec![];
    };
    let mut rows: Vec<(PortId, &ListeningPort)> = Vec::new();
    for port in ports {
        let number = port.port.to_string();
        let text = |label: &'a Option<_>| label.as_ref().map_or("", crate::proto::Label::as_str);
        if !matches(filter, &[&number, text(&port.program), text(&port.usually)]) {
            continue;
        }
        let mut id = PortId {
            port: port.port,
            addresses: (port.addresses.iter())
                .map(|address| address.as_str().to_string())
                .collect(),
            program: (port.program.as_ref()).map(|name| name.as_str().to_string()),
            copy: 0,
        };
        // They are sorted by port, so the same ones are next to each other.
        let twins = (rows.iter().rev()).take_while(|(row, _)| row.port == id.port);
        id.copy = (twins
            .filter(|(row, _)| row.addresses == id.addresses && row.program == id.program))
        .count();
        rows.push((id, port));
    }
    rows
}

/// The program that a tunnel to this port ends at in place of this one. With two programs on one
/// port, ssh reaches only one of them.
pub fn reached_instead<'a>(scan: &'a Scan, port: &ListeningPort) -> Option<&'a ListeningPort> {
    let Scan::Done { ports, .. } = scan else {
        return None;
    };
    let mut others = ports.iter().filter(|row| row.port == port.port);
    others.find(|row| port.not_reached && !row.not_reached)
}

/// The running tunnels that lead to this row. A new one never leads to a row that is not reached,
/// but one from before the other program came still does: its program tells.
pub fn forwards_of<'a>(state: &'a State, host: &Host, port: &ListeningPort) -> Vec<&'a Tunnel> {
    let is_behind = |tunnel: &Tunnel, row: &ListeningPort| {
        tunnel.program.is_some() && row.program == tunnel.program
    };
    let same_port: Vec<_> = match &host.scan {
        Scan::Done { ports, .. } => ports.iter().filter(|row| row.port == port.port).collect(),
        _ => vec![],
    };
    // Of two rows with the right program, or of none, the one that ssh reaches.
    let leads_here = |tunnel: &Tunnel| {
        let mut others = same_port
            .iter()
            .filter(|row| row.not_reached != port.not_reached);
        match port.not_reached {
            true => is_behind(tunnel, port) && !others.any(|row| is_behind(tunnel, row)),
            false => is_behind(tunnel, port) || !others.any(|row| is_behind(tunnel, row)),
        }
    };
    let mut tunnels = tunnels(state, &host.id);
    tunnels.retain(|tunnel| {
        tunnel.direction == Direction::Forward
            && tunnel.server_port == port.port
            && leads_here(tunnel)
            && !matches!(
                tunnel.status,
                TunnelStatus::Refused { .. } | TunnelStatus::Stopped | TunnelStatus::NotRunning
            )
    });
    tunnels
}
