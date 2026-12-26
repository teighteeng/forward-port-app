//! What the screens and dialogs say about the ports of this machine, the tunnels of all hosts, and
//! what opens a port on a server.

use super::{Message, Status, Tone, count, host_name, label, message, refusal, status};
use crate::proto::state::{
    CannotTell, ClosedReason, Host, Refusal, Scan, Tunnel, TunnelStatus, WhoCanConnect,
};
use crate::proto::{HostId, Label, State};
use crate::tui::lists::{self, Section};
use crate::tui::subject::{Anyone, Subject};
use crate::tui::text::{cut_middle, width};

// The ports of this machine

/// In place of the list.
pub fn local_scan(scan: &Scan, shows_system: bool) -> Option<Message> {
    let by_number = "You can still expose a port if you know its number.";
    let system = lists::system_ports(scan);
    Some(match scan {
        Scan::Done {
            ports,
            may_miss_ports: true,
            ..
        } if ports.is_empty() => message(
            "No ports found",
            format!("The scan of this machine may not see every port. {by_number}"),
        ),
        Scan::Done { ports, .. } if ports.is_empty() => message(
            "Nothing to expose",
            "No program on this machine is listening on a port.",
        ),
        Scan::Done { ports, .. } if ports.len() == system && !shows_system => message(
            "Nothing to expose",
            "Only programs of the system are listening on this machine. Press v to see them.",
        ),
        Scan::Done { .. } => return None,
        Scan::NotScanned | Scan::Scanning => message(
            "Scanning ports",
            "Reading what is listening on this machine.",
        ),
        Scan::NoTool => message(
            "Cannot scan this machine",
            format!("It has none of the tools the scan needs (ss, netstat or lsof). {by_number}"),
        ),
        Scan::NoShell => message("The scan of this machine failed", by_number),
        Scan::Failed { ssh_text } => Message {
            ssh_text: ssh_text.clone(),
            ..message("The scan of this machine failed", by_number)
        },
    })
}

/// Below the list.
pub fn system_ports(number: usize, shown: bool) -> String {
    let verb = if shown { "hides" } else { "shows" };
    format!("v {verb} {}", count(number, "system port"))
}

/// In the row of the port of this machine that this tunnel leads to.
pub fn exposed(tunnel: &Tunnel) -> Status {
    let port = tunnel.server_port;
    let to = |text: &str, tone| status(format!("{text}, port {port}"), tone);
    match (lists::who(tunnel), &tunnel.status) {
        (Some(WhoCanConnect::Anyone), _) => to("! open to anyone", Tone::Warning),
        (Some(WhoCanConnect::NotConfirmed), _) if lists::maybe_anyone(tunnel) => {
            to("? not confirmed", Tone::Warning)
        }
        (Some(WhoCanConnect::Nobody), TunnelStatus::Checking | TunnelStatus::Open) => {
            status("checking, not open yet", Tone::Plain)
        }
        (Some(WhoCanConnect::ServerOnly), TunnelStatus::Open) => to("server only", Tone::Good),
        _ => {
            let Status { text, tone } = super::tunnel(tunnel);
            to(&text, tone)
        }
    }
}

/// The same for a narrow terminal, where the port is only below the list.
pub fn exposed_short(tunnel: &Tunnel) -> Status {
    match (lists::who(tunnel), &tunnel.status) {
        (Some(WhoCanConnect::ServerOnly), TunnelStatus::Open) => status("server only", Tone::Good),
        _ => super::tunnel_state(tunnel),
    }
}

// The tunnels of all hosts

pub fn section(section: Section) -> &'static str {
    match section {
        Section::NeedsLook => "Needs a look",
        Section::Active => "Active",
        Section::Saved => "Saved, not running",
    }
}

pub fn all_title(state: &State, scope: Option<&HostId>) -> String {
    match scope.and_then(|id| lists::host(state, id)) {
        None => "Tunnels, all hosts".into(),
        Some(host) => format!("Tunnels, {}", host.name.as_str()),
    }
}

pub fn no_tunnels() -> Message {
    message(
        "No tunnels yet",
        "Open a host, then forward one of its ports. Tunnels you save stay here after they stop.",
    )
}

/// Of the host that the user has picked.
pub fn no_tunnels_of(state: &State, id: &HostId) -> Message {
    let host = host_name(state, id);
    message(
        format!("No tunnels of {host}"),
        "Press f to pick another host, or all of them.",
    )
}

pub fn no_tunnel_matches(filter: &str) -> Message {
    message(
        format!("No match for \"{}\"", super::short(filter)),
        "The filter looks at host names, port numbers and program names.",
    )
}

pub const PICK_HOST: &str = "Show the tunnels of";
pub const ALL_HOSTS: &str = "All hosts";

