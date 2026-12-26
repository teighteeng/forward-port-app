//! Everything the terminal screen knows, and what happens to it. Nothing here draws, reads keys
//! or talks to the daemon: what has to be done comes back as an [`Effect`].

use std::fmt;
use std::time::Instant;

use super::add_host::AddForm;
use super::form::{Edit, Goal, Next, PortForm};
use super::lists::{self, PortId};
use super::login::LoginForm;
use super::seen::Seen;
use super::settings::{Row, SettingsForm};
use super::subject::{Anyone, Subject};
use super::view::View;
use super::words::{self, Down, Notice, ask};
use crate::proto::reply::Error;
use crate::proto::state::{ClosedReason, Connection, Host};
use crate::proto::{
    Action, ActionId, Answer, ClientId, ForeignText, HostId, Outcome, Prompt, PromptId, Secret,
    State, TunnelId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Hosts,
    Tunnels,
    /// Also the message that takes the place of the ports.
    Ports,
    /// The tunnels of all hosts, on a screen of their own.
    All,
}

/// Whose ports show beside the tunnels of a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Server,
    ThisMachine,
}

/// The selected row of a list, by id: the lists change on their own, and a key must never hit
/// another row than the one the user has picked. When that row is gone, none is selected until
/// the user moves.
#[derive(Debug, Clone, PartialEq)]
pub struct Cursor<T> {
    pub selected: Option<T>,
    /// Where it was, for when it is gone.
    place: usize,
    /// The first row on the screen, see [`App::drawn`].
    pub first: usize,
}

impl<T> Default for Cursor<T> {
    fn default() -> Self {
        Self {
            selected: None,
            place: 0,
            first: 0,
        }
    }
}

impl<T: PartialEq + Clone> Cursor<T> {
    pub fn index(&self, rows: &[T]) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        rows.iter().position(|row| row == selected)
    }

    /// After the rows have changed. The selected one stays where it is on the screen.
    fn follow(&mut self, rows: &[T]) {
        match self.index(rows) {
            Some(place) => {
                self.first = (self.first + place).saturating_sub(self.place);
                self.place = place;
            }
            None => self.selected = None,
        }
    }

    fn select(&mut self, rows: &[T], place: usize) {
        self.place = place.min(rows.len().saturating_sub(1));
        self.selected = rows.get(self.place).cloned();
    }

    fn move_by(&mut self, rows: &[T], step: isize) {
        let place = match (self.index(rows), step) {
            (Some(place), _) => place.saturating_add_signed(step),
            // The row below the one that is gone has moved into its place.
            (None, 1..) => self.place,
            (None, _) => self.place.saturating_sub(1),
        };
        self.select(rows, place);
    }

    /// For a pane that the user has just gone to.
    fn enter(&mut self, rows: &[T]) {
        if self.index(rows).is_none() {
            self.select(rows, 0);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    /// Letters go into the text. Else they are keys, and the filter only stays on.
    pub typing: bool,
}

impl Filter {
    pub fn is_on(&self) -> bool {
        self.typing || !self.text.is_empty()
    }
}

/// Has the keys for as long as it is open.
#[derive(Debug, PartialEq)]
pub enum Dialog {
    Port(PortForm),
    /// Whether to disconnect this host, with its tunnels.
    Disconnect(HostId),
    /// A question of a login.
    Login(LoginForm),
    /// Only tells what changed: there is no way to accept the new key here.
    KeyChanged {
        host_id: HostId,
        /// The command to remove the old key went to the clipboard.
        is_copied: bool,
    },
    AddHost(AddForm),
    /// Whether to remove this host from the list.
    RemoveHost(HostId),
    /// Whether to open a port of a server to anyone.
    Anyone(Anyone),
    /// Whether to take this saved tunnel out of the list.
    Forget(Subject),
    Settings(SettingsForm),
    /// A list, to show one of them again.
    HiddenHosts(Cursor<HostId>),
    /// A list, for the tunnels of one of them or of all.
    PickHost(Cursor<Option<HostId>>),
    /// Whether to end everything and quit.
    StopAll {
        /// The daemon is doing it.
        is_sent: bool,
    },
    /// All keys that work in the list behind it, and what the signs mean.
    Help,
}

impl Dialog {
    /// The host that it is only open for.
    fn host_id(&self) -> Option<&HostId> {
        match self {
            Self::Disconnect(id) | Self::RemoveHost(id) => Some(id),
            _ => None,
        }
    }

    /// Whether this action is an answer to the question that it asks. A key can be older than the
    /// dialog that is open now.
    fn offers(&self, action: &Action) -> bool {
        match self {
            Self::Disconnect(id) => {
                matches!(action, Action::Disconnect { host_id } if host_id == id)
            }
            Self::RemoveHost(id) => {
                matches!(action, Action::RemoveHost { host_id } if host_id == id)
            }
            Self::Anyone(question) => {
                question.yes() == *action || question.server_only().as_ref() == Some(action)
            }
            Self::Forget(tunnel) => tunnel.forget() == *action,
            _ => false,
        }
    }

    /// Whether letters go into a field of it.
    pub fn is_typing(&self) -> bool {
        match self {
            Self::Port(_) => true,
            Self::AddHost(form) => !form.is_sent,
            Self::Login(form) => !form.is_sent && !form.is_new_host_key(),
            Self::Settings(form) => form.is_typing(),
            Self::Disconnect(_)
            | Self::KeyChanged { .. }
            | Self::RemoveHost(_)
            | Self::Anyone(_)
            | Self::Forget(_)
            | Self::HiddenHosts(_)
            | Self::PickHost(_)
            | Self::StopAll { .. }
            | Self::Help => false,
        }
    }
}

/// A letter that the user typed. It can be one of a password, so it never prints.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Letter(pub char);

impl fmt::Debug for Letter {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Letter(hidden)")
    }
}

