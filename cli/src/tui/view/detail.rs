//! The host that is open: its tunnels, and the ports of the server.

use super::{Block, FilterLine, First, banner, window};
use crate::proto::state::{Connection, Host, Refusal, Scan, Tunnel, TunnelStatus};
use crate::proto::{ClientId, State};
use crate::tui::app::{App, Pane, Tab};
use crate::tui::lists;
use crate::tui::text::wrap;
use crate::tui::words::{self, Message, Status};

#[derive(Debug, Clone, PartialEq)]
pub struct DetailPane {
    pub x: usize,
    pub width: usize,
    pub height: usize,
    pub focused: bool,
    pub title: String,
    pub login: String,
    pub status: Status,
    pub banner: Vec<(bool, String)>,
    pub body: DetailBody,
}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)] // there is one of them
pub enum DetailBody {
    Message(Block),
    Lists { tunnels: Tunnels, ports: Ports },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tunnels {
    pub title: String,
    pub rows: Vec<TunnelRow>,
    /// In place of rows.
    pub empty: Option<&'static str>,
    /// How many are out of sight. Never leaves out one that is open to anyone.
    pub more: Vec<Status>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TunnelRow {
    pub current: bool,
    /// This machine is on the left, the arrow points at the program that answers.
    pub left: String,
    pub arrow: &'static str,
    pub server_port: String,
    /// The program of a forward, or who can connect to an exposed port.
    pub middle: Status,
    /// Must not be cut.
    pub middle_is_warning: bool,
    pub status: Status,
    /// Whole sentences below it.
    pub notice: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ports {
    pub focused: bool,
    /// The two lists, and whether each one is the one below.
    pub tabs: [(String, bool); 2],
    pub filter: Option<FilterLine>,
    pub rows: Vec<PortRow>,
    /// The line after the rows, about the ports of the system.
    pub system: Option<String>,
    /// In place of rows.
    pub message: Option<Block>,
    /// "1-10 of 14".
    pub range: Option<String>,
    /// About the selected port or tunnel.
    pub footer: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PortRow {
    pub current: bool,
    pub port: String,
    pub program: String,
    pub address: String,
    /// How many more addresses there are: "+1".
    pub more_addresses: String,
    /// Where it already goes.
    pub tunnel: Option<Status>,
}

/// In place of the ports, or of the tunnels too. For the keys as well.
pub(super) fn message(app: &App, host: &Host) -> Option<Message> {
    let state = app.state.as_ref()?;
    let tunnels = lists::tunnels(state, &host.id);
    let stopped = tunnels
        .iter()
        .filter(|tunnel| tunnel.status == TunnelStatus::Stopped);
    let is_asked = app.is_asked_about(&host.id);
    words::connection(host, stopped.count(), app.client_id.as_ref(), is_asked).or_else(|| {
        match (app.tab, &host.scan) {
            // Nothing can be opened there from this side either.
            (_, Scan::NoShell) | (Tab::Server, _) => {
                words::scan(host, state.settings.scan_every_seconds)
            }
            (Tab::ThisMachine, _) => {
                words::tunnels::local_scan(&state.local_scan, app.shows_system)
            }
        }
    })
}

/// Whether nothing but a message is of any use. Never while there are tunnels to look at.
pub(super) fn is_only_message(state: &State, host: &Host) -> bool {
    let has_lists = match host.connection {
        Connection::Connected { .. } => host.scan != Scan::NoShell,
        Connection::Reconnecting { .. } | Connection::NeedsLogin | Connection::Dropped => true,
        _ => false,
    };
    !has_lists && lists::tunnels(state, &host.id).is_empty()
}

pub(super) fn build(
    app: &App,
    x: usize,
    width: usize,
    height: usize,
    first: &mut First,
) -> Option<DetailPane> {
    let state = app.state.as_ref()?;
    let host = app.opened_host()?;
    let client: Option<&ClientId> = app.client_id.as_ref();
    let focused = app.pane != Pane::Hosts;
    let only_message = is_only_message(state, host);
    let star = if focused && only_message { "* " } else { "" };
    let mut texts = words::reconnecting(state);
    texts.extend(words::same_name(host));
    let mut pane = DetailPane {
        x,
        width,
        height,
        focused,
        title: format!("{star}{}", host.name.as_str()),
        login: words::login(host),
        status: words::host_long(host, client),
        banner: banner(&texts, width.saturating_sub(6), 4),
        body: DetailBody::Message(Block::new(&Message::default(), width, 0)),
    };
    // The frame and the login. A banner has its own line above it.
    let mut room = height.saturating_sub(3);
    if !pane.banner.is_empty() {
        room = room.saturating_sub(pane.banner.len() + 1);
    }
    let message = message(app, host);
    if only_message {
        let block = Block::new(&message.unwrap_or_default(), width, room.saturating_sub(1));
        pane.body = DetailBody::Message(block);
        return Some(pane);
    }

    // The lines above both lists, the tabs, and the line at the bottom with the one above it.
    let filter = match app.tab {
        Tab::Server => &app.port_filter,
        Tab::ThisMachine => &app.local_filter,
    };
    room = room.saturating_sub(5 + usize::from(filter.is_on()));
    let least = if message.is_some() { 4 } else { 1 };
    // Also the heading.
    let for_tunnels = room.saturating_sub(least + 1);
    let has_ports = message.is_none();
    let tunnels = tunnels(app, state, host, width, for_tunnels, has_ports, first);
    let used: usize = tunnels.rows.iter().map(|row| 1 + row.notice.len()).sum();
    let room = room.saturating_sub(used + 1);
    let ports = ports(app, state, host, message, width, room, first);
    pane.body = DetailBody::Lists { tunnels, ports };
    Some(pane)
}

fn tunnels(
    app: &App,
    state: &State,
    host: &Host,
    width: usize,
    room: usize,
    has_ports: bool,
    first: &mut First,
) -> Tunnels {
    /// The ports need the rest.
    const MOST: usize = 3;
    let focused = app.pane == Pane::Tunnels;
    let all = lists::tunnels(state, &host.id);
    let selected = app.tunnels.selected.as_ref().filter(|_| focused);
    let mut rows: Vec<_> = (all.iter())
        .map(|tunnel| {
            let mut row = row(state, tunnel, width);
            row.current = selected == Some(&tunnel.id);
            row.notice.truncate(room.saturating_sub(1));
            row
        })
        .collect();

    let fits = |from: usize, to: usize| {
        let height: usize = rows[from..to].iter().map(|row| 1 + row.notice.len()).sum();
        to - from <= MOST && height <= room
    };
    let mut from = first.tunnels.min(rows.len().saturating_sub(1));
    if let Some(selected) = rows.iter().position(|row| row.current) {
        from = from.min(selected);
        while from < selected && !fits(from, selected + 1) {
            from += 1;
        }
    } else if !focused {
        // The ones that need a look come first.
        from = 0;
    }
    while from > 0 && fits(from - 1, rows.len()) {
        from -= 1;
    }
    let mut to = from;
    while to < rows.len() && fits(from, to + 1) {
        to += 1;
    }
    first.tunnels = from;

    let hidden = all[..from].iter().chain(&all[to..]);
    let open = (hidden.filter(|tunnel| lists::maybe_anyone(tunnel))).count();
    let mut more = Vec::new();
    if open > 0 {
        more.push(words::hidden_open(open));
    }
    more.extend(words::hidden_tunnels(from + all.len() - to));
    let rows = rows.drain(from..to).collect();
    Tunnels {
        title: format!("{}Tunnels {}", if focused { "* " } else { "" }, all.len()),
        rows,
        empty: match (all.is_empty(), has_ports) {
            (false, _) => None,
            (true, true) => Some("None yet. Pick a port and press enter."),
            (true, false) => Some("None yet."),
        },
        more,
    }
}

pub(super) fn row(state: &State, tunnel: &Tunnel, width: usize) -> TunnelRow {
    let program = words::program(tunnel.program.as_ref()).to_string();
    let who = words::who(tunnel);
    let is_forward = lists::who(tunnel).is_none();
    let plain = |text| Status {
        text,
        tone: words::Tone::Plain,
    };
    let mut notice = words::tunnel_notice(state, tunnel)
        .map_or_else(Vec::new, |text| wrap(&text, width.saturating_sub(8)));
    // The other reasons say it in our words.
    if let TunnelStatus::Refused {
        reason: Refusal::Other,
        ssh_text,
    } = &tunnel.status
        && let Some(line) = ssh_text.lines().last()
    {
        let quote = wrap(&format!("ssh: {line}"), width.saturating_sub(8));
        notice.extend(quote.into_iter().take(3));
    }
    TunnelRow {
        current: false,
        left: match is_forward {
            true => format!("localhost:{}", tunnel.local_port),
            false => format!("{} {program}", tunnel.local_port),
        },
        arrow: if is_forward { "->" } else { "<-" },
        server_port: tunnel.server_port.to_string(),
        middle_is_warning: lists::maybe_anyone(tunnel),
        middle: match is_forward {
            true => plain(program),
            false => who.unwrap_or_else(|| plain(String::new())),
        },
        status: words::tunnel(tunnel),
        notice,
    }
}

fn ports(
    app: &App,
    state: &State,
    host: &Host,
    message: Option<Message>,
    width: usize,
    room: usize,
    first: &mut First,
) -> Ports {
    let focused = app.pane == Pane::Ports;
    let is_connected = matches!(host.connection, Connection::Connected { .. });
    let is_server = app.tab == Tab::Server;
    let (scan, filter, cursor, first) = match app.tab {
        Tab::Server => (&host.scan, &app.port_filter, &app.ports, &mut first.ports),
        Tab::ThisMachine => (
            &state.local_scan,
            &app.local_filter,
            &app.local_ports,
            &mut first.local_ports,
        ),
    };
    let (left_out, may_miss) = match scan {
        Scan::Done {
            ports_left_out,
            may_miss_ports,
            ..
        } => (*ports_left_out as usize, *may_miss_ports),
        _ => (0, false),
    };
    let mut pane = Ports {
        focused,
        tabs: tabs(state, host, is_connected, is_server),
        filter: FilterLine::of(filter),
        rows: vec![],
        system: None,
        message: None,
        range: None,
        footer: String::new(),
    };
    if app.pane == Pane::Tunnels {
        let tunnels = lists::tunnels(state, &host.id);
        let selected = app.tunnels.selected.as_ref();
        let tunnel = tunnels.iter().find(|tunnel| Some(&tunnel.id) == selected);
        pane.footer = tunnel.map_or_else(String::new, |tunnel| words::tunnel_flags(tunnel));
    }
    let rows = match is_server {
        true => lists::ports(scan, &filter.text),
        false => lists::local_ports(scan, &filter.text, app.shows_system),
    };
    let message =
        message.or_else(|| (rows.is_empty()).then(|| words::no_port_matches(&filter.text)));
    if let Some(message) = message {
        pane.message = Some(Block::new(&message, width, room));
        return pane;
    }
    let system = lists::system_ports(scan);
    // A filter looks at all of them.
    if !is_server && system > 0 && filter.text.trim().is_empty() {
        pane.system = Some(words::tunnels::system_ports(system, app.shows_system));
    }
    let room = match pane.system {
        Some(_) if room > 1 => room - 1,
        _ => room,
    };

    let ids: Vec<_> = rows.iter().map(|(id, _)| id.clone()).collect();
    let selected = cursor.index(&ids).filter(|_| focused);
    *first = window(*first, selected, rows.len(), room);
    let first = *first;
    let end = (first + room).min(rows.len());
    let range = words::range(first + 1, end, rows.len(), left_out, may_miss);
    pane.range = Some(range);
    let tunnel_of = |port| match is_server {
        true => (lists::forwards_of(state, host, port).first()).map(|it| words::port_tunnel(it)),
        false => {
            (lists::exposes_of(state, host, port).first()).map(|it| words::tunnels::exposed(it))
        }
    };
    if let Some(selected) = selected {
        let port = rows[selected].1;
        let has_tunnel = tunnel_of(port).is_some();
        pane.footer = words::port(port, lists::reached_instead(scan, port), has_tunnel);
    }
    pane.rows = (rows[first..end].iter().enumerate())
        .map(|(number, (_, port))| {
            let (address, more_addresses) = words::addresses(port);
            PortRow {
                current: selected == Some(first + number),
                port: port.port.to_string(),
                program: words::program(port.program.as_ref()).to_string(),
                address,
                more_addresses,
                tunnel: tunnel_of(port),
            }
        })
        .collect();
    pane
}

/// With the number of ports where it is known. The ones of the system do not count here.
fn tabs(state: &State, host: &Host, is_connected: bool, is_server: bool) -> [(String, bool); 2] {
    let number = |scan: &Scan| match scan {
        Scan::Done {
            ports,
            ports_left_out,
            ..
        } => format!(" {}", ports.len() + *ports_left_out as usize),
        _ => String::new(),
    };
    let server = match is_connected {
        true => number(&host.scan),
        false => String::new(),
    };
    let this = match &state.local_scan {
        Scan::Done {
            ports,
            ports_left_out,
            ..
        } => {
            let system = lists::system_ports(&state.local_scan);
            format!(" {}", ports.len() - system + *ports_left_out as usize)
        }
        _ => String::new(),
    };
    let tab = |text: String, is_shown| match is_shown {
        true => (format!("[ {text} ]"), true),
        false => (format!("  {text}  "), false),
    };
    [
        tab(format!("1 Server ports{server}"), is_server),
        tab(format!("2 This machine{this}"), !is_server),
    ]
}