/// "localhost:5432 to postgres", or "3000 node".
fn name(is_forward: bool, local_port: u16, program: Option<&Label>) -> String {
    match (is_forward, program) {
        (true, None) => format!("localhost:{local_port}"),
        (true, Some(program)) => format!("localhost:{local_port} to {}", label(program)),
        (false, None) => format!("port {local_port}"),
        (false, Some(program)) => format!("{} on port {local_port}", label(program)),
    }
}

// Questions about a tunnel

pub const GONE: &str = "That tunnel is no longer in the list, so the question was closed.";
pub const CHANGED: &str = "That tunnel has changed, so the question was closed. Look at it again.";

/// The daemon has noticed it, after the yes.
pub fn not_for_another(local_port: u16) -> String {
    format!(
        "The program on port {local_port} of this machine is not the same any more. Nothing was \
         opened."
    )
}

pub fn other_program(local_port: u16) -> String {
    format!(
        "The program on port {local_port} of this machine is not the same any more, so the \
         question was closed. Nothing was opened."
    )
}

/// Title, text and a first number for another port of this tunnel.
pub fn change_port(state: &State, tunnel: &Tunnel) -> (String, String, u16) {
    let (local, server) = (tunnel.local_port, tunnel.server_port);
    let host = host_name(state, &tunnel.host_id);
    if let TunnelStatus::Refused { reason, .. } = &tunnel.status {
        if let Some(texts) = super::other_port(reason, local, server, &tunnel.host_id, state) {
            return texts;
        }
        let title = match reason {
            Refusal::ServerPortTaken { .. } => Some(format!("! Port {server} is taken")),
            Refusal::ServerPortNeedsRoot => Some(format!("! Port {server} needs a root login")),
            _ => None,
        };
        if let Some(title) = title {
            let text = refusal(reason, local, server, &tunnel.host_id, state);
            return (title, text, server);
        }
    }
    let subject = Subject::of(tunnel);
    let program = tunnel.program.as_ref();
    let program = program.map_or_else(|| format!("port {}", program_port(&subject)), label);
    let title = format!("Another port for {program}");
    match subject.is_forward {
        true => (
            title,
            "Choose the port it gets on this machine. The tunnel starts with it.".into(),
            local,
        ),
        false => (
            title,
            format!("Choose the port it gets on {host}. The tunnel starts with it."),
            server,
        ),
    }
}

fn program_port(tunnel: &Subject) -> u16 {
    match tunnel.is_forward {
        true => tunnel.server_port,
        false => tunnel.local_port,
    }
}

/// `other` has the port already.
pub fn port_of_another(port: u16, other: &Tunnel, state: &State) -> String {
    let host = host_name(state, &other.host_id);
    let it = Subject::of(other);
    let what = name(it.is_forward, other.local_port, other.program.as_ref());
    let place = match it.is_forward {
        true => "this machine".into(),
        false => host.clone(),
    };
    let saved = match other.status {
        TunnelStatus::NotRunning => "saved ",
        _ => "",
    };
    let to = if it.is_forward { "at" } else { "to" };
    format!("! Port {port} on {place} belongs to the {saved}tunnel {what} {to} {host}.")
}

pub fn forget(state: &State, tunnel: &Subject) -> (String, String) {
    let host = host_name(state, &tunnel.host_id);
    let what = name(
        tunnel.is_forward,
        tunnel.local_port,
        tunnel.program.as_ref(),
    );
    let to = if tunnel.is_forward { "at" } else { "to" };
    (
        "! Forget this tunnel?".into(),
        format!("The saved tunnel {what} {to} {host} leaves the list. Nothing else changes."),
    )
}

// This machine's ports on a server

pub fn pick_server_port(host: &Host, program: Option<&Label>, port: u16) -> (String, String) {
    let program = program.map_or_else(|| format!("port {port}"), label);
    (
        format!("Expose {program}"),
        format!(
            "Choose the port it gets on {}, for the server only. If the server would open it to \
             anyone, you are asked first.",
            label(&host.name)
        ),
    )
}

pub fn expose_by_number(host: &Host) -> (String, String) {
    (
        "Expose a port by number".into(),
        format!(
            "Type the number of the port you want on {}, for the server only. If the server \
             would open it to anyone, you are asked first.",
            label(&host.name)
        ),
    )
}

pub fn anyone_title(question: &Anyone, cells: usize) -> String {
    let port = question.server_port();
    let short = format!("! Port {port} open to anyone?");
    let title = match &question.reason {
        None => format!("! Open port {port} to anyone?"),
        Some(ClosedReason::CannotTell { .. }) => format!("! Port {port} may be open to anyone"),
        Some(_) => format!("! Port {port} would be open to anyone"),
    };
    match width(&title) <= cells {
        true => title,
        false => short,
    }
}