/// What a key means. The view gives every key its command, so it carries the ids of what the
/// user saw when they pressed it.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Quit,
    /// Stop like any other program, until `fg`.
    Suspend,
    /// Connect to the daemon again.
    TryAgain,
    Move(isize),
    NextPane(isize),
    /// Between the tunnels and the ports of the open host.
    OtherList,
    /// Back to the list of hosts.
    ShowHosts,
    Help,
    ShowPorts(Tab),
    OpenHost(HostId),
    Send(Action),
    /// The answer to the question that is open.
    Agree(Action),
    /// Only when the user can have read the question, see [`super::seen`].
    Yes(Box<Command>),
    /// Asks first if tunnels stop with it.
    Disconnect(HostId),
    AddHost,
    /// Asks first.
    RemoveHost(HostId),
    /// Show what is wrong with its host key.
    ShowKeyChange(HostId),
    /// Put the command for that host into the clipboard.
    CopyRemoveCommand,
    /// The user has seen that the list or dialog they used is gone.
    Continue,
    /// Ask for the port on the other side.
    PickPort(HostId, Tab, PortId),
    /// Ask for both ports.
    ByNumber(HostId, Tab),
    /// Ask for another port of this tunnel.
    ChangePort(Box<Subject>),
    /// Asks whether to open a port to anyone.
    AskToOpen(Box<Anyone>),
    /// Asks first.
    Forget(Box<Subject>),
    /// Show the ports of the system too, or not any more.
    ToggleSystem,
    /// The tunnels of all hosts.
    ShowAll,
    LeaveAll,
    PickHost,
    ShowTunnelsOf(Option<HostId>),
    Settings(Row),
    ChangeTime,
    HiddenHosts,
    /// Stop everything and quit. Asks first if there are tunnels.
    AskToStopAll,
    StopAll,
    /// The address, and the host it is for if that is not this machine.
    Copy(String, Option<HostId>),
    OpenInBrowser(String),
    OpenNetworkSettings,
    StartFilter,
    KeepFilter,
    ClearFilter,
    Type(Letter),
    Erase,
    /// Takes everything out of the field.
    Empty,
    /// So many fields on, or back.
    NextField(isize),
    Submit,
    /// The new host key is the right one.
    Trust,
    Cancel,
    /// Move the text of a dialog that does not fit, by lines.
    Scroll(isize),
    /// By as many lines as there are on the screen.
    Page(isize),
}

/// What the program has to do.
#[derive(Debug, PartialEq)]
pub enum Effect {
    Quit,
    Suspend,
    /// The id it gets goes to [`App::sent`].
    Send(Action),
    Answer(PromptId, Answer),
    /// Into the clipboard of the terminal.
    Copy(String),
    /// With the program that this machine has for it.
    OpenUrl(String),
    /// Start the thread that connects to the daemon. Only after the last one has given up.
    Connect,
}

pub struct App {
    /// Why there is no state, while there is none.
    pub down: Down,
    /// Dropped together with the connection: an old "server only" could be wrong by now.
    pub state: Option<State>,
    pub client_id: Option<ClientId>,
    pub pane: Pane,
    pub hosts: Cursor<HostId>,
    pub host_filter: Filter,
    /// The host beside the list. Only enter changes it.
    pub opened: Option<HostId>,
    pub tunnels: Cursor<TunnelId>,
    pub tab: Tab,
    /// Of the server.
    pub ports: Cursor<PortId>,
    pub port_filter: Filter,
    /// Of this machine.
    pub local_ports: Cursor<PortId>,
    pub local_filter: Filter,
    pub shows_system: bool,
    /// The tunnels of all hosts.
    pub all: Cursor<TunnelId>,
    pub all_filter: Filter,
    /// Only the ones of this host.
    pub scope: Option<HostId>,
    /// Where the user was before that screen.
    before_all: Pane,
    pub dialog: Option<Dialog>,
    /// The first line of its text that is on the screen, see [`App::drawn`].
    pub scroll: usize,
    /// So many lines of it are.
    page: usize,
    seen: Seen,
    /// The last yes came before anybody could have read the question.
    pub is_too_early: bool,
    /// The field with the keys stays in sight, until the user moves the text.
    pub follows_field: bool,
    /// Whether it was on the screen the last time.
    shows_field: bool,
    /// Questions of logins that wait until nothing else has the keys. At most one per action.
    waiting: Vec<Prompt>,
    /// Until the next key.
    pub notice: Option<Notice>,
    /// The list or dialog that had the keys is gone. The next keys were meant for it, so none
    /// does anything until the user presses enter.
    pub interrupted: bool,
    /// The host, or none, that the daemon was told is on the screen, and whether the list of hosts
    /// is. Missing before that.
    told: Option<(Option<HostId>, bool)>,
    pending: Vec<(ActionId, Action)>,
    /// The daemon ended without a word, and the user has not been told what that means.
    was_lost: bool,
}

impl Default for App {
    fn default() -> Self {
        Self {
            down: Down::Starting,
            state: None,
            client_id: None,
            pane: Pane::Hosts,
            hosts: Cursor::default(),
            host_filter: Filter::default(),
            opened: None,
            tunnels: Cursor::default(),
            tab: Tab::Server,
            ports: Cursor::default(),
            port_filter: Filter::default(),
            local_ports: Cursor::default(),
            local_filter: Filter::default(),
            shows_system: false,
            all: Cursor::default(),
            all_filter: Filter::default(),
            scope: None,
            before_all: Pane::Hosts,
            dialog: None,
            scroll: 0,
            page: 0,
            seen: Seen::default(),
            is_too_early: false,
            follows_field: true,
            shows_field: true,
            waiting: vec![],
            notice: None,
            interrupted: false,
            told: None,
            pending: vec![],
            was_lost: false,
        }
    }
}

impl App {
    pub fn opened_host(&self) -> Option<&Host> {
        lists::host(self.state.as_ref()?, self.opened.as_ref()?)
    }

    fn host_ids(&self) -> Vec<HostId> {
        let Some(state) = &self.state else {
            return vec![];
        };
        let groups = lists::hosts(state, &self.host_filter.text);
        (groups.iter().flat_map(|(_, hosts)| hosts))
            .map(|host| host.id.clone())
            .collect()
    }

    fn tunnel_ids(&self) -> Vec<TunnelId> {
        let (Some(state), Some(host)) = (&self.state, &self.opened) else {
            return vec![];
        };
        let tunnels = lists::tunnels(state, host);
        tunnels.iter().map(|tunnel| tunnel.id.clone()).collect()
    }

    fn port_ids(&self) -> Vec<PortId> {
        let Some(host) = self.opened_host() else {
            return vec![];
        };
        let ports = lists::ports(&host.scan, &self.port_filter.text);
        ports.into_iter().map(|(id, _)| id).collect()
    }

    fn local_port_ids(&self) -> Vec<PortId> {
        let Some(state) = &self.state else {
            return vec![];
        };
        let filter = &self.local_filter.text;
        let ports = lists::local_ports(&state.local_scan, filter, self.shows_system);
        ports.into_iter().map(|(id, _)| id).collect()
    }

    fn all_tunnel_ids(&self) -> Vec<TunnelId> {
        let Some(state) = &self.state else {
            return vec![];
        };
        let sections = lists::all_tunnels(state, &self.all_filter.text, self.scope.as_ref());
        (sections.iter().flat_map(|(_, tunnels)| tunnels))
            .map(|tunnel| tunnel.id.clone())
            .collect()
    }

