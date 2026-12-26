//! The keys that work now. The line at the bottom and the keyboard both use this list, so a key
//! that is shown works, and does what the user saw.

use crossterm::event::KeyCode;

use super::detail;
use crate::proto::state::{Connection, Host, HostSource, Scan, Tunnel, TunnelStatus};
use crate::proto::{Action, State};
use crate::tui::app::{App, Command, Dialog, Pane};
use crate::tui::lists;
use crate::tui::login::LoginForm;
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
        dialog(open, &mut set);
        return set;
    }
    let filter = match app.pane {
        Pane::Hosts => &app.host_filter,
        Pane::Tunnels | Pane::Ports => &app.port_filter,
    };
    if filter.typing {
        set.typing = true;
        set.hints = vec![
            move_keys(),
            hint("enter", "keep filter", Command::KeepFilter),
            hint("esc", "clear filter", Command::ClearFilter),
        ];
        return set;
    }

    let is_filtered = filter.is_on();
    let clear = hint("esc", "clear filter", Command::ClearFilter);
    match app.pane {
        Pane::Hosts => hosts(app, state, &mut set.hints),
        Pane::Tunnels => tunnels(app, state, &mut set.hints),
        Pane::Ports => {
            if let Some(host) = app.opened_host() {
                ports(app, state, host, &mut set.hints);
            }
        }
    }
    let can_filter = set.hints.iter().position(|hint| hint.key == "/");
    if is_filtered && app.pane != Pane::Tunnels {
        set.hints
            .insert(can_filter.map_or(0, |place| place + 1), clear);
    }
    if app.opened.is_some() {
        set.hints
            .push(hint("tab", "next pane", Command::NextPane(1)));
        set.more.push((KeyCode::BackTab, Command::NextPane(-1)));
    }
    set.hints.push(quit());

    if set.hints.iter().any(|hint| hint.key == "up/down") {
        set.more.extend([
            (KeyCode::PageUp, Command::Move(-10)),
            (KeyCode::PageDown, Command::Move(10)),
            (KeyCode::Home, Command::Move(isize::MIN)),
            (KeyCode::End, Command::Move(isize::MAX)),
        ]);
    }
    // The tab of the list says so.
    if app
        .opened_host()
        .is_some_and(|host| !detail::is_only_message(state, host))
    {
        set.more.push((KeyCode::Char('1'), Command::FocusPorts));
    }
    set
}

/// Every dialog has these too. The hint is only there when the text does not fit.
pub(super) fn scroll() -> Hint {
    Hint {
        key: "pgup/pgdn",
        label: "scroll",
        commands: vec![
            (KeyCode::PageUp, Command::Scroll(-5)),
            (KeyCode::PageDown, Command::Scroll(5)),
        ],
    }
}

fn dialog(dialog: &Dialog, set: &mut KeySet) {
    let cancel = || hint("esc", "cancel", Command::Cancel);
    let close = || hint("esc", "close", Command::Cancel);
    let has_fields = match dialog {
        Dialog::Port(form) => form.server.is_some(),
        Dialog::AddHost(form) => !form.is_sent,
        _ => false,
    };
    set.more.extend(scroll().commands);
    if has_fields {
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
        Dialog::Port(_) => {
            set.typing = true;
            set.hints.push(hint("enter", "forward", Command::Submit));
            set.hints.push(cancel());
        }
        Dialog::Disconnect(id) => {
            asks(set, "disconnect", Command::DisconnectNow(id.clone()));
        }
        Dialog::RemoveHost(id) => asks(set, "remove", Command::RemoveHostNow(id.clone())),
        Dialog::KeyChanged { .. } => {
            let copy = hint("c", "copy command", Command::CopyRemoveCommand);
            set.hints.extend([copy, close()]);
        }
        Dialog::AddHost(form) if form.is_sent => set.hints.push(close()),
        Dialog::AddHost(_) => {
            set.typing = true;
            set.hints.push(hint("enter", "add host", Command::Submit));
            set.hints.push(cancel());
        }
        Dialog::Login(form) if form.is_sent => set.hints.push(close()),
        Dialog::Login(form) => {
            let answer = login(form);
            set.typing = !form.is_new_host_key();
            set.hints.extend([answer, cancel()]);
        }
    }
}