pub fn anyone(state: &State, question: &Anyone) -> String {
    let host = host_name(state, question.host_id());
    let (local, server) = (question.local_port(), question.server_port());
    let mut text = match &question.reason {
        Some(reason) => {
            let program = question.program().map(|program| {
                let program = label(program);
                format!(" It leads to {program} on port {local} on this machine.")
            });
            let program = program.unwrap_or_default();
            let checked = checked(reason, &host, server);
            format!("{checked}{program} Nothing is open yet.")
        }
        None => {
            let program = question.program();
            let what = program.map_or_else(String::new, |it| format!("{} on ", label(it)));
            let through = match local == server {
                true => String::new(),
                false => format!(" through port {server} there"),
            };
            format!(
                "Anyone who can reach {host} will be able to connect{through} to {what}port \
                 {local} on this machine."
            )
        }
    };
    if question.program().is_none() {
        text += &match question.nothing_listens() {
            true => format!(
                " Nothing is listening on port {local} now, so the first program that comes there \
                 is meant."
            ),
            false => cannot_see(local),
        };
    }
    text
}

/// Starts with a blank.
pub fn cannot_see(local_port: u16) -> String {
    format!(
        " Forward Port cannot see which program uses port {local_port}, so it would not notice \
         another one."
    )
}

/// What the check before opening has found.
fn checked(reason: &ClosedReason, host: &str, port: u16) -> String {
    match reason {
        ClosedReason::CannotTell {
            cause: CannotTell::NoScan,
        } => format!(
            "{host} cannot be scanned, so the app cannot check who could connect to port {port} \
             there. It may be open to anyone."
        ),
        ClosedReason::CannotTell {
            cause: CannotTell::UnclearScan,
        } => format!(
            "The scan cannot tell who could connect to port {port} on {host}. It may be open to \
             anyone."
        ),
        ClosedReason::OpenedToAnyone => format!(
            "{host} opened port {port} to anyone for a moment. Forward Port closed it at once."
        ),
        ClosedReason::WouldOpenToAnyone | ClosedReason::ProgramChanged => {
            format!("{host} would open port {port} to anyone.")
        }
    }
}

/// When there is no place for the question.
pub fn not_exposed(
    state: &State,
    host: &HostId,
    server_port: u16,
    reason: &ClosedReason,
) -> String {
    let host = host_name(state, host);
    format!("{} Nothing is open.", checked(reason, &host, server_port))
}

// Copy and open

/// Of a forward, as the menu bar app opens it.
pub fn url(tunnel: &Tunnel) -> String {
    let scheme = match tunnel.server_port {
        443 | 8443 => "https",
        _ => "http",
    };
    format!("{scheme}://localhost:{}", tunnel.local_port)
}

pub fn copied(address: &str, is_on: Option<&str>) -> String {
    let place = is_on.map_or(String::new(), |host| format!(", for programs on {host},"));
    format!(
        "{address}{place} was sent to the clipboard. If pasting it gives nothing, your terminal \
         does not allow that."
    )
}

pub fn opening(url: &str) -> String {
    format!("Opening {url} in your browser.")
}

pub fn cannot_open(url: &str) -> String {
    format!("No program was found that opens {url}. Open it by hand.")
}

pub const OPENING_SETTINGS: &str = "Opening System Settings.";

// Quit

pub fn stop_all(state: &State) -> (String, String) {
    let hosts = lists::active_by_host(state);
    let all: usize = hosts.iter().map(|(_, number)| number).sum();
    /// The rest is only counted.
    const MOST: usize = 3;
    let mut parts: Vec<_> = (hosts.iter().take(MOST).enumerate())
        .map(|(place, (id, number))| {
            let host = lists::host(state, id);
            let host =
                host.map_or_else(|| "a server".into(), |it| cut_middle(it.name.as_str(), 40));
            match place {
                0 => {
                    let verb = if *number == 1 { "goes" } else { "go" };
                    format!("{} {verb} to {host}", count(*number, "tunnel"))
                }
                _ => format!("{number} to {host}"),
            }
        })
        .collect();
    let others = &hosts[hosts.len().min(MOST)..];
    if !others.is_empty() {
        let number: usize = others.iter().map(|(_, number)| number).sum();
        parts.push(format!("{number} to {}", count(others.len(), "other host")));
    }
    let Some(last) = parts.pop() else {
        return (
            "! Stop everything and quit?".into(),
            "No tunnel is open now.".into(),
        );
    };
    let list = match parts.is_empty() {
        true => last,
        false => format!("{} and {last}", parts.join(", ")),
    };
    let them = if all == 1 { "it" } else { "them" };
    (
        format!("! Stop {} and quit?", count(all, "tunnel")),
        format!("{list}. To leave {them} running, quit with q instead."),
    )
}

pub const STOPPING_TITLE: &str = "Stopping everything";
pub const STOPPING: &str = "Forward Port quits when all tunnels and connections are closed.";

pub const NOT_ALL_STOPPED: &str = "Not everything was stopped, so Forward Port has not quit.";