    /// Of the dialog with the hidden hosts.
    fn hidden_ids(&self) -> Vec<HostId> {
        let hosts = self.state.iter().flat_map(lists::hidden);
        hosts.map(|host| host.id.clone()).collect()
    }

    /// Of the dialog that picks one for the tunnels.
    fn scopes(&self) -> Vec<Option<HostId>> {
        let hosts = self.state.iter().flat_map(lists::hosts_with_tunnels);
        let hosts = hosts.map(|host| Some(host.id.clone()));
        std::iter::once(None).chain(hosts).collect()
    }

    /// The one that a filter key is about.
    pub fn shown_filter(&self) -> &Filter {
        match (self.pane, self.tab) {
            (Pane::Hosts, _) => &self.host_filter,
            (Pane::Tunnels | Pane::Ports, Tab::Server) => &self.port_filter,
            (Pane::Tunnels | Pane::Ports, Tab::ThisMachine) => &self.local_filter,
            (Pane::All, _) => &self.all_filter,
        }
    }

    fn filter(&mut self) -> &mut Filter {
        match (self.pane, self.tab) {
            (Pane::Hosts, _) => &mut self.host_filter,
            (Pane::Tunnels | Pane::Ports, Tab::Server) => &mut self.port_filter,
            (Pane::Tunnels | Pane::Ports, Tab::ThisMachine) => &mut self.local_filter,
            (Pane::All, _) => &mut self.all_filter,
        }
    }

    fn filters(&mut self) -> [&mut Filter; 4] {
        [
            &mut self.host_filter,
            &mut self.port_filter,
            &mut self.local_filter,
            &mut self.all_filter,
        ]
    }

    /// Whether letters go into a field, wherever it is. Every new field belongs in here: the keys
    /// ask it, and a question that comes by itself waits for it.
    pub fn is_typing(&self) -> bool {
        let filters = [
            &self.host_filter,
            &self.port_filter,
            &self.local_filter,
            &self.all_filter,
        ];
        filters.iter().any(|filter| filter.typing)
            || self.dialog.as_ref().is_some_and(Dialog::is_typing)
    }

    /// Whether a dialog may open now without a key of the user.
    fn is_free(&self) -> bool {
        self.dialog.is_none()
            && !self.interrupted
            && !self.is_typing()
            && self.waiting.is_empty()
            && self.state.is_some()
    }

    // What the daemon does

    /// Accepted. The state follows.
    pub fn connected(&mut self, client_id: ClientId) {
        self.client_id = Some(client_id);
        self.told = None;
    }

    pub fn new_state(&mut self, state: State) -> Vec<Effect> {
        let is_first = self.state.is_none();
        // The connection was gone for a moment, and typing goes on where it was.
        if is_first && self.filter().typing {
            self.interrupted = false;
        }
        let names = |id: &HostId| {
            let known = lists::host(&state, id).or(lists::host(self.state.as_ref()?, id))?;
            Some(known.name.clone())
        };
        let opened_name = self.opened.as_ref().and_then(names);
        let asked = self.dialog.as_ref().and_then(Dialog::host_id);
        let asked = asked.map(|id| (id.clone(), names(id)));
        let scope_name = self.scope.as_ref().and_then(names);
        let old = self.state.replace(state);
        if is_first && std::mem::take(&mut self.was_lost) {
            self.notice = Some(Notice::new(words::STARTED_AGAIN));
        }
        if self.opened.is_some() && self.opened_host().is_none() {
            let had_the_keys = matches!(self.pane, Pane::Tunnels | Pane::Ports);
            self.close_host();
            if had_the_keys {
                self.dialog = None;
                self.interrupt(words::host_gone(opened_name.as_ref()));
            }
        }
        if let Some((id, name)) = asked {
            let state = self.state.as_ref().expect("just set");
            let host = lists::host(state, &id);
            let text = match (&self.dialog, host) {
                (Some(Dialog::RemoveHost(_)), None) => Some(words::host_gone(name.as_ref())),
                (Some(Dialog::RemoveHost(_)), Some(host)) => ask::cannot_remove(state, host),
                (_, host) => {
                    let client = self.client_id.as_ref();
                    let can = host.is_some_and(|host| lists::can_disconnect(host, client));
                    (!can).then(|| words::not_connected_any_more(name.as_ref()))
                }
            };
            if let Some(text) = text {
                self.dialog = None;
                self.interrupt(text);
            }
        }
        if let Some(Dialog::KeyChanged { host_id, .. }) = &self.dialog
            && self.changed_key(host_id).is_none()
        {
            self.dialog = None;
        }
        self.close_what_changed();
        self.follow_lists();
        let scope_is_gone = (self.scope.as_ref()).is_some_and(|id| !self.is_host(id));
        if scope_is_gone {
            self.scope = None;
            if self.pane == Pane::All {
                self.dialog = None;
                self.interrupt(words::host_gone(scope_name.as_ref()));
            }
        }
        self.tell_new_warning(old.as_ref());
        let hosts = self.host_ids();
        self.hosts.follow(&hosts);
        if is_first && self.opened.is_none() {
            self.hosts.enter(&hosts);
        }
        let tunnels = self.tunnel_ids();
        self.tunnels.follow(&tunnels);
        if self.pane == Pane::Tunnels && tunnels.is_empty() {
            self.pane = Pane::Ports;
            // The next enter was meant for a tunnel.
            (self.ports.selected, self.local_ports.selected) = (None, None);
        }
        self.show_next_question();
        self.tell_shown_host()
    }

    fn is_host(&self, id: &HostId) -> bool {
        (self.state.as_ref()).is_some_and(|state| lists::host(state, id).is_some())
    }

    /// No host is beside the list any more.
    fn close_host(&mut self) {
        self.opened = None;
        (self.port_filter, self.local_filter) = Default::default();
        if matches!(self.pane, Pane::Tunnels | Pane::Ports) {
            self.pane = Pane::Hosts;
        }
        self.before_all = Pane::Hosts;
    }

    fn follow_lists(&mut self) {
        let (ports, local_ports, all) = (
            self.port_ids(),
            self.local_port_ids(),
            self.all_tunnel_ids(),
        );
        self.ports.follow(&ports);
        self.local_ports.follow(&local_ports);
        self.all.follow(&all);
        let (hidden, scopes) = (self.hidden_ids(), self.scopes());
        match &mut self.dialog {
            // The settings say that there is none.
            Some(Dialog::HiddenHosts(_)) if hidden.is_empty() => {
                self.open_dialog(Dialog::Settings(SettingsForm::new(Row::HiddenHosts)));
            }
            Some(Dialog::HiddenHosts(cursor)) => cursor.follow(&hidden),
            Some(Dialog::PickHost(cursor)) => cursor.follow(&scopes),
            _ => {}
        }
    }

