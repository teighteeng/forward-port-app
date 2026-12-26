//! The keys that work now. The line at the bottom and the keyboard both use this list, so a key
//! that is shown works, and does what the user saw.

use crossterm::event::KeyCode;

use super::detail;
use crate::proto::action::OpenTo;
use crate::proto::state::{
    ClosedReason, Connection, Host, HostSource, Refusal, Scan, Tunnel, TunnelStatus, Warning,
};
use crate::proto::{Action, State};
use crate::tui::app::{App, Command, Dialog, Pane, Tab};
use crate::tui::form::Goal;
use crate::tui::lists;
use crate::tui::login::LoginForm;
use crate::tui::settings::{Row, SettingsForm, show_again};
use crate::tui::subject::{Anyone, Subject};
use crate::tui::text::width;
use crate::tui::words::{self, Down, ask};

#[derive(Debug, Clone, PartialEq)]
pub struct Hint {
    pub key: &'static str,
    pub label: &'static str,
    pub commands: Vec<(KeyCode, Command)>,
}

#[derive(Default)]
pub(super) struct KeySet {
    pub hints: Vec<Hint>,
    pub more: Vec<(KeyCode, Command)>,
    pub typing: bool,
}

fn hint(key: &'static str, label: &'static str, command: Command) -> Hint {
    let code = match key {
        "enter" => KeyCode::Enter,
        "esc" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        _ => KeyCode::Char(key.chars().next().expect("a key has a name")),
    };
    Hint {
        key,
        label,
        commands: vec![(code, command)],
    }
}

fn move_keys() -> Hint {
    Hint {
        key: "up/down",
        label: "move",
        commands: vec![
            (KeyCode::Up, Command::Move(-1)),
            (KeyCode::Down, Command::Move(1)),
        ],
    }
}

pub(super) fn quit() -> Hint {
    hint("q", "quit, tunnels stay", Command::Quit)
}

pub(super) fn of(app: &App) -> KeySet {
    let mut set = KeySet::default();
    if app.interrupted {
        set.hints.push(hint("enter", "continue", Command::Continue));
        set.more.push((KeyCode::Esc, Command::Continue));
        return set;
    }
    let Some(state) = &app.state else {
        let label = match app.down {
            Down::Ended => "start again",
            _ => "try again",
        };
        if app.down.is_final() {
            set.hints.push(hint("r", label, Command::TryAgain));
        }
        set.hints.push(hint("q", "quit", Command::Quit));
        return set;
    };
    if let Some(open) = &app.dialog {
        dialog(open, state, &mut set);
        return set;
    }
    if app.shown_filter().typing {
        set.typing = true;
        set.hints = vec![
            move_keys(),
            hint("enter", "keep filter", Command::KeepFilter),
            hint("esc", "clear filter", Command::ClearFilter),
        ];
        return set;
    }

    let stop_all = hint("Q", "stop all and quit", Command::AskToStopAll);
    match app.pane {
        Pane::Hosts => hosts(app, state, &mut set),
        Pane::Tunnels => tunnels(app, state, &mut set),
        Pane::Ports => {
            if let Some(host) = app.opened_host() {
                ports(app, state, host, &mut set);
            }
        }
        Pane::All => all(app, state, &stop_all, &mut set),
    }
    let can_filter = set.hints.iter().position(|hint| hint.key == "/");
    if app.shown_filter().is_on() && app.pane != Pane::Tunnels {
        let clear = hint("esc", "clear filter", Command::ClearFilter);
        let place = can_filter.map_or(0, |place| place + 1);
        set.hints.insert(place, clear);
    }
    if app.pane != Pane::All {
        around(app, state, &mut set);
        set.more.extend(stop_all.commands);
    }
    let has_none = app.pane == Pane::All && state.tunnels.is_empty();
    set.hints.push(match has_none {
        true => hint("q", "quit", Command::Quit),
        false => quit(),
    });

    if set.hints.iter().any(|hint| hint.key == "up/down") {
        set.more.extend([
            (KeyCode::PageUp, Command::Move(-10)),
            (KeyCode::PageDown, Command::Move(10)),
            (KeyCode::Home, Command::Move(isize::MIN)),
            (KeyCode::End, Command::Move(isize::MAX)),
        ]);
    }
    set
}

