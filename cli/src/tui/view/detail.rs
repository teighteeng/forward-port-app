//! The host that is open: its tunnels, and the ports of the server.

use super::{Block, FilterLine, First, banner, window};
use crate::proto::state::{Connection, Host, Refusal, Scan, Tunnel, TunnelStatus};
use crate::proto::{ClientId, State};
use crate::tui::app::{App, Pane};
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
    pub tab: String,
    pub filter: Option<FilterLine>,
    pub rows: Vec<PortRow>,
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
    words::connection(host, stopped.count(), app.client_id.as_ref(), is_asked)
        .or_else(|| words::scan(host, state.settings.scan_every_seconds))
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
    let mut pane = DetailPane {
        x,
        width,
        height,
        focused,
        title: format!("{star}{}", host.name.as_str()),
        login: words::login(host),
        status: words::host_long(host, client),
        banner: banner(&words::reconnecting(state), width.saturating_sub(6), 4),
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
    room = room.saturating_sub(5 + usize::from(app.port_filter.is_on()));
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

    let hidden = || all[..from].iter().chain(&all[to..]);
    let open = (hidden().filter(|tunnel| lists::maybe_anyone(tunnel))).count();
    let mut more = Vec::new();
    if open > 0 {
        more.push(words::hidden_open(open));
    }
    more.extend(words::hidden(from, all.len() - to));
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

fn row(state: &State, tunnel: &Tunnel, width: usize) -> TunnelRow {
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
    let (number, left_out) = match &host.scan {
        Scan::Done {
            ports,
            ports_left_out,
            ..
        } if is_connected => (Some(ports.len()), *ports_left_out as usize),
        _ => (None, 0),
    };
    let number = number.map_or_else(String::new, |number| format!(" {}", number + left_out));
    let mut pane = Ports {
        focused,
        tab: format!("[ 1 Server ports{number} ]"),
        filter: FilterLine::of(&app.port_filter),
        rows: vec![],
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
    let rows = lists::ports(&host.scan, &app.port_filter.text);
    let message = message
        .or_else(|| (rows.is_empty()).then(|| words::no_port_matches(&app.port_filter.text)));
    if let Some(message) = message {
        pane.message = Some(Block::new(&message, width, room));
        return pane;
    }

    let ids: Vec<_> = rows.iter().map(|(id, _)| id.clone()).collect();
    let selected = app.ports.index(&ids).filter(|_| focused);
    first.ports = window(first.ports, selected, rows.len(), room);
    let end = (first.ports + room).min(rows.len());
    pane.range = Some(words::range(first.ports + 1, end, rows.len(), left_out));
    if let Some(selected) = selected {
        let port = rows[selected].1;
        let has_tunnel = !lists::forwards_of(state, host, port).is_empty();
        pane.footer = words::port(port, lists::reached_instead(&host.scan, port), has_tunnel);
    }
    pane.rows = (rows[first.ports..end].iter().enumerate())
        .map(|(number, (_, port))| {
            let (address, more_addresses) = words::addresses(port);
            PortRow {
                current: selected == Some(first.ports + number),
                port: port.port.to_string(),
                program: words::program(port.program.as_ref()).to_string(),
                address,
                more_addresses,
                tunnel: (lists::forwards_of(state, host, port).first())
                    .map(|tunnel| words::port_tunnel(tunnel)),
            }
        })
        .collect();
    pane
}