    /// A question about a tunnel or a program goes away with what it was about.
    fn close_what_changed(&mut self) {
        let Some(state) = &self.state else { return };
        let why = match &self.dialog {
            Some(Dialog::Anyone(question)) => question.changed(state),
            Some(
                Dialog::Forget(tunnel)
                | Dialog::Port(PortForm {
                    goal: Goal::Change(tunnel),
                    ..
                }),
            ) => tunnel.changed(state),
            _ => None,
        };
        if let Some(why) = why {
            self.dialog = None;
            self.interrupt(why);
        }
    }

    /// Beside an open host there is no room for the warnings.
    fn tell_new_warning(&mut self, old: Option<&State>) {
        let (Some(state), Some(old)) = (&self.state, old) else {
            return;
        };
        let texts = words::warnings(state);
        let before = words::warnings(old);
        let new = texts.into_iter().find(|(kind, _)| {
            let is_same = |(other, _): &(words::Kind, String)| other == kind;
            !before.iter().any(is_same)
        });
        if let Some((_, text)) = new
            && (self.opened.is_some() || self.pane == Pane::All)
            && self.notice.is_none()
        {
            self.notice = Some(Notice::new(text));
        }
    }

    fn interrupt(&mut self, text: String) {
        self.interrupted = true;
        self.notice = Some(Notice::new(text));
    }

    pub fn went_down(&mut self, down: Down) {
        if self.dialog.is_some() {
            self.interrupt(words::DIALOG_CLOSED.into());
        }
        self.interrupted |= self.filters().iter().any(|filter| filter.typing);
        self.state = None;
        self.client_id = None;
        self.told = None;
        self.dialog = None;
        self.waiting.clear();
        self.was_lost |= matches!(down, Down::Lost | Down::KeepsEnding);
        if !self.pending.is_empty() {
            self.pending.clear();
            self.notice = Some(Notice::new(words::NOT_DONE));
        }
        self.down = down;
    }

    /// A login of this client asks something.
    pub fn prompt(&mut self, prompt: Prompt) {
        // The one before it is closed.
        self.waiting
            .retain(|other| other.action_id != prompt.action_id);
        match &self.dialog {
            Some(Dialog::Login(form)) if form.prompt.action_id == prompt.action_id => {
                self.open_dialog(Dialog::Login(LoginForm::new(prompt)));
            }
            _ => self.waiting.push(prompt),
        }
        self.show_next_question();
    }

    /// Never over another dialog, or while letters go into a filter: they would end up in the
    /// answer.
    fn show_next_question(&mut self) {
        let can_ask = self.dialog.is_none() && !self.interrupted && !self.is_typing();
        if can_ask && !self.waiting.is_empty() {
            let prompt = self.waiting.remove(0);
            self.open_dialog(Dialog::Login(LoginForm::new(prompt)));
        }
    }

    /// Whether a login of this host has a question for the user, on the screen or not yet.
    pub fn is_asked_about(&self, host: &HostId) -> bool {
        let open = match &self.dialog {
            Some(Dialog::Login(form)) if !form.is_sent => Some(&form.prompt),
            _ => None,
        };
        (open.into_iter().chain(&self.waiting)).any(|prompt| prompt.host_id == *host)
    }

    fn open_dialog(&mut self, dialog: Dialog) {
        // The question itself is at the end of a long text from a server.
        self.scroll = match &dialog {
            Dialog::Login(form) if !form.is_new_host_key() => usize::MAX,
            _ => 0,
        };
        self.seen = Seen::default();
        self.is_too_early = false;
        self.follows_field = true;
        self.dialog = Some(dialog);
    }

    /// The command that removes the old key of this host, while its key is a wrong one.
    fn changed_key(&self, id: &HostId) -> Option<&str> {
        let host = lists::host(self.state.as_ref()?, id)?;
        match &host.connection {
            Connection::HostKeyChanged { remove_command, .. } => Some(remove_command.as_str()),
            _ => None,
        }
    }

    /// The program was stopped for a while, or is about to be. Nothing typed stays in memory that
    /// long.
    pub fn stopped(&mut self) {
        self.seen = Seen::default();
        if let Some(Dialog::Login(form)) = &mut self.dialog {
            form.is_hidden();
        }
    }

    /// An [`Effect::Send`] is on its way.
    pub fn sent(&mut self, id: ActionId, action: Action) {
        self.pending.push((id, action));
    }

    pub fn reply(&mut self, id: &ActionId, outcome: Outcome, now: Instant) -> Vec<Effect> {
        self.waiting.retain(|prompt| prompt.action_id != *id);
        let is_ours = |form: &LoginForm| form.prompt.action_id == *id;
        // Whether the user was about to answer.
        let was_asked = match &self.dialog {
            Some(Dialog::Login(form)) if is_ours(form) => {
                let was_asked = !form.is_sent;
                self.dialog = None;
                was_asked
            }
            _ => false,
        };
        let effects = self.replied(id, outcome, was_asked, now);
        if was_asked {
            // The next keys were meant for the answer.
            self.interrupted = true;
            let ended = || Notice::new(ask::LOGIN_ENDED);
            self.notice.get_or_insert_with(ended);
        }
        self.show_next_question();
        effects
    }

    fn replied(
        &mut self,
        id: &ActionId,
        outcome: Outcome,
        was_asked: bool,
        now: Instant,
    ) -> Vec<Effect> {
        let Some(place) = self.pending.iter().position(|(ours, _)| ours == id) else {
            return vec![];
        };
        let (_, action) = self.pending.remove(place);
        match outcome {
            Outcome::Failed { error, ssh_text } => {
                self.failed(&action, error, ssh_text, was_asked, now);
                vec![]
            }
            Outcome::Done { host_id, .. } => self.done(&action, host_id),
        }
    }

    fn done(&mut self, action: &Action, host_id: Option<HostId>) -> Vec<Effect> {
        match action {
            Action::AddHost { .. } => self.host_added(host_id),
            Action::HideHost {
                host_id,
                hidden: true,
            } => return self.host_hidden(&host_id.clone()),
            Action::ChangeSettings { .. } => {
                if let Some(Dialog::Settings(form)) = &mut self.dialog {
                    form.answered(action, None);
                }
            }
            // Not when the user has closed the dialog meanwhile.
            Action::StopAll if self.dialog == Some(Dialog::StopAll { is_sent: true }) => {
                return vec![Effect::Quit];
            }
            _ => {}
        }
        vec![]
    }