/// The keys to other lists.
fn around(app: &App, state: &State, set: &mut KeySet) {
    // The list of hosts names it.
    let settings = Command::Settings(Row::ScanTime);
    set.more.push((KeyCode::Char(','), settings));
    if let Some(host) = app.opened_host() {
        set.hints
            .push(hint("tab", "next pane", Command::NextPane(1)));
        set.more.push((KeyCode::BackTab, Command::NextPane(-1)));
        if !detail::is_only_message(state, host) {
            let lists = Hint {
                key: "1 2",
                label: "port lists",
                commands: vec![
                    (KeyCode::Char('1'), Command::ShowPorts(Tab::Server)),
                    (KeyCode::Char('2'), Command::ShowPorts(Tab::ThisMachine)),
                ],
            };
            match names_port_lists(app, state, host) {
                true => set.hints.push(lists),
                false => set.more.extend(lists.commands),
            }
        }
    }
    let all = hint("t", "all tunnels", Command::ShowAll);
    match app.pane == Pane::Hosts && lists::hosts(state, &app.host_filter.text).is_empty() {
        true => set.more.extend(all.commands),
        false => set.hints.push(all),
    }
}

/// The tabs of the lists say it too, so the hint is only there where it helps.
fn names_port_lists(app: &App, state: &State, host: &Host) -> bool {
    match app.pane {
        Pane::Hosts | Pane::All => false,
        Pane::Tunnels => selected_tunnel(app, state).is_some_and(|tunnel| {
            !matches!(
                tunnel.status,
                TunnelStatus::Closed { .. } | TunnelStatus::Refused { .. }
            )
        }),
        Pane::Ports => {
            let filter = &app.shown_filter().text;
            let scan = match app.tab {
                Tab::Server => &host.scan,
                Tab::ThisMachine => &state.local_scan,
            };
            let is_connected = matches!(host.connection, Connection::Connected { .. });
            let has_no_match = !filter.is_empty() && lists::ports(scan, filter).is_empty();
            is_connected && !has_no_match
        }
    }
}

/// Every dialog has these too. The hint is only there when the text does not fit.
pub(super) fn scroll() -> Hint {
    Hint {
        key: "pgup/pgdn",
        label: "scroll",
        commands: vec![
            (KeyCode::PageUp, Command::Page(-1)),
            (KeyCode::PageDown, Command::Page(1)),
        ],
    }
}

