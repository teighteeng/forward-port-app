//! The keys that work now. The line at the bottom and the keyboard both use this list, so a key
//! that is shown works, and does what the user saw.

use crossterm::event::KeyCode;

use super::{Layout, detail};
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

/// Everything that a key does now. The help is made from it too.
#[derive(Default)]
pub(super) struct KeySet {
    /// The line at the bottom.
    pub hints: Vec<Hint>,
    /// These work too. Without a label when the line says the same with another key.
    pub more: Vec<Hint>,
    pub typing: bool,
}

/// See [`KeySet::more`].
fn unnamed(code: KeyCode, command: Command) -> Hint {
    Hint {
        key: "",
        label: "",
        commands: vec![(code, command)],
    }
}

fn named(key: &'static str, label: &'static str, commands: Vec<(KeyCode, Command)>) -> Hint {
    Hint {
        key,
        label,
        commands,
    }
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
    let up = (KeyCode::Up, Command::Move(-1));
    let down = (KeyCode::Down, Command::Move(1));
    named("up/down", "move", vec![up, down])
}

/// The rest of the keys that move in a list.
fn far_keys() -> [Hint; 2] {
    let first = (KeyCode::Home, Command::Move(isize::MIN));
    let last = (KeyCode::End, Command::Move(isize::MAX));
    [
        named(
            "pgup/pgdn",
            "move by 10 rows",
            vec![
                (KeyCode::PageUp, Command::Move(-10)),
                (KeyCode::PageDown, Command::Move(10)),
            ],
        ),
        named("home/end", "first and last row", vec![first, last]),
    ]
}

pub(super) fn quit(says_more: bool) -> Hint {
    let label = match says_more {
        true => "quit, tunnels stay",
        false => "quit",
    };
    hint("q", label, Command::Quit)
}

