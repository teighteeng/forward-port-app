//! `fwd scan`, `fwd forward`, `fwd expose`, `fwd start` and `fwd stop`.

use super::session::{Failure, Session, no_scan};
use super::{complain, print_json, say, status};
use crate::NAME;
use crate::proto::action::{Action, OpenTo, ShownProgram};
use crate::proto::reply::{Error, cannot_look};
use crate::proto::state::{Connection, Host, ListeningPort, Refusal, Scan, Tunnel, TunnelStatus};
use crate::proto::{Label, Outcome};
use crate::scan::{is_complete_for, reached_by};

pub fn scan(session: &mut Session, name: &str, json: bool) -> Result<(), Failure> {
    let host_id = session.host_id(name)?;
    // To connect also brings back the tunnels that reconnect by themselves, so only when needed.
    let is_connected = |host: &Host| matches!(host.connection, Connection::Connected { .. });
    if !session.host(&host_id).is_some_and(is_connected) {
        session.act(Action::Connect {
            host_id: host_id.clone(),
        })?;
    }
    session.act(Action::Scan {
        host_id: Some(host_id.clone()),
    })?;
    let host = session.host(&host_id);
    let host = host.ok_or_else(|| {
        let text = "the host is gone from the list, another client has removed it: add it again";
        Failure::Known(Error::NotFound, text.into())
    })?;
    if json {
        print_json::<Host>(host);
    }
    match &host.scan {
        Scan::Done {
            ports,
            ports_left_out,
            may_miss_ports,
            ..
        } => {
            if !json {
                print_ports(ports, *ports_left_out, *may_miss_ports);
            }
            Ok(())
        }
        Scan::Failed { ssh_text } if !ssh_text.is_empty() => {
            let text = ssh_text.lines().join("\n");
            Err(Failure::Other(format!("{}\n{text}", no_scan(&host.scan))))
        }
        // The host was printed, and says it too.
        scan => Err(Failure::Other(no_scan(scan).into())),
    }
}

fn print_ports(ports: &[ListeningPort], left_out: u32, may_miss: bool) {
    let rows = ports.iter().map(|port| {
        let program = port.program.as_ref().map_or("?", |name| name.as_str());
        let addresses: Vec<_> = port.addresses.iter().map(|a| a.as_str()).collect();
        (port.port, program, addresses.join(", "))
    });
    let rows: Vec<_> = rows.collect();
    let width = |row: &(u16, &str, String)| row.1.chars().count();
    let width = rows.iter().map(width).max().unwrap_or(0);
    let width = width.max("PROGRAM".len());
    if rows.is_empty() && may_miss {
        say("the scan shows no ports");
    } else if rows.is_empty() {
        say("no ports are open on the server");
    } else {
        say(&format!("{:>5}  {:<width$}  ADDRESS", "PORT", "PROGRAM"));
    }
    for (port, program, addresses) in rows {
        say(&format!("{port:>5}  {program:<width$}  {addresses}"));
    }
    if left_out > 0 {
        say(&format!("and {left_out} more"));
    }
    if may_miss {
        say("there can be more: the server does not let the scan see every port");
    }
}

pub fn forward(
    session: &mut Session,
    name: &str,
    server_port: u16,
    local_port: u16,
    json: bool,
) -> Result<(), Failure> {
    let host_id = session.host_id(name)?;
    let action = Action::Forward {
        host_id,
        server_port,
        local_port,
    };
    open(session, action, json)
}

pub fn expose(
    session: &mut Session,
    name: &str,
    local_port: u16,
    server_port: u16,
    open_to: OpenTo,
    json: bool,
) -> Result<(), Failure> {
    let host_id = session.host_id(name)?;
    let program = match open_to {
        OpenTo::ServerOnly => None,
        OpenTo::Anyone => agreed_program(session, name, (local_port, server_port), None)?,
    };
    let action = Action::Expose {
        host_id,
        local_port,
        server_port,
        open_to,
        program,
    };
    open(session, action, json)
}

/// Which program `--anyone --yes` agrees to, for the daemon. It is said before anything opens, and
/// another one gets nothing. When nothing has the port, it is for the first one that comes there.
fn agreed_program(
    session: &mut Session,
    host: &str,
    (local_port, server_port): (u16, u16),
    known: Option<Label>,
) -> Result<Option<ShownProgram>, Failure> {
    let program = match known {
        Some(name) => Some(ShownProgram { name: Some(name) }),
        None => listening(session, local_port)?,
    };
    let who = match &program {
        Some(ShownProgram { name: Some(name) }) => name.as_str(),
        Some(ShownProgram { name: None }) => "a program whose name is not visible",
        None => "the first program that comes there, because none is there now,",
    };
    complain(&format!(
        "opening port {server_port} on {host} to anyone who can reach it, for {who} on port \
         {local_port} of this machine\n"
    ));
    Ok(program)
}

