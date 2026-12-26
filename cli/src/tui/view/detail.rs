//! The host that is open: its tunnels, and the ports of the server.

use super::{Block, FilterLine, First, Layout, banner, out_of_sight, shortened, window};
use crate::proto::state::{Connection, Host, Refusal, Scan, Tunnel, TunnelStatus};
use crate::proto::{ClientId, State};
use crate::tui::app::{App, Pane, Tab};
use crate::tui::lists;
use crate::tui::text::{self, wrap};
use crate::tui::words::{self, Message, Status};

#[derive(Debug, Clone, PartialEq)]
pub struct DetailPane {
    pub x: usize,
    pub width: usize,
    pub height: usize,
    pub focused: bool,
    /// Without the columns that another line repeats.
    pub is_tiny: bool,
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
    Lists {
        tunnels: Tunnels,
        /// Missing when the tunnels have the keys and need the room.
        ports: Option<Ports>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tunnels {
    pub title: String,
    /// Only the title, in one line: the ports have the keys and need the room.
    pub is_short: bool,
    pub rows: Vec<TunnelRow>,
    /// In place of rows.
    pub empty: Option<&'static str>,
    /// How many are out of sight. Never leaves out one that is open to anyone.
    pub more: Vec<Status>,
    /// About the selected one, when the ports have no room to say it below them.
    pub footer: String,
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
    /// The ports get so many rows before the tunnels do.
    const PORTS: usize = 4;
    let state = app.state.as_ref()?;
    let host = app.opened_host()?;
    let client: Option<&ClientId> = app.client_id.as_ref();
    let focused = app.pane != Pane::Hosts;
    let only_message = is_only_message(state, host);
    let sign = match x {
        // The list of hosts is where esc goes, when it is not beside it.
        0 => "< ",
        _ if focused && only_message => "* ",
        _ => "",
    };
    let is_tiny = Layout::of(width).is_tiny();
    let mut texts = words::reconnecting(state);
    texts.extend(words::same_name(host));
    let filter = match app.tab {
        Tab::Server => &app.port_filter,
        Tab::ThisMachine => &app.local_filter,
    };
    // The frame and the login.
    let mut room = height.saturating_sub(3);
    // Two rules, the tabs, the last line, and some rows. A banner has its own rule.
    let for_banner = room.saturating_sub(4 + usize::from(filter.is_on()) + 3 + 1);
    if for_banner == 0 {
        texts.clear();
    }
    let mut pane = DetailPane {
        x,
        width,
        height,
        focused,
        is_tiny,
        title: format!("{sign}{}", host.name.as_str()),
        login: words::login(host),
        status: words::host_long(host, client, is_tiny),
        banner: banner(&texts, width.saturating_sub(6), for_banner.min(4)),
        body: DetailBody::Message(Block::new(&Message::default(), width, 0)),
    };
    if !pane.banner.is_empty() {
        room = room.saturating_sub(pane.banner.len() + 1);
    }
    let message = message(app, host);
    if only_message {
        let block = Block::new(&message.unwrap_or_default(), width, room.saturating_sub(1));
        pane.body = DetailBody::Message(block);
        return Some(pane);
    }

    let has_ports = message.is_none();
    if app.pane == Pane::Tunnels {
        // Three rules, the heading, the tabs, and the last line.
        let least = 6 + usize::from(filter.is_on());
        let room_for_all = room.saturating_sub(least);
        // Three for the tunnels, and what the ports take below.
        let for_ports = if has_ports { 1 } else { PORTS };
        if room_for_all < 3 + for_ports {
            // Only one rule and the heading.
            let room = room.saturating_sub(2);
            let mut tunnels = tunnels(app, state, host, width, room, has_ports, first);
            tunnels.footer = selected_flags(app, state, host, width);
            pane.body = DetailBody::Lists {
                tunnels,
                ports: None,
            };
            return Some(pane);
        }
    }
    let title = format!("Tunnels {}", lists::tunnels(state, &host.id).len());
    let room = room.saturating_sub(4 + usize::from(filter.is_on()));
    // A rule and the heading more than in one line.
    let for_both = room.saturating_sub(2);
    let least = if message.is_some() { PORTS } else { 1 };
    let mut tunnels = tunnels(
        app,
        state,
        host,
        width,
        for_both.saturating_sub(least),
        has_ports,
        first,
    );
    let used: usize = tunnels.rows.iter().map(|row| 1 + row.notice.len()).sum();
    let mut for_ports = for_both.saturating_sub(used);
    if app.pane != Pane::Tunnels && for_ports < PORTS {
        let all = lists::tunnels(state, &host.id);
        let open = all.iter().filter(|it| lists::maybe_anyone(it)).count();
        let more = out_of_sight(open, [vec![], vec![]], width);
        let with_key = format!("{title}, press t");
        let used: usize = more.iter().map(|part| text::width(&part.text) + 3).sum();
        let has_room = !all.is_empty() && text::width(&with_key) + used + 6 <= width;
        tunnels = Tunnels {
            title: if has_room { with_key } else { title },
            is_short: true,
            rows: vec![],
            empty: None,
            more,
            footer: String::new(),
        };
        for_ports = room;
    }
    let ports = ports(app, state, host, message, width, for_ports, first);
    pane.body = DetailBody::Lists {
        tunnels,
        ports: Some(ports),
    };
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
    let is_tiny = Layout::of(width).is_tiny();
    let focused = app.pane == Pane::Tunnels;
    let all = lists::tunnels(state, &host.id);
    let selected = app.tunnels.selected.as_ref().filter(|_| focused);
    let mut rows: Vec<_> = (all.iter())
        .map(|tunnel| {
            let mut row = row(state, tunnel, width);
            row.current = selected == Some(&tunnel.id);
            if is_tiny {
                row.status = words::tunnel_state(tunnel);
                // The state says that there is something to read, and the keys get to it.
                if !row.current {
                    row.notice.clear();
                }
            }
            row.notice = shortened(row.notice, room.saturating_sub(1), width.saturating_sub(8));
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
    let hidden = words::hidden_tunnels(from + all.len() - to);
    let short = words::hidden_in_all(from + all.len() - to);
    let title = format!("{}Tunnels {}", if focused { "* " } else { "" }, all.len());
    let cells = width.saturating_sub(text::width(&title) + 6);
    let ways = [hidden.into_iter().collect(), short];
    let more = out_of_sight(open, ways, cells);
    let rows = rows.drain(from..to).collect();
    Tunnels {
        title,
        is_short: false,
        rows,
        empty: match (all.is_empty(), has_ports) {
            (false, _) => None,
            (true, true) if is_tiny => Some("None yet. Press enter on a port."),
            (true, true) => Some("None yet. Pick a port and press enter."),
            (true, false) => Some("None yet."),
        },
        more,
        footer: String::new(),
    }
}

/// "postgres, saved, reconnects". The program gives way, not what follows it.
fn selected_flags(app: &App, state: &State, host: &Host, width: usize) -> String {
    let tunnels = lists::tunnels(state, &host.id);
    let selected = app.tunnels.selected.as_ref();
    let tunnel = tunnels.iter().find(|tunnel| Some(&tunnel.id) == selected);
    let flags = tunnel.map_or_else(String::new, |tunnel| words::tunnel_flags(tunnel));
    text::cut_middle(&flags, width.saturating_sub(6))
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
        notice.extend(shortened(quote, 3, width.saturating_sub(8)));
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
        tabs: tabs(state, host, is_connected, is_server, width),
        filter: FilterLine::of(filter),
        rows: vec![],
        system: None,
        message: None,
        range: None,
        footer: String::new(),
    };
    if app.pane == Pane::Tunnels {
        pane.footer = selected_flags(app, state, host, width);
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
    let cells = width.saturating_sub(6);
    pane.range =
        (end > first).then(|| words::range(first + 1, end, rows.len(), left_out, may_miss, cells));
    let is_tiny = Layout::of(width).is_tiny();
    let tunnel_of = |port| match is_server {
        true => (lists::forwards_of(state, host, port).first()).map(|it| words::port_tunnel(it)),
        false => (lists::exposes_of(state, host, port).first()).map(|it| match is_tiny {
            true => words::tunnels::exposed_short(it),
            false => words::tunnels::exposed(it),
        }),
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
fn tabs(
    state: &State,
    host: &Host,
    is_connected: bool,
    is_server: bool,
    width: usize,
) -> [(String, bool); 2] {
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
    if Layout::of(width).is_tiny() {
        // Inside the frame, with its sign.
        let cells = width.saturating_sub(3);
        let both = [format!("1 Server{server}"), format!("2 This machine{this}")];
        let fits = both.iter().map(|it| text::width(it) + 4).sum::<usize>() <= cells;
        let [server, this] = match (fits, is_server) {
            (true, _) => both,
            (false, true) => [both[0].clone(), "2 This machine".into()],
            (false, false) => ["1 Server".into(), both[1].clone()],
        };
        return [tab(server, is_server), tab(this, !is_server)];
    }
    [
        tab(format!("1 Server ports{server}"), is_server),
        tab(format!("2 This machine{this}"), !is_server),
    ]
}