fn dialog(dialog: &Dialog, state: &State, set: &mut KeySet) {
    let cancel = || hint("esc", "cancel", Command::Cancel);
    let close = || hint("esc", "close", Command::Cancel);
    let has_fields = match dialog {
        Dialog::Port(form) => form.program.is_some(),
        Dialog::AddHost(form) => !form.is_sent,
        _ => false,
    };
    let is_list = match dialog {
        Dialog::Settings(form) => form.time.is_none(),
        Dialog::HiddenHosts(_) | Dialog::PickHost(_) => true,
        _ => false,
    };
    set.typing = dialog.is_typing();
    set.more.extend(scroll().commands);
    if is_list {
        set.hints.push(move_keys());
        set.more.extend([
            (KeyCode::Home, Command::Move(isize::MIN)),
            (KeyCode::End, Command::Move(isize::MAX)),
        ]);
    } else if has_fields {
        let next = Command::NextField(1);
        set.hints.push(hint("tab", "next field", next));
        set.more.extend([
            (KeyCode::BackTab, Command::NextField(-1)),
            (KeyCode::Up, Command::NextField(-1)),
            (KeyCode::Down, Command::NextField(1)),
        ]);
    } else {
        set.more.extend([
            (KeyCode::Up, Command::Scroll(-1)),
            (KeyCode::Down, Command::Scroll(1)),
        ]);
    }
    // For a question whose usual answer is no.
    let asks = |set: &mut KeySet, label, command| {
        set.hints.push(hint("enter", "cancel", Command::Cancel));
        set.hints.push(hint("y", label, command));
        set.more.push((KeyCode::Esc, Command::Cancel));
    };
    match dialog {
        Dialog::Port(form) => {
            let label = match form.goal {
                Goal::Forward(_) => "forward",
                Goal::Expose(_) => "expose",
                Goal::Change(_) => "start",
            };
            set.hints.push(hint("enter", label, Command::Submit));
            set.hints.push(cancel());
        }
        Dialog::Disconnect(id) => {
            let host_id = id.clone();
            let disconnect = Command::Agree(Action::Disconnect { host_id });
            asks(set, "disconnect", disconnect);
        }
        Dialog::RemoveHost(id) => {
            let host_id = id.clone();
            asks(
                set,
                "remove",
                Command::Agree(Action::RemoveHost { host_id }),
            );
        }
        Dialog::Anyone(question) => {
            let label = match question.reason {
                Some(ClosedReason::CannotTell { .. }) => "open anyway",
                _ => "open to anyone",
            };
            let yes = Command::Yes(Box::new(Command::Agree(question.yes())));
            asks(set, label, yes);
            if let Some(server_only) = question.server_only() {
                let server_only = hint("s", "server only", Command::Agree(server_only));
                set.hints.insert(1, server_only);
            }
        }
        Dialog::Forget(tunnel) => asks(set, "forget", Command::Agree(tunnel.forget())),
        Dialog::KeyChanged { .. } => {
            let copy = hint("c", "copy command", Command::CopyRemoveCommand);
            set.hints.extend([copy, close()]);
        }
        Dialog::AddHost(form) if form.is_sent => set.hints.push(close()),
        Dialog::AddHost(_) => {
            set.hints.push(hint("enter", "add host", Command::Submit));
            set.hints.push(cancel());
        }
        Dialog::Login(form) if form.is_sent => set.hints.push(close()),
        Dialog::Login(form) => set.hints.extend([login(form), cancel()]),
        Dialog::Settings(form) => settings(form, state, &mut set.hints),
        Dialog::HiddenHosts(cursor) => {
            if let Some(id) = &cursor.selected {
                let show = Command::Send(show_again(id.clone()));
                set.hints.push(hint("enter", "show again", show));
            }
            let back = Command::Settings(Row::HiddenHosts);
            set.hints.push(hint("esc", "back", back));
        }
        Dialog::PickHost(cursor) => {
            if let Some(scope) = &cursor.selected {
                let show = Command::ShowTunnelsOf(scope.clone());
                set.hints.push(hint("enter", "show", show));
            }
            set.hints.push(cancel());
        }
        Dialog::StopAll { is_sent: true } => set.hints.push(close()),
        Dialog::StopAll { is_sent: false } => {
            set.hints.extend([
                hint("y", "stop all and quit", Command::StopAll),
                quit(),
                cancel(),
            ]);
            set.more.push((KeyCode::Enter, Command::Cancel));
        }
    }
}

fn settings(form: &SettingsForm, state: &State, hints: &mut Vec<Hint>) {
    if form.is_typing() {
        hints.push(hint("enter", "save", Command::Submit));
        return hints.push(hint("esc", "cancel", Command::Cancel));
    }
    let change = match form.on {
        // The new time is on its way.
        _ if form.time.is_some() => None,
        Row::ScanTime => Some(Command::ChangeTime),
        Row::Reconnect => Some(Command::Send(Action::ChangeSettings {
            scan_every_seconds: None,
            auto_reconnect: Some(!state.settings.auto_reconnect),
        })),
        Row::HiddenHosts => (lists::hidden(state).next().is_some()).then_some(Command::HiddenHosts),
    };
    hints.extend(change.map(|change| hint("enter", "change", change)));
    hints.push(hint("esc", "close", Command::Cancel));
}

fn login(form: &LoginForm) -> Hint {
    match ask::question(&form.prompt, "") {
        // Never enter: a key that is not trusted must not be one press away.
        None => {
            let trust = Command::Yes(Box::new(Command::Trust));
            hint("y", "trust and connect", trust)
        }
        Some(ask) => hint("enter", ask.send, Command::Submit),
    }
}