    fn host_hidden(&mut self, id: &HostId) -> Vec<Effect> {
        let Some(state) = &self.state else {
            return vec![];
        };
        let Some(host) = lists::host(state, id) else {
            return vec![];
        };
        let still_shows = !lists::tunnels(state, id).is_empty();
        self.notice = Some(Notice::good(words::settings::hidden(host, still_shows)));
        let is_idle = self.dialog.is_none() && !self.is_typing() && !self.interrupted;
        if !still_shows && self.opened.as_ref() == Some(id) && is_idle {
            self.close_host();
            return self.tell_shown_host();
        }
        vec![]
    }

    fn failed(
        &mut self,
        action: &Action,
        error: Error,
        ssh_text: ForeignText,
        was_asked: bool,
        now: Instant,
    ) {
        let is_free = self.is_free() && !was_asked;
        let Some(state) = &self.state else { return };
        // It fails when a host leaves the list at that moment, and the state shows that.
        if matches!(action, Action::ShowHost { .. }) {
            return;
        }
        if let Some(Dialog::AddHost(form)) = &mut self.dialog
            && form.is_sent
            && matches!(action, Action::AddHost { .. })
        {
            match error {
                Error::InvalidValue { field, problem } => form.refused(field, problem),
                Error::NotPossible => form.failed(ask::CANNOT_ADD.into()),
                _ => {
                    let notice = words::failure(action, &error, &ssh_text, state);
                    let text = notice.map_or_else(|| ask::CANNOT_ADD.into(), |notice| notice.text);
                    form.failed(text);
                }
            }
            return;
        }
        let notice = words::failure(action, &error, &ssh_text, state);
        if let Some(Dialog::Settings(form)) = &mut self.dialog
            && matches!(action, Action::ChangeSettings { .. })
        {
            form.answered(action, notice.map(|notice| notice.text));
            return;
        }
        if *action == Action::StopAll && self.dialog == Some(Dialog::StopAll { is_sent: true }) {
            self.dialog = None;
        }
        // Never in place of what the user does elsewhere, or about a host that is out of sight.
        let is_free = is_free && self.pane == Pane::Ports;
        if let Action::Connect { host_id } = action
            && is_free
            && self.opened.as_ref() == Some(host_id)
            && self.changed_key(host_id).is_some()
        {
            let host_id = host_id.clone();
            return self.open_dialog(Dialog::KeyChanged {
                host_id,
                is_copied: false,
            });
        }
        if let Some((host_id, tab, dialog)) = question_after(state, action, &error, now)
            && is_free
            && self.opened.as_ref() == Some(host_id)
            && self.tab == tab
        {
            return self.open_dialog(dialog);
        }
        if let Some(notice) = notice {
            self.notice = Some(notice);
        }
    }

    /// See [`Effect::OpenUrl`].
    pub fn cannot_open(&mut self, url: &str) {
        self.notice = Some(Notice::new(words::tunnels::cannot_open(url)));
    }

    /// In the list, where the user can see it.
    fn host_added(&mut self, id: Option<HostId>) {
        if !matches!(&self.dialog, Some(Dialog::AddHost(form)) if form.is_sent) {
            return;
        }
        self.dialog = None;
        let rows = self.host_ids();
        if let Some(place) = rows.iter().position(|row| Some(row) == id.as_ref()) {
            self.hosts.select(&rows, place);
        }
    }

    /// The view is on the screen now. Until then, keys mean what was there before.
    pub fn drawn(&mut self, view: &View, now: Instant) {
        self.hosts.first = view.first.hosts;
        self.tunnels.first = view.first.tunnels;
        self.ports.first = view.first.ports;
        self.local_ports.first = view.first.local_ports;
        self.all.first = view.first.all;
        if let Some(Dialog::Login(form)) = &mut self.dialog {
            match view.dialog {
                Some(_) => form.is_drawn(now),
                None => form.is_hidden(),
            }
        }
        match &view.dialog {
            Some(dialog) => {
                self.scroll = view.first.dialog;
                self.page = dialog.lines.len();
                self.shows_field = dialog.shows_field;
                self.seen.drawn(dialog, now);
            }
            None => self.seen = Seen::default(),
        }
    }

    // What the user does

    pub fn perform(&mut self, command: Command, now: Instant) -> Vec<Effect> {
        let effects = self.obey(command, now);
        self.show_next_question();
        effects
    }