/// What has this port now.
fn listening(session: &mut Session, local_port: u16) -> Result<Option<ShownProgram>, Failure> {
    session.act(Action::Scan { host_id: None })?;
    let scan = &session.state.local_scan;
    if let Some((row, _)) = reached_by(scan, local_port) {
        let name = row.program.clone();
        return Ok(Some(ShownProgram { name }));
    }
    if is_complete_for(scan, local_port) {
        return Ok(None);
    }
    let error = Error::Refused {
        reason: Refusal::Other,
        tunnel_id: None,
    };
    let text = cannot_look(local_port).lines().join(" ");
    let next = format!("Try again, or open {NAME}, which can ask you.");
    Err(Failure::Known(error, format!("{text} {next}")))
}

fn open(session: &mut Session, action: Action, json: bool) -> Result<(), Failure> {
    let id = session.act(action)?;
    let mut tunnels = session.state.tunnels.iter();
    // Another client can be faster and stop it again.
    let tunnel = tunnels.find(|tunnel| Some(&tunnel.id) == id.as_ref());
    let tunnel = tunnel.ok_or_else(|| {
        let text = "the tunnel was opened, and another client has stopped it: try again";
        Failure::Known(Error::NotFound, text.into())
    })?;
    if json {
        print_json::<Tunnel>(tunnel);
    } else {
        say(&status::line(session, tunnel));
    }
    Ok(())
}

/// `which` is a local port or the id of a tunnel. A saved tunnel can have the same local port as
/// another one, so for a port the ones that are `meant` go first.
pub fn find(session: &Session, which: &str, meant: fn(&Tunnel) -> bool) -> Result<Tunnel, Failure> {
    let port: Option<u16> = which.parse().ok();
    let mut found: Vec<_> = (session.state.tunnels.iter())
        .filter(|tunnel| Some(tunnel.local_port) == port || tunnel.id.0 == which)
        .collect();
    if found.iter().any(|tunnel| meant(tunnel)) {
        found.retain(|tunnel| meant(tunnel));
    }
    match found[..] {
        [] => {
            let text = format!(
                "no tunnel has the local port or id {which}, {NAME} status shows the ports"
            );
            Err(Failure::Known(Error::NotFound, text))
        }
        [tunnel] => Ok(tunnel.clone()),
        _ => {
            let list = found.iter().map(|tunnel| {
                let line = status::line(session, tunnel);
                format!("\n  {}  {line}", tunnel.id.0)
            });
            let list: String = list.collect();
            let text = format!("several tunnels have the local port {which}, name one by its id:");
            Err(Failure::Known(Error::NotPossible, text + &list))
        }
    }
}

/// Not open and not on its way.
fn is_away(tunnel: &Tunnel) -> bool {
    matches!(
        tunnel.status,
        TunnelStatus::NotRunning
            | TunnelStatus::Stopped
            | TunnelStatus::Closed { .. }
            | TunnelStatus::Refused { .. }
    )
}

/// With "anyone" only one that was closed: that is the answer to why.
pub fn start(
    session: &mut Session,
    which: &str,
    open_to: OpenTo,
    json: bool,
) -> Result<(), Failure> {
    let tunnel = find(session, which, is_away)?;
    let tunnel_id = tunnel.id.clone();
    let action = match open_to {
        OpenTo::ServerOnly => Action::Start { tunnel_id },
        OpenTo::Anyone => {
            if !matches!(tunnel.status, TunnelStatus::Closed { .. }) {
                let text = "--anyone is for a tunnel that was closed: start this one without it";
                return Err(Failure::Known(Error::NotPossible, text.into()));
            }
            let host = session.host_name(&tunnel.host_id).to_string();
            let ports = (tunnel.local_port, tunnel.server_port);
            let program = agreed_program(session, &host, ports, tunnel.program)?;
            Action::AllowAnyone { tunnel_id, program }
        }
    };
    open(session, action, json)
}

pub fn stop(session: &mut Session, which: &str, json: bool) -> Result<(), Failure> {
    let is_there = |tunnel: &Tunnel| tunnel.status != TunnelStatus::NotRunning;
    let tunnel_id = find(session, which, is_there)?.id;
    session.act(Action::Stop { tunnel_id })?;
    say_done(json, "stopped");
    Ok(())
}

pub fn stop_all(session: &mut Session, json: bool) -> Result<(), Failure> {
    session.act(Action::StopAll)?;
    say_done(json, "all tunnels and connections are closed");
    Ok(())
}

pub fn say_done(json: bool, text: &str) {
    if json {
        print_json(&Outcome::Done {
            tunnel_id: None,
            host_id: None,
        });
    } else {
        say(text);
    }
}