fn hosts(app: &App, state: &State, set: &mut KeySet) {
    let hints = &mut set.hints;
    let groups = lists::hosts(state, &app.host_filter.text);
    let add = hint("a", "add host", Command::AddHost);
    let settings = hint(",", "settings", Command::Settings(Row::ScanTime));
    if groups.is_empty() {
        if !app.host_filter.is_on() {
            hints.extend([add, settings]);
        }
        return;
    }
    hints.push(move_keys());
    let selected = app.hosts.selected.as_ref();
    let selected = selected.and_then(|id| lists::host(state, id));
    if let Some(host) = selected {
        let id = host.id.clone();
        hints.push(hint("enter", "open", Command::OpenHost(id)));
    }
    let is_blocked = |it: &Warning| matches!(it, Warning::LocalNetwork { .. });
    if app.opened.is_none() && state.warnings.iter().any(is_blocked) {
        let open = Command::OpenNetworkSettings;
        hints.push(hint("o", "open System Settings", open));
    }
    hints.push(hint("/", "filter", Command::StartFilter));
    hints.push(add);
    if let Some(host) = selected {
        if lists::can_disconnect(host, app.client_id.as_ref()) {
            let disconnect = Command::Disconnect(host.id.clone());
            hints.push(hint("d", "disconnect", disconnect));
        }
        if host.source == HostSource::Added {
            let remove = Command::RemoveHost(host.id.clone());
            hints.push(hint("x", "remove host", remove));
        }
        hints.push(hide(host));
    }
    hints.push(settings);
}

fn hide(host: &Host) -> Hint {
    let host_id = host.id.clone();
    match host.hidden {
        // It shows only because of its tunnels.
        true => hint("h", "show host", Command::Send(show_again(host_id))),
        false => {
            let hidden = true;
            let hide = Action::HideHost { host_id, hidden };
            hint("h", "hide host", Command::Send(hide))
        }
    }
}

fn selected_tunnel<'a>(app: &App, state: &'a State) -> Option<&'a Tunnel> {
    let selected = match app.pane {
        Pane::All => app.all.selected.as_ref(),
        _ => app.tunnels.selected.as_ref(),
    };
    (state.tunnels.iter()).find(|tunnel| Some(&tunnel.id) == selected)
}

fn tunnels(app: &App, state: &State, set: &mut KeySet) {
    set.hints.push(move_keys());
    if let Some(tunnel) = selected_tunnel(app, state) {
        tunnel_keys(app, state, tunnel, set);
    }
}

fn all(app: &App, state: &State, stop_all: &Hint, set: &mut KeySet) {
    let leave = hint("esc", "hosts", Command::LeaveAll);
    let pick = hint("f", "pick host", Command::PickHost);
    let sections = lists::all_tunnels(state, &app.all_filter.text, app.scope.as_ref());
    if sections.is_empty() {
        // Without tunnels only the way back is of use.
        if !state.tunnels.is_empty() {
            set.hints.push(pick);
        }
        if !app.all_filter.is_on() {
            set.hints.push(leave);
        }
        return set.more.extend(stop_all.commands.clone());
    }
    tunnels(app, state, set);
    let filter = hint("/", "filter", Command::StartFilter);
    set.hints.extend([pick, filter]);
    // The filter goes first.
    if !app.all_filter.is_on() {
        set.hints.push(leave);
    }
    set.hints.push(stop_all.clone());
}