    fn obey(&mut self, command: Command, now: Instant) -> Vec<Effect> {
        if self.interrupted && !matches!(command, Command::Quit | Command::Suspend) {
            // Also a command from the last picture before the interruption.
            if command == Command::Continue {
                self.interrupted = false;
                self.notice = None;
                for filter in self.filters() {
                    filter.typing = false;
                }
            }
            return vec![];
        }
        self.notice = None;
        self.is_too_early = false;
        match command {
            Command::Quit => return vec![Effect::Quit],
            Command::Suspend => {
                self.stopped();
                return vec![Effect::Suspend];
            }
            Command::Scroll(lines) => {
                self.scroll_by(lines);
                return vec![];
            }
            Command::Page(pages) => {
                self.scroll_by(pages.saturating_mul(self.page.max(1) as isize));
                return vec![];
            }
            // What is not on the screen yet comes first.
            Command::Yes(_) if !self.seen.is_all() => {
                self.scroll = self.seen.lines;
                return vec![];
            }
            Command::Yes(command) => {
                if self.seen.says_yes(now) {
                    return self.obey(*command, now);
                }
                self.is_too_early = true;
                self.scroll = usize::MAX;
                return vec![];
            }
            // Nobody sees what it would do.
            command if self.is_blind(&command) => {
                self.follows_field = true;
                return vec![];
            }
            command if matches!(self.dialog, Some(Dialog::Login(_))) => {
                return self.answer(command, now);
            }
            command if matches!(self.dialog, Some(Dialog::AddHost(_))) => {
                return self.fill_in(command);
            }
            Command::TryAgain => {
                self.down = Down::Starting;
                return vec![Effect::Connect];
            }
            Command::Move(step) => self.move_by(step),
            Command::NextPane(step) => self.next_pane(step),
            Command::OtherList => self.go_to(match self.pane {
                Pane::Ports if !self.tunnel_ids().is_empty() => Pane::Tunnels,
                _ => Pane::Ports,
            }),
            Command::ShowHosts => self.go_to(Pane::Hosts),
            Command::Help => self.open_dialog(Dialog::Help),
            Command::ShowPorts(tab) => {
                self.tab = tab;
                self.go_to(Pane::Ports);
            }
            Command::OpenHost(id) => return self.open(id),
            Command::Send(action) => return self.send(action),
            Command::Disconnect(host_id) => {
                let state = self.state.as_ref();
                if state.is_some_and(|state| !lists::tunnels(state, &host_id).is_empty()) {
                    self.open_dialog(Dialog::Disconnect(host_id));
                } else {
                    return self.send(Action::Disconnect { host_id });
                }
            }
            // The question can be gone since the last picture.
            Command::Agree(action) => {
                if (self.dialog.as_ref()).is_some_and(|dialog| dialog.offers(&action)) {
                    self.dialog = None;
                    return self.send(action);
                }
            }
            Command::AddHost => match self.state.as_ref().and_then(|it| it.hosts_file_problem) {
                Some(problem) => self.notice = Some(Notice::new(words::hosts_file(problem))),
                None => self.open_dialog(Dialog::AddHost(AddForm::default())),
            },
            Command::RemoveHost(host_id) => self.ask_to_remove(host_id),
            Command::ShowKeyChange(host_id) => {
                if self.changed_key(&host_id).is_some() {
                    self.open_dialog(Dialog::KeyChanged {
                        host_id,
                        is_copied: false,
                    });
                }
            }
            Command::CopyRemoveCommand => return self.copy_remove_command(),
            // Only a login has something to trust.
            Command::Continue | Command::Trust => {}
            Command::PickPort(host, tab, port) => {
                let form = self.pick_port(host, tab, &port);
                form.into_iter().for_each(|form| self.open_dialog(form));
            }
            Command::ByNumber(host, tab) => {
                let form = self.by_number(host, tab);
                form.into_iter().for_each(|form| self.open_dialog(form));
            }
            Command::ChangePort(tunnel) => {
                let form = self.change_port(*tunnel);
                form.into_iter().for_each(|form| self.open_dialog(form));
            }
            Command::AskToOpen(question) => {
                if self.still(|state| question.changed(state)) {
                    self.open_dialog(Dialog::Anyone(*question));
                }
            }
            Command::Forget(tunnel) => {
                if self.still(|state| tunnel.changed(state)) {
                    self.open_dialog(Dialog::Forget(*tunnel));
                }
            }
            Command::ToggleSystem => {
                self.shows_system = !self.shows_system;
                let rows = self.local_port_ids();
                self.local_ports.follow(&rows);
                self.local_ports.enter(&rows);
            }
            Command::ShowAll => {
                if self.pane != Pane::All {
                    self.before_all = self.pane;
                }
                self.scope = None;
                self.go_to(Pane::All);
                return self.tell_shown_host();
            }
            Command::LeaveAll => {
                self.leave_all();
                return self.tell_shown_host();
            }
            Command::PickHost => {
                let mut cursor = Cursor::default();
                let rows = self.scopes();
                let here = rows.iter().position(|row| *row == self.scope);
                cursor.select(&rows, here.unwrap_or(0));
                self.open_dialog(Dialog::PickHost(cursor));
            }
            Command::ShowTunnelsOf(scope) => {
                self.dialog = None;
                self.scope = scope;
                let rows = self.all_tunnel_ids();
                self.all.follow(&rows);
                self.all.enter(&rows);
            }
            Command::Settings(row) => {
                self.open_dialog(Dialog::Settings(SettingsForm::new(row)));
            }
            Command::ChangeTime => {
                if let (Some(Dialog::Settings(form)), Some(state)) = (&mut self.dialog, &self.state)
                {
                    form.change_time(&state.settings);
                }
            }
            Command::HiddenHosts => {
                let mut cursor = Cursor::default();
                cursor.enter(&self.hidden_ids());
                self.open_dialog(Dialog::HiddenHosts(cursor));
            }
            Command::AskToStopAll => {
                let has_none = (self.state.as_ref())
                    .is_some_and(|state| lists::active_by_host(state).is_empty());
                self.open_dialog(Dialog::StopAll { is_sent: has_none });
                if has_none {
                    return self.send(Action::StopAll);
                }
            }
            Command::StopAll => {
                if let Some(Dialog::StopAll { is_sent }) = &mut self.dialog
                    && !std::mem::replace(is_sent, true)
                {
                    return self.send(Action::StopAll);
                }
            }
            Command::Copy(address, host_id) => return self.copy(address, host_id.as_ref()),
            Command::OpenInBrowser(url) => {
                self.notice = Some(Notice::good(words::tunnels::opening(&url)));
                return vec![Effect::OpenUrl(url)];
            }
            Command::OpenNetworkSettings => {
                self.notice = Some(Notice::good(words::tunnels::OPENING_SETTINGS));
                return vec![Effect::OpenUrl(NETWORK_SETTINGS.into())];
            }
            Command::StartFilter => self.filter().typing = true,
            Command::KeepFilter => self.filter().typing = false,
            Command::ClearFilter => {
                *self.filter() = Filter::default();
                self.filter_changed();
            }
            Command::Type(letter) => self.edit(Edit::Type(letter.0)),
            Command::Erase => self.edit(Edit::Erase),
            Command::Empty => self.edit(Edit::Empty),
            // There are two.
            Command::NextField(_) => {
                self.follows_field = true;
                if let Some(Dialog::Port(form)) = &mut self.dialog {
                    form.next_field();
                }
            }
            Command::Submit => return self.submit(now),
            Command::Cancel => self.cancel(),
        }
        vec![]
    }

    /// Whether an enter is for a field or a row that the user has moved out of sight. A login has
    /// its own rule, because its field shows nothing.
    fn is_blind(&self, command: &Command) -> bool {
        let is_about_it = match &self.dialog {
            Some(Dialog::Port(_) | Dialog::AddHost(_)) => *command == Command::Submit,
            Some(Dialog::Settings(_) | Dialog::HiddenHosts(_)) => {
                let changes = [Command::Submit, Command::ChangeTime, Command::HiddenHosts];
                changes.contains(command) || matches!(command, Command::Send(_))
            }
            Some(Dialog::PickHost(_)) => matches!(command, Command::ShowTunnelsOf(_)),
            _ => false,
        };
        is_about_it && !self.shows_field
    }

    /// Goes to the one field that has the keys, whatever is in it. Only for a view that says that
    /// letters are text.
    pub fn paste(&mut self, text: &Secret, now: Instant) {
        if self.interrupted {
            return;
        }
        self.notice = None;
        self.follows_field = true;
        match &mut self.dialog {
            Some(Dialog::Login(form)) => form.paste(text, now),
            Some(Dialog::AddHost(form)) => form.paste(text),
            // No name and no number has a line break, so the rest of it is what was meant.
            _ => {
                let letters = text.reveal().chars().filter(|c| !c.is_control());
                letters.for_each(|c| self.edit(Edit::Type(c)));
            }
        }
    }