pub(super) fn of(app: &App, layout: Layout) -> KeySet {
    let mut set = KeySet::default();
    if app.interrupted {
        set.hints.push(hint("enter", "continue", Command::Continue));
        set.more.push(unnamed(KeyCode::Esc, Command::Continue));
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
    of_pane(app, state, layout)
}

/// What the keys do while no dialog is open and nobody types. Only the ones of the pane that has
/// them: with one pane at a time, the other one is not on the screen.
pub(super) fn of_pane(app: &App, state: &State, layout: Layout) -> KeySet {
    let mut set = KeySet::default();
    let stop_all = hint("Q", "stop all and quit", Command::AskToStopAll);
    match app.pane {
        Pane::Hosts => hosts(app, state, layout, &mut set),
        Pane::Tunnels => tunnels(app, state, layout, &mut set),
        Pane::Ports => {
            if let Some(host) = app.opened_host() {
                ports(app, state, layout, host, &mut set);
            }
        }
        Pane::All => all(app, state, layout, &stop_all, &mut set),
    }
    let can_filter = set.hints.iter().position(|hint| hint.key == "/");
    let is_filtered = app.shown_filter().is_on() && app.pane != Pane::Tunnels;
    if is_filtered {
        let clear = hint("esc", "clear filter", Command::ClearFilter);
        let place = can_filter.map_or(0, |place| place + 1);
        set.hints.insert(place, clear);
    }
    if app.pane != Pane::All {
        around(app, state, layout, &mut set);
        set.more.push(stop_all);
    }
    set.hints.push(hint("?", "help", Command::Help));
    let is_host = matches!(app.pane, Pane::Tunnels | Pane::Ports);
    // The list of hosts is beside it else. The filter goes first.
    if is_host && layout != Layout::TwoPanes && !is_filtered {
        set.hints.push(hint("esc", "hosts", Command::ShowHosts));
    }
    let has_none = app.pane == Pane::All && state.tunnels.is_empty();
    let has_room = match layout {
        Layout::TwoPanes => true,
        Layout::OnePane => !is_host,
        Layout::Tiny => app.pane == Pane::Hosts,
    };
    set.hints.push(quit(has_room && !has_none));

    if set.hints.iter().any(|hint| hint.key == "up/down") {
        set.more.extend(far_keys());
    }
    set
}

/// The ones that go first when a low terminal has no room for all of them. The others stay:
/// whatever opens or stops something, goes back, and the help, which has all of them.
const LESS_NEEDED: [&str; 14] = [
    "1 2", "tab", "r", "c", "o", "a", "f", "n", "d", "h", ",", "p", "s", "t",
];

/// The lists need the rows more than the keys do. What has no name here is in the help.
pub(super) fn fit(mut set: KeySet, wide: usize, high: usize) -> KeySet {
    let most = match (high, Layout::of(wide)) {
        (20.., _) => return set,
        (_, Layout::TwoPanes) => (high.saturating_sub(8) / 4).max(1),
        _ => (high.saturating_sub(8) / 4).max(2),
    };
    let rows_of = |set: &KeySet| rows(set.hints.clone(), wide).len();
    // Empty the filter first, and then there is another one.
    let is_filtered = set.hints.iter().any(|hint| hint.label == "clear filter");
    let less_needed = LESS_NEEDED.into_iter();
    let less_needed = less_needed.chain(
        is_filtered
            .then_some(["/", "up/down"])
            .into_iter()
            .flatten(),
    );
    if rows_of(&set) > most
        && let Some(last) = set.hints.last_mut()
        && last.commands == quit(true).commands
    {
        *last = quit(false);
    }
    for key in less_needed {
        if rows_of(&set) <= most {
            break;
        }
        let place = set.hints.iter().position(|hint| hint.key == key);
        set.more.extend(place.map(|place| set.hints.remove(place)));
    }
    set
}

/// The keys to other lists.
fn around(app: &App, state: &State, layout: Layout, set: &mut KeySet) {
    // The list of hosts names it.
    if app.pane != Pane::Hosts {
        let settings = Command::Settings(Row::ScanTime);
        set.more.push(hint(",", "settings", settings));
    }
    // With one pane at a time, the list of hosts has nothing beside it.
    let has_host = layout == Layout::TwoPanes || app.pane != Pane::Hosts;
    if let Some(host) = app.opened_host().filter(|_| has_host) {
        let [next, before] = match layout {
            Layout::TwoPanes => [Command::NextPane(1), Command::NextPane(-1)],
            _ => [Command::OtherList, Command::OtherList],
        };
        // Else there is no other list.
        if layout == Layout::TwoPanes || !lists::tunnels(state, &host.id).is_empty() {
            set.hints.push(hint("tab", "next pane", next));
            let before = vec![(KeyCode::BackTab, before)];
            set.more.push(named("shift-tab", "pane before", before));
        }
        if !detail::is_only_message(state, host) {
            let server = (KeyCode::Char('1'), Command::ShowPorts(Tab::Server));
            let this = (KeyCode::Char('2'), Command::ShowPorts(Tab::ThisMachine));
            let lists = named("1 2", "port lists", vec![server, this]);
            // As designed: there it is one key too many.
            let is_left_out =
                layout == Layout::OnePane && app.pane == Pane::Ports && app.tab == Tab::Server;
            match names_port_lists(app, state, host) && !is_left_out {
                true => set.hints.push(lists),
                false => set.more.push(lists),
            }
        }
    }
    let all = hint("t", "all tunnels", Command::ShowAll);
    match app.pane == Pane::Hosts && lists::hosts(state, &app.host_filter.text).is_empty() {
        true => set.more.push(all),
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
    let up = (KeyCode::PageUp, Command::Page(-1));
    let down = (KeyCode::PageDown, Command::Page(1));
    named("pgup/pgdn", "scroll", vec![up, down])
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
    set.more.push(scroll());
    if is_list {
        set.hints.push(move_keys());
        let [_, ends] = far_keys();
        set.more.push(ends);
    } else if has_fields {
        let next = Command::NextField(1);
        set.hints.push(hint("tab", "next field", next));
        set.more.extend([
            unnamed(KeyCode::BackTab, Command::NextField(-1)),
            unnamed(KeyCode::Up, Command::NextField(-1)),
            unnamed(KeyCode::Down, Command::NextField(1)),
        ]);
    } else {
        set.more.extend([
            unnamed(KeyCode::Up, Command::Scroll(-1)),
            unnamed(KeyCode::Down, Command::Scroll(1)),
        ]);
    }
    // For a question whose usual answer is no.
    let asks = |set: &mut KeySet, label, command| {
        set.hints.push(hint("enter", "cancel", Command::Cancel));
        set.hints.push(hint("y", label, command));
        set.more.push(unnamed(KeyCode::Esc, Command::Cancel));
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
        Dialog::Help => {
            set.hints.push(close());
            set.more.push(unnamed(KeyCode::Char('?'), Command::Cancel));
        }
        Dialog::StopAll { is_sent: true } => set.hints.push(close()),
        Dialog::StopAll { is_sent: false } => {
            set.hints.extend([
                hint("y", "stop all and quit", Command::StopAll),
                quit(true),
                cancel(),
            ]);
            set.more.push(unnamed(KeyCode::Enter, Command::Cancel));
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

fn hosts(app: &App, state: &State, layout: Layout, set: &mut KeySet) {
    let KeySet { hints, more, .. } = set;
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
            let disconnect = hint("d", "disconnect", disconnect);
            match layout {
                Layout::TwoPanes => hints.push(disconnect),
                _ => more.push(disconnect),
            }
        }
        if host.source == HostSource::Added {
            let remove = Command::RemoveHost(host.id.clone());
            hints.push(hint("x", "remove host", remove));
        }
        match layout {
            Layout::TwoPanes => hints.push(hide(host)),
            _ => more.push(hide(host)),
        }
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

fn tunnels(app: &App, state: &State, layout: Layout, set: &mut KeySet) {
    set.hints.push(move_keys());
    if let Some(tunnel) = selected_tunnel(app, state) {
        tunnel_keys(app, state, layout, tunnel, set);
    }
}

fn all(app: &App, state: &State, layout: Layout, stop_all: &Hint, set: &mut KeySet) {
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
        return set.more.push(stop_all.clone());
    }
    tunnels(app, state, layout, set);
    let filter = hint("/", "filter", Command::StartFilter);
    match layout.is_tiny() {
        true => set.more.push(pick),
        false => set.hints.push(pick),
    }
    set.hints.push(filter);
    // The filter goes first.
    if !app.all_filter.is_on() {
        set.hints.push(leave);
    }
    match layout.is_tiny() {
        true => set.more.push(stop_all.clone()),
        false => set.hints.push(stop_all.clone()),
    }
}

/// What can be done with this tunnel, in a list of tunnels or at the port it leads to.
fn tunnel_keys(app: &App, state: &State, layout: Layout, tunnel: &Tunnel, set: &mut KeySet) {
    let KeySet { hints, more, .. } = set;
    let subject = || Box::new(Subject::of(tunnel));
    let start = Command::Send(Action::Start {
        tunnel_id: tunnel.id.clone(),
    });
    let is_forward = lists::who(tunnel).is_none();
    let other_port = || {
        let label = match is_forward {
            _ if layout.is_tiny() => "pick port",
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
    let opens_to_anyone = tunnel.asks_for_anyone();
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
        let named = if layout.is_tiny() {
            &mut *more
        } else {
            &mut *hints
        };
        named.push(hint("c", "copy address", copy));
        if is_forward {
            let open = Command::OpenInBrowser(words::tunnels::url(tunnel));
            named.push(hint("o", "open in browser", open));
        }
    }
    // Only a saved one keeps it.
    if tunnel.saved && app.pane != Pane::Ports {
        let is_closed = matches!(tunnel.status, TunnelStatus::Closed { .. });
        match layout.is_tiny() || is_closed && app.pane == Pane::Tunnels {
            // As designed: there it is one key too many.
            true => more.push(reconnect),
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
fn ports(app: &App, state: &State, layout: Layout, host: &Host, set: &mut KeySet) {
    let id = || host.id.clone();
    let hints = &mut set.hints;
    let connect = Command::Send(Action::Connect { host_id: id() });
    // The stopped tunnels open with it, and nothing asks again.
    let connect = |key, plain, to_anyone| {
        let label = match lists::connects_to_anyone(state, &host.id) {
            true => to_anyone,
            false => plain,
        };
        hint(key, label, connect.clone())
    };
    let try_again = || connect("r", "try again", "try again, open to anyone");
    match &host.connection {
        Connection::Connected { .. } => {}
        Connection::NotConnected => {
            return hints.push(connect("enter", "connect", "connect, open to anyone"));
        }
        Connection::NeedsLogin => {
            return hints.push(connect("enter", "log in", "log in, open to anyone"));
        }
        Connection::Dropped => {
            return hints.push(connect("enter", "reconnect", "reconnect, open to anyone"));
        }
        Connection::Failed { .. } => {
            hints.push(try_again());
            return hints.push(hide(host));
        }
        Connection::HostKeyChanged { .. } => {
            let show = Command::ShowKeyChange(id());
            hints.push(hint("enter", "see what changed", show));
            return hints.push(try_again());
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
    let is_tiny = layout.is_tiny();
    let by_number = Command::ByNumber(id(), app.tab);
    let by_number_label = match app.tab {
        Tab::Server => "forward a port by number",
        Tab::ThisMachine => "expose a port by number",
    };
    let system = lists::system_ports(scan);
    if !is_server && system > 0 {
        let toggle = Command::ToggleSystem;
        let label = match app.shows_system {
            true => "hide system ports",
            false => "show system ports",
        };
        set.more.push(hint("v", label, toggle));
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
            (Some(tunnel), _) => tunnel_keys(app, state, layout, tunnel, set),
            (None, _) if port.not_reached => {}
            (None, Tab::Server) => {
                let forward = Command::Send(Action::Forward {
                    host_id: id(),
                    server_port: number,
                    local_port: number,
                });
                hints.push(hint("enter", "forward", forward));
                let label = if is_tiny {
                    "pick port"
                } else {
                    "pick local port"
                };
                hints.push(hint("p", label, pick));
            }
            (None, Tab::ThisMachine) => {
                let expose = Command::Send(Action::Expose {
                    host_id: id(),
                    local_port: number,
                    server_port: number,
                    open_to: OpenTo::ServerOnly,
                    program: None,
                });
                let [enter, anyone, port] = match is_tiny {
                    true => ["expose", "to anyone", "pick port"],
                    false => ["expose, server only", "open to anyone", "pick server port"],
                };
                hints.push(hint("enter", enter, expose));
                let question = Anyone::new(state, id(), (number, number), None);
                let ask = Command::AskToOpen(Box::new(question));
                hints.push(hint("e", anyone, ask));
                hints.push(hint("p", port, pick));
            }
        }
    }
    let KeySet { hints, more, .. } = set;
    hints.push(hint("/", "filter", Command::StartFilter));
    hints.extend(number);
    // As designed: there it is one key too many.
    let has_more = !is_server || hints.iter().any(|hint| hint.key == "x");
    match is_tiny && has_more {
        true => more.push(rescan),
        false => hints.push(rescan),
    }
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
