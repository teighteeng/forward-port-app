//! `fwd status`: what the daemon has open.

use super::say;
use super::session::Session;
use crate::proto::State;
use crate::proto::state::{Answering, Connection, Direction, Tunnel, TunnelStatus};

pub fn print(session: &Session, json: bool) {
    if json {
        super::print_json(&session.state);
        return;
    }
    say(&summary(&session.state));
    for host in &session.state.hosts {
        if let Some(text) = connection(&host.connection) {
            say(&format!("  {}  {text}", host.name.as_str()));
        }
    }
    for tunnel in &session.state.tunnels {
        say(&format!("  {}", line(session, tunnel)));
    }
}

fn summary(state: &State) -> String {
    let count = |number: usize, what: &str| match number {
        1 => format!("1 {what}"),
        _ => format!("{number} {what}s"),
    };
    let connected = (state.hosts.iter())
        .filter(|host| matches!(host.connection, Connection::Connected { .. }))
        .count();
    let open = (state.tunnels.iter())
        .filter(|tunnel| tunnel.status == TunnelStatus::Open)
        .count();
    format!(
        "{} connected, {} open",
        count(connected, "host"),
        count(open, "tunnel")
    )
}

fn connection(connection: &Connection) -> Option<String> {
    Some(match connection {
        Connection::NotConnected => return None,
        Connection::Connecting => "connecting".into(),
        Connection::LoggingIn { .. } => "logging in".into(),
        Connection::Connected { response_ms } => format!("connected, {response_ms} ms"),
        Connection::Reconnecting { .. } => "reconnecting".into(),
        Connection::NeedsLogin => "needs login".into(),
        Connection::Dropped => "disconnected, the connection dropped".into(),
        Connection::Failed { .. } => "could not connect".into(),
        Connection::HostKeyChanged { .. } => "host key changed".into(),
    })
}

/// This machine is on the left, the arrow points at the program that answers.
pub fn line(session: &Session, tunnel: &Tunnel) -> String {
    let arrow = match tunnel.direction {
        Direction::Forward => "->",
        Direction::Expose { .. } => "<-",
    };
    let mut line = format!(
        "127.0.0.1:{} {arrow} {}:{}",
        tunnel.local_port,
        session.host_name(&tunnel.host_id),
        tunnel.server_port
    );
    if let Some(program) = &tunnel.program {
        line += &format!("  {}", program.as_str());
    }
    let status = match &tunnel.status {
        TunnelStatus::Open if tunnel.answering == Answering::No => "open, no answer",
        TunnelStatus::Open => "open",
        TunnelStatus::Opening | TunnelStatus::Checking => "opening",
        TunnelStatus::Reconnecting => "reconnecting",
        TunnelStatus::Closed { .. } => "closed",
        TunnelStatus::Refused { .. } => "could not open",
        TunnelStatus::Stopped => "stopped, the connection dropped",
        TunnelStatus::NotRunning => "not running",
    };
    line + "  " + status
}