    /// The dialog is a question of a login.
    fn answer(&mut self, command: Command, now: Instant) -> Vec<Effect> {
        let Some(Dialog::Login(form)) = &mut self.dialog else {
            return vec![];
        };
        if form.is_sent {
            // The login goes on, and what is behind the dialog can end it.
            if command == Command::Cancel {
                self.dialog = None;
            }
            return vec![];
        }
        // What it says about the answer can be out of sight.
        if !std::mem::replace(&mut self.follows_field, true)
            && command == Command::Submit
            && form.problems().next().is_some()
        {
            return vec![];
        }
        let Some(answer) = form.perform(command, now, &self.seen) else {
            return vec![];
        };
        let id = form.prompt.id.clone();
        if answer == Answer::Cancel {
            self.dialog = None;
        }
        vec![Effect::Answer(id, answer)]
    }

    /// The dialog is the form for a new host.
    fn fill_in(&mut self, command: Command) -> Vec<Effect> {
        let Some(Dialog::AddHost(form)) = &mut self.dialog else {
            return vec![];
        };
        if command == Command::Cancel {
            self.dialog = None;
            return vec![];
        }
        self.follows_field = true;
        let action = form.perform(command);
        action.map_or_else(Vec::new, |action| self.send(action))
    }

    /// The view was drawn before the last state, so what the user wants can have changed.
    fn still(&mut self, changed: impl FnOnce(&State) -> Option<String>) -> bool {
        let Some(state) = &self.state else {
            return false;
        };
        let why = changed(state);
        let is_same = why.is_none();
        self.notice = why.map(Notice::new);
        is_same
    }

    fn cancel(&mut self) {
        if let Some(Dialog::Settings(form)) = &mut self.dialog
            && form.is_typing()
        {
            form.time = None;
            form.problem = None;
            return;
        }
        self.dialog = None;
    }

    fn copy(&mut self, address: String, host_id: Option<&HostId>) -> Vec<Effect> {
        let state = self.state.as_ref();
        let host = host_id.and_then(|id| lists::host(state?, id));
        let host = host.map(|host| words::name(&host.name));
        let text = words::tunnels::copied(&address, host.as_deref());
        self.notice = Some(Notice::good(text));
        vec![Effect::Copy(address)]
    }

    fn ask_to_remove(&mut self, id: HostId) {
        let Some(state) = &self.state else { return };
        let Some(host) = lists::host(state, &id) else {
            return;
        };
        match ask::cannot_remove(state, host) {
            Some(why) => self.notice = Some(Notice::new(why)),
            None => self.open_dialog(Dialog::RemoveHost(id)),
        }
    }

    fn copy_remove_command(&mut self) -> Vec<Effect> {
        let Some(Dialog::KeyChanged { host_id, .. }) = &self.dialog else {
            return vec![];
        };
        let Some(command) = self.changed_key(host_id).map(str::to_string) else {
            return vec![];
        };
        if let Some(Dialog::KeyChanged { is_copied, .. }) = &mut self.dialog {
            *is_copied = true;
        }
        vec![Effect::Copy(command)]
    }

    /// The second press of a key would only fail because of the first.
    fn send(&mut self, action: Action) -> Vec<Effect> {
        match self.pending.iter().any(|(_, pending)| *pending == action) {
            true => vec![],
            false => vec![Effect::Send(action)],
        }
    }

    fn tell_shown_host(&mut self) -> Vec<Effect> {
        let now = (self.opened.clone(), self.pane != Pane::All);
        if self.state.is_none() || self.told.as_ref() == Some(&now) {
            return vec![];
        }
        self.told = Some(now);
        vec![Effect::Send(Action::ShowHost {
            host_id: self.opened.clone(),
            shows_list: Some(self.pane != Pane::All),
        })]
    }

    fn open(&mut self, id: HostId) -> Vec<Effect> {
        let host = self
            .state
            .as_ref()
            .and_then(|state| lists::host(state, &id));
        let Some(host) = host else { return vec![] };
        // A host that failed has its own key to try again. So has one that would open a port to
        // anyone with it, because "open" does not say that.
        let opens_more = (self.state.as_ref()).is_some_and(|it| lists::connects_to_anyone(it, &id));
        let connects = host.connection == Connection::NotConnected && !opens_more;
        if self.opened.as_ref() != Some(&id) {
            self.opened = Some(id.clone());
            self.tunnels = Cursor::default();
            self.tab = Tab::Server;
            (self.ports, self.local_ports) = Default::default();
            (self.port_filter, self.local_filter) = Default::default();
        }
        self.pane = Pane::Ports;
        let mut effects = self.tell_shown_host();
        if connects {
            effects.extend(self.send(Action::Connect { host_id: id }));
        }
        effects
    }

    fn move_by(&mut self, step: isize) {
        self.follows_field = true;
        let (hidden, scopes) = (self.hidden_ids(), self.scopes());
        match &mut self.dialog {
            None => {}
            Some(Dialog::Settings(form)) => return form.move_by(step),
            Some(Dialog::HiddenHosts(cursor)) => return cursor.move_by(&hidden, step),
            Some(Dialog::PickHost(cursor)) => return cursor.move_by(&scopes, step),
            Some(_) => return,
        }
        match self.pane {
            Pane::Hosts => {
                let rows = self.host_ids();
                self.hosts.move_by(&rows, step);
            }
            Pane::Tunnels => {
                let rows = self.tunnel_ids();
                self.tunnels.move_by(&rows, step);
            }
            Pane::Ports if self.tab == Tab::Server => {
                let rows = self.port_ids();
                self.ports.move_by(&rows, step);
            }
            Pane::Ports => {
                let rows = self.local_port_ids();
                self.local_ports.move_by(&rows, step);
            }
            Pane::All => {
                let rows = self.all_tunnel_ids();
                self.all.move_by(&rows, step);
            }
        }
    }

    fn next_pane(&mut self, step: isize) {
        let mut panes = vec![Pane::Hosts];
        if self.opened.is_some() {
            if !self.tunnel_ids().is_empty() {
                panes.push(Pane::Tunnels);
            }
            panes.push(Pane::Ports);
        }
        let here = panes.iter().position(|pane| *pane == self.pane);
        let next = (here.unwrap_or(0) as isize + step).rem_euclid(panes.len() as isize);
        self.go_to(panes[next as usize]);
    }

    fn go_to(&mut self, pane: Pane) {
        self.pane = pane;
        match pane {
            Pane::Hosts => {
                // The list starts from the host that is shown.
                if self.opened.is_some() {
                    self.hosts.selected = self.opened.clone();
                }
                let rows = self.host_ids();
                self.hosts.enter(&rows);
            }
            Pane::Tunnels => {
                let rows = self.tunnel_ids();
                self.tunnels.enter(&rows);
            }
            Pane::Ports if self.tab == Tab::Server => {
                let rows = self.port_ids();
                self.ports.enter(&rows);
            }
            Pane::Ports => {
                let rows = self.local_port_ids();
                self.local_ports.enter(&rows);
            }
            Pane::All => {
                let rows = self.all_tunnel_ids();
                self.all.enter(&rows);
            }
        }
    }