/// What can be done with this tunnel, in a list of tunnels or at the port it leads to.
fn tunnel_keys(app: &App, state: &State, tunnel: &Tunnel, set: &mut KeySet) {
    let KeySet { hints, more, .. } = set;
    let subject = || Box::new(Subject::of(tunnel));
    let start = Command::Send(Action::Start {
        tunnel_id: tunnel.id.clone(),
    });
    let is_forward = lists::who(tunnel).is_none();
    let other_port = || {
        let label = match is_forward {
            true => "pick local port",
            false => "pick server port",
        };
        hint("p", label, Command::ChangePort(subject()))
    };
    let change = |saved, auto_reconnect| {
        Command::Send(Action::ChangeTunnel {
            tunnel_id: tunnel.id.clone(),
            saved,
            auto_reconnect,
            start_at_login: None,
        })
    };
    let save = match tunnel.saved {
        true => hint("s", "unsave", change(Some(false), None)),
        false => hint("s", "save", change(Some(true), None)),
    };
    let reconnect = Some(!tunnel.auto_reconnect);
    let reconnect = hint("a", "auto reconnect", change(None, reconnect));

    // It was agreed to when the tunnel was made. Enter does not ask again, so its key says it.
    let opens_to_anyone = lists::asks_for_anyone(tunnel);
    let start_label = match opens_to_anyone {
        true => "start, open to anyone",
        false => "start",
    };
    match &tunnel.status {
        TunnelStatus::Opening | TunnelStatus::Checking => return hints.push(stop(tunnel)),
        TunnelStatus::Open | TunnelStatus::Reconnecting => hints.extend([stop(tunnel), save]),
        TunnelStatus::Closed { .. } => {
            let question = Box::new(Anyone::closed(state, tunnel));
            let ask = Command::AskToOpen(question);
            hints.push(hint("e", "open to anyone", ask));
            hints.extend([stop(tunnel), save]);
        }
        TunnelStatus::Refused { reason, .. } => {
            let label = match opens_to_anyone {
                true => "retry, open to anyone",
                false => "retry",
            };
            hints.push(hint("enter", label, start));
            let has_other_port = matches!(
                reason,
                Refusal::LocalPortTaken { .. }
                    | Refusal::LocalPortNeedsAdmin { .. }
                    | Refusal::ServerPortTaken { .. }
                    | Refusal::ServerPortNeedsRoot
            );
            if has_other_port {
                hints.push(other_port());
            }
            hints.push(stop(tunnel));
            if tunnel.saved {
                hints.push(save);
            }
        }
        TunnelStatus::Stopped => {
            hints.push(hint("enter", start_label, start));
            hints.extend([other_port(), stop(tunnel), save]);
        }
        TunnelStatus::NotRunning => {
            hints.push(hint("enter", start_label, start));
            hints.push(other_port());
            // Only its port can still be open.
            if lists::is_active(tunnel) {
                hints.push(stop(tunnel));
            }
            hints.push(hint("s", "forget", Command::Forget(subject())));
        }
    }
    if tunnel.status == TunnelStatus::Open {
        let (port, place) = match is_forward {
            true => (tunnel.local_port, None),
            false => (tunnel.server_port, Some(tunnel.host_id.clone())),
        };
        let copy = Command::Copy(format!("localhost:{port}"), place);
        hints.push(hint("c", "copy address", copy));
        if is_forward {
            let open = Command::OpenInBrowser(words::tunnels::url(tunnel));
            hints.push(hint("o", "open in browser", open));
        }
    }
    // Only a saved one keeps it.
    if tunnel.saved && app.pane != Pane::Ports {
        let is_closed = matches!(tunnel.status, TunnelStatus::Closed { .. });
        match is_closed && app.pane == Pane::Tunnels {
            // As designed: there it is one key too many.
            true => more.extend(reconnect.commands),
            false => hints.push(reconnect),
        }
    }
}

fn stop(tunnel: &Tunnel) -> Hint {
    let tunnel_id = tunnel.id.clone();
    hint(
        "x",
        words::stop(tunnel),
        Command::Send(Action::Stop { tunnel_id }),
    )
}