fn login(form: &LoginForm) -> Hint {
    match ask::question(&form.prompt, "") {
        // Never enter: a key that is not trusted must not be one press away.
        None => hint("y", "trust and connect", Command::Trust),
        Some(ask) => hint("enter", ask.send, Command::Submit),
    }
}

fn hosts(app: &App, state: &State, hints: &mut Vec<Hint>) {
    let groups = lists::hosts(state, &app.host_filter.text);
    let add = hint("a", "add host", Command::AddHost);
    if groups.is_empty() {
        if !app.host_filter.is_on() {
            hints.push(add);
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
    hints.push(hint("/", "filter", Command::StartFilter));
    hints.push(add);
    let Some(host) = selected else { return };
    if lists::can_disconnect(host, app.client_id.as_ref()) {
        let disconnect = Command::Disconnect(host.id.clone());
        hints.push(hint("d", "disconnect", disconnect));
    }
    if host.source == HostSource::Added {
        let remove = Command::RemoveHost(host.id.clone());
        hints.push(hint("x", "remove host", remove));
    }
}

fn tunnels(app: &App, state: &State, hints: &mut Vec<Hint>) {
    hints.push(move_keys());
    let selected = app.tunnels.selected.as_ref();
    let tunnel = state
        .tunnels
        .iter()
        .find(|tunnel| Some(&tunnel.id) == selected);
    let Some(tunnel) = tunnel else { return };
    let start = Command::Send(Action::Start {
        tunnel_id: tunnel.id.clone(),
    });
    match tunnel.status {
        TunnelStatus::Refused { .. } => hints.push(hint("enter", "retry", start)),
        TunnelStatus::Stopped => hints.push(hint("enter", "start", start)),
        _ => {}
    }
    hints.push(stop(tunnel));
}

fn stop(tunnel: &Tunnel) -> Hint {
    let tunnel_id = tunnel.id.clone();
    hint(
        "x",
        words::stop(tunnel),
        Command::Send(Action::Stop { tunnel_id }),
    )
}

fn ports(app: &App, state: &State, host: &Host, hints: &mut Vec<Hint>) {
    let id = || host.id.clone();
    let connect = Command::Send(Action::Connect { host_id: id() });
    let rescan = hint(
        "r",
        "rescan",
        Command::Send(Action::Scan {
            host_id: Some(id()),
        }),
    );
    match &host.connection {
        Connection::Connected { .. } => {}
        Connection::NotConnected => return hints.push(hint("enter", "connect", connect)),
        Connection::NeedsLogin => return hints.push(hint("enter", "log in", connect)),
        Connection::Dropped => return hints.push(hint("enter", "reconnect", connect)),
        Connection::Failed { .. } => return hints.push(hint("r", "try again", connect)),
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
    match &host.scan {
        Scan::Done {
            ports,
            may_miss_ports,
            ..
        } if ports.is_empty() => {
            if *may_miss_ports {
                let by_number = Command::ByNumber(id());
                hints.push(hint("p", "forward a port by number", by_number));
            }
            return hints.push(rescan);
        }
        Scan::Done { .. } => {}
        Scan::NoTool | Scan::Failed { .. } => {
            let by_number = Command::ByNumber(id());
            hints.push(hint("p", "forward a port by number", by_number));
            if host.scan != Scan::NoTool {
                hints.push(rescan);
            }
            return;
        }
        Scan::NotScanned | Scan::Scanning | Scan::NoShell => return,
    }
    let rows = lists::ports(&host.scan, &app.port_filter.text);
    if rows.is_empty() {
        return hints.push(rescan);
    }
    hints.push(move_keys());
    let selected = app.ports.selected.as_ref();
    if let Some((port_id, port)) = rows.iter().find(|(id, _)| Some(id) == selected) {
        if let Some(tunnel) = lists::forwards_of(state, host, port).first() {
            hints.push(stop(tunnel));
        } else if !port.not_reached {
            let forward = Command::Send(Action::Forward {
                host_id: id(),
                server_port: port.port,
                local_port: port.port,
            });
            hints.push(hint("enter", "forward", forward));
            let pick = Command::PickPort(id(), port_id.clone());
            hints.push(hint("p", "pick local port", pick));
        }
    }
    hints.push(hint("/", "filter", Command::StartFilter));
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