    /// Back to where the user was, if that is still there.
    fn leave_all(&mut self) {
        let is_there = match self.before_all {
            Pane::Tunnels => !self.tunnel_ids().is_empty(),
            Pane::Ports => self.opened.is_some(),
            Pane::Hosts | Pane::All => true,
        };
        let back = match (is_there, self.opened.is_some()) {
            (true, _) => self.before_all,
            (false, true) => Pane::Ports,
            (false, false) => Pane::Hosts,
        };
        self.all_filter = Filter::default();
        self.go_to(back);
    }

    /// The first match is selected, so that enter works on it next.
    fn filter_changed(&mut self) {
        match self.pane {
            Pane::Hosts => {
                let rows = self.host_ids();
                self.hosts.follow(&rows);
                self.hosts.enter(&rows);
            }
            Pane::All => {
                let rows = self.all_tunnel_ids();
                self.all.follow(&rows);
                self.all.enter(&rows);
            }
            Pane::Tunnels | Pane::Ports if self.tab == Tab::Server => {
                let rows = self.port_ids();
                self.ports.follow(&rows);
                self.ports.enter(&rows);
            }
            Pane::Tunnels | Pane::Ports => {
                let rows = self.local_port_ids();
                self.local_ports.follow(&rows);
                self.local_ports.enter(&rows);
            }
        }
    }

    fn scroll_by(&mut self, lines: isize) {
        self.scroll = self.scroll.saturating_add_signed(lines);
        self.follows_field = false;
    }

    fn edit(&mut self, edit: Edit) {
        self.follows_field = true;
        match &mut self.dialog {
            None => {}
            Some(Dialog::Port(form)) => return form.edit(edit),
            Some(Dialog::Settings(form)) => return form.edit(edit),
            Some(_) => return,
        }
        let filter = self.filter();
        if !filter.typing {
            return;
        }
        match edit {
            // No name is longer than what the lists can show.
            Edit::Type(c) if filter.text.chars().count() < 60 => filter.text.push(c),
            Edit::Type(_) => {}
            Edit::Erase => drop(filter.text.pop()),
            Edit::Empty => filter.text.clear(),
        }
        self.filter_changed();
    }

    fn pick_port(&self, host_id: HostId, tab: Tab, port: &PortId) -> Option<Dialog> {
        let state = self.state.as_ref()?;
        let host = lists::host(state, &host_id)?;
        let scan = match tab {
            Tab::Server => &host.scan,
            Tab::ThisMachine => &state.local_scan,
        };
        let (_, port) = (lists::ports(scan, "").into_iter()).find(|(id, _)| id == port)?;
        let (program, number) = (port.program.as_ref(), port.port);
        let form = match tab {
            Tab::Server => {
                let texts = words::pick_port(program, number);
                PortForm::new(Goal::Forward(host_id), texts, number, number)
            }
            Tab::ThisMachine => {
                let texts = words::tunnels::pick_server_port(host, program, number);
                PortForm::new(Goal::Expose(host_id), texts, number, number)
            }
        };
        Some(Dialog::Port(form))
    }

    fn by_number(&self, host_id: HostId, tab: Tab) -> Option<Dialog> {
        let host = lists::host(self.state.as_ref()?, &host_id)?;
        let (goal, texts): (fn(HostId) -> Goal, _) = match tab {
            Tab::Server => (Goal::Forward, words::by_number(host)),
            Tab::ThisMachine => (Goal::Expose, words::tunnels::expose_by_number(host)),
        };
        Some(Dialog::Port(PortForm::by_number(goal(host_id), texts)))
    }

    fn change_port(&mut self, tunnel: Subject) -> Option<Dialog> {
        if !self.still(|state| tunnel.changed(state)) {
            return None;
        }
        let state = self.state.as_ref()?;
        let now = state.tunnels.iter().find(|it| it.id == tunnel.id)?;
        let (title, text, port) = words::tunnels::change_port(state, now);
        let is_warning = title.starts_with('!');
        let form = PortForm::new(Goal::Change(tunnel), (title, text), 1, port);
        Some(Dialog::Port(match is_warning {
            true => form.warning(),
            false => form,
        }))
    }

    fn submit(&mut self, now: Instant) -> Vec<Effect> {
        let Some(state) = &self.state else {
            return vec![];
        };
        let action = match &mut self.dialog {
            Some(Dialog::Settings(form)) => form.submit(),
            Some(Dialog::Port(form)) => match form.submit(state, now) {
                None => None,
                Some(Next::Ask(question)) => {
                    self.open_dialog(Dialog::Anyone(question));
                    None
                }
                Some(Next::Send(action)) => {
                    self.dialog = None;
                    Some(action)
                }
            },
            _ => None,
        };
        action.map_or_else(Vec::new, |action| self.send(action))
    }
}

/// The page of macOS where the user can allow the local network. The menu bar app opens the same.
const NETWORK_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork";

/// A pasted text without the line break at its end. `None` when it has another one, or anything
/// else that is a key and no letter.
pub fn one_line(text: &str) -> Option<&str> {
    let line = text.trim_end_matches(['\r', '\n']);
    (!line.contains(|c: char| c.is_control() && c != '\t')).then_some(line)
}

/// The question that follows when a new tunnel could not open, beside the list where it came from.
fn question_after<'a>(
    state: &State,
    action: &'a Action,
    error: &Error,
    now: Instant,
) -> Option<(&'a HostId, Tab, Dialog)> {
    match (action, error) {
        (
            Action::Forward {
                host_id,
                server_port,
                local_port,
            },
            Error::Refused {
                reason,
                tunnel_id: None,
            },
        ) => {
            let (title, text, free) =
                words::other_port(reason, *local_port, *server_port, host_id, state)?;
            let goal = Goal::Forward(host_id.clone());
            let form = PortForm::new(goal, (title, text), *server_port, free);
            let dialog = Dialog::Port(form.warning().by_itself(now));
            Some((host_id, Tab::Server, dialog))
        }
        (
            Action::Expose {
                host_id,
                local_port,
                server_port,
                ..
            },
            Error::Closed {
                reason,
                tunnel_id: None,
            },
        ) => {
            // The list may still show the one from before. The notice says what happened.
            if *reason == ClosedReason::ProgramChanged {
                return None;
            }
            let ports = (*local_port, *server_port);
            let question = Anyone::new(state, host_id.clone(), ports, Some(reason.clone()));
            Some((host_id, Tab::ThisMachine, Dialog::Anyone(question)))
        }
        _ => None,
    }
}