/// Of the host that is open, or of what is in place of its ports.
fn ports(app: &App, state: &State, host: &Host, set: &mut KeySet) {
    let id = || host.id.clone();
    let hints = &mut set.hints;
    let connect = Command::Send(Action::Connect { host_id: id() });
    match &host.connection {
        Connection::Connected { .. } => {}
        Connection::NotConnected => return hints.push(hint("enter", "connect", connect)),
        Connection::NeedsLogin => return hints.push(hint("enter", "log in", connect)),
        Connection::Dropped => return hints.push(hint("enter", "reconnect", connect)),
        Connection::Failed { .. } => {
            hints.push(hint("r", "try again", connect));
            return hints.push(hide(host));
        }
        Connection::HostKeyChanged { .. } => {
            let show = Command::ShowKeyChange(id());
            hints.push(hint("enter", "see what changed", show));
            return hints.push(hint("r", "try again", connect));
        }
        Connection::Connecting | Connection::LoggingIn { .. } => {
            if lists::can_disconnect(host, app.client_id.as_ref()) {
                let cancel = Command::Disconnect(id());
                hints.push(hint("x", "cancel", cancel));
            }
            return;
        }
        Connection::Reconnecting { .. } => return,
    }
    if host.scan == Scan::NoShell {
        return hints.push(hide(host));
    }
    let is_server = app.tab == Tab::Server;
    let scan = match app.tab {
        Tab::Server => &host.scan,
        Tab::ThisMachine => &state.local_scan,
    };
    let rescan = Command::Send(Action::Scan {
        host_id: is_server.then(id),
    });
    let rescan = hint("r", "rescan", rescan);
    let by_number = Command::ByNumber(id(), app.tab);
    let by_number_label = match app.tab {
        Tab::Server => "forward a port by number",
        Tab::ThisMachine => "expose a port by number",
    };
    let system = lists::system_ports(scan);
    if !is_server && system > 0 {
        let toggle = Command::ToggleSystem;
        set.more.push((KeyCode::Char('v'), toggle));
    }
    let may_miss = match scan {
        Scan::Done {
            ports,
            may_miss_ports,
            ..
        } => {
            if ports.is_empty() {
                if *may_miss_ports {
                    hints.push(hint("p", by_number_label, by_number));
                }
                return hints.push(rescan);
            }
            *may_miss_ports
        }
        Scan::NoTool | Scan::NoShell | Scan::Failed { .. } => {
            hints.push(hint("p", by_number_label, by_number));
            if *scan != Scan::NoTool {
                hints.push(rescan);
            }
            if is_server && *scan == Scan::NoTool {
                hints.push(hide(host));
            }
            return;
        }
        Scan::NotScanned | Scan::Scanning => return,
    };
    let filter = &app.shown_filter().text;
    let rows = match app.tab {
        Tab::Server => lists::ports(scan, filter),
        Tab::ThisMachine => lists::local_ports(scan, filter, app.shows_system),
    };
    let number = may_miss.then(|| hint("n", "port by number", by_number));
    if rows.is_empty() {
        hints.extend(number);
        return hints.push(rescan);
    }
    hints.push(move_keys());
    let cursor = match app.tab {
        Tab::Server => &app.ports,
        Tab::ThisMachine => &app.local_ports,
    };
    let selected = cursor.selected.as_ref();
    if let Some((port_id, port)) = rows.iter().find(|(id, _)| Some(id) == selected) {
        let tunnels = match app.tab {
            Tab::Server => lists::forwards_of(state, host, port),
            Tab::ThisMachine => lists::exposes_of(state, host, port),
        };
        let number = port.port;
        let pick = Command::PickPort(id(), app.tab, port_id.clone());
        match (tunnels.first(), app.tab) {
            (Some(tunnel), _) => tunnel_keys(app, state, tunnel, set),
            (None, _) if port.not_reached => {}
            (None, Tab::Server) => {
                let forward = Command::Send(Action::Forward {
                    host_id: id(),
                    server_port: number,
                    local_port: number,
                });
                hints.push(hint("enter", "forward", forward));
                hints.push(hint("p", "pick local port", pick));
            }
            (None, Tab::ThisMachine) => {
                let expose = Command::Send(Action::Expose {
                    host_id: id(),
                    local_port: number,
                    server_port: number,
                    open_to: OpenTo::ServerOnly,
                    program: None,
                });
                hints.push(hint("enter", "expose, server only", expose));
                let question = Anyone::new(state, id(), (number, number), None);
                let ask = Command::AskToOpen(Box::new(question));
                hints.push(hint("e", "open to anyone", ask));
                hints.push(hint("p", "pick server port", pick));
            }
        }
    }
    let hints = &mut set.hints;
    hints.push(hint("/", "filter", Command::StartFilter));
    hints.extend(number);
    hints.push(rescan);
}

/// As many rows as they need.
pub(super) fn rows(hints: Vec<Hint>, cells: usize) -> Vec<Vec<Hint>> {
    let mut rows = vec![vec![]];
    let mut x = 1;
    for hint in hints {
        let wide = width(hint.key) + 1 + width(hint.label);
        if x > 1 && x + wide > cells.saturating_sub(1) {
            rows.push(vec![]);
            x = 1;
        }
        x += wide + 2;
        rows.last_mut().expect("there is always one").push(hint);
    }
    rows
}
