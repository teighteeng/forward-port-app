//! Everything the terminal screen knows, and what happens to it. Nothing here draws, reads keys
//! or talks to the daemon: what has to be done comes back as an [`Effect`].

use std::fmt;
use std::time::{Duration, Instant};

use super::add_host::AddForm;
use super::lists::{self, PortId};
use super::login::LoginForm;
use super::seen::Seen;
use super::view::View;
use super::words::{self, Down, Notice, ask};
use crate::proto::reply::Error;
use crate::proto::state::{Connection, Host};
use crate::proto::{
    Action, ActionId, Answer, ClientId, HostId, Outcome, Prompt, PromptId, Secret, State, TunnelId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Hosts,
    Tunnels,
    /// Also the message that takes the place of the ports.
    Ports,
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

    /// After the rows have changed.
    fn follow(&mut self, rows: &[T]) {
        match self.index(rows) {
            Some(place) => self.place = place,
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

/// What a key does to a field.
#[derive(Clone, Copy)]
enum Edit {
    Type(char),
    Erase,
    Empty,
}

/// A field for a port number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Number {
    pub text: String,
    /// A suggestion: the first digit replaces it.
    suggested: bool,
}

impl Number {
    fn suggest(port: u16) -> Self {
        Self {
            text: port.to_string(),
            suggested: true,
        }
    }

    fn empty() -> Self {
        Self {
            text: String::new(),
            suggested: true,
        }
    }

    fn push(&mut self, c: char) {
        if !c.is_ascii_digit() {
            return;
        }
        if std::mem::take(&mut self.suggested) {
            self.text.clear();
        }
        // More than 65535 has: a port that is too high gets its message.
        if self.text.len() < 6 {
            self.text.push(c);
        }
    }

    fn edit(&mut self, edit: Edit) {
        match edit {
            Edit::Type(c) => return self.push(c),
            Edit::Erase => drop(self.text.pop()),
            Edit::Empty => self.text.clear(),
        }
        self.suggested = false;
    }

    fn port(&self) -> Option<u16> {
        self.text.parse().ok().filter(|&port| port > 0)
    }
}

/// Forward a port of this host, on a local port that the user picks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortForm {
    pub host_id: HostId,
    pub title: String,
    pub text: String,
    /// It asks because another port did not work.
    pub is_warning: bool,
    /// Missing when the port of the server is known.
    pub server: Option<Number>,
    server_port: u16,
    pub local: Number,
    /// When it opened without a key of the user, see [`TOO_SOON`].
    opened_by_itself: Option<Instant>,
    /// Which of the two gets the keys.
    pub on_local: bool,
    pub problem: Option<String>,
}

impl PortForm {
    fn field(&mut self) -> &mut Number {
        match &mut self.server {
            Some(server) if !self.on_local => server,
            _ => &mut self.local,
        }
    }

    fn edit(&mut self, change: impl FnOnce(&mut Number)) {
        self.problem = None;
        change(self.field());
        // The same port on both sides, until the user wants another one here.
        if let Some(server) = self.server.as_ref().filter(|_| !self.on_local)
            && self.local.suggested
        {
            self.local.text = server.text.clone();
        }
    }

    fn action(&self) -> Option<Action> {
        Some(Action::Forward {
            host_id: self.host_id.clone(),
            server_port: match &self.server {
                Some(server) => server.port()?,
                None => self.server_port,
            },
            local_port: self.local.port()?,
        })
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
}

impl Dialog {
    /// The host that it is only open for.
    fn host_id(&self) -> Option<&HostId> {
        match self {
            Self::Disconnect(id) | Self::RemoveHost(id) => Some(id),
            _ => None,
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

/// An enter this soon after a dialog opened by itself was meant for what was there before.
const TOO_SOON: Duration = Duration::from_secs(1);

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
    FocusPorts,
    OpenHost(HostId),
    Send(Action),
    /// Asks first if tunnels stop with it.
    Disconnect(HostId),
    /// The answer to that question.
    DisconnectNow(HostId),
    AddHost,
    /// Asks first.
    RemoveHost(HostId),
    /// The answer to that question.
    RemoveHostNow(HostId),
    /// Show what is wrong with its host key.
    ShowKeyChange(HostId),
    /// Put the command for that host into the clipboard.
    CopyRemoveCommand,
    /// The user has seen that the list or dialog they used is gone.
    Continue,
    /// Ask for the local port.
    PickPort(HostId, PortId),
    /// Ask for both ports.
    ByNumber(HostId),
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
    pub ports: Cursor<PortId>,
    pub port_filter: Filter,
    pub dialog: Option<Dialog>,
    /// The first line of its text that is on the screen, see [`App::drawn`].
    pub scroll: usize,
    /// So many lines of it are.
    page: usize,
    seen: Seen,
    /// The field with the keys stays in sight, until the user moves the text.
    pub follows_field: bool,
    /// Questions of logins that wait until nothing else has the keys. At most one per action.
    waiting: Vec<Prompt>,
    /// Until the next key.
    pub notice: Option<Notice>,
    /// The list or dialog that had the keys is gone. The next keys were meant for it, so none
    /// does anything until the user presses enter.
    pub interrupted: bool,
    /// The host, or none, that the daemon was told is on the screen. Missing before that.
    told: Option<Option<HostId>>,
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
            ports: Cursor::default(),
            port_filter: Filter::default(),
            dialog: None,
            scroll: 0,
            page: 0,
            seen: Seen::default(),
            follows_field: true,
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
        self.state = Some(state);
        if is_first && std::mem::take(&mut self.was_lost) {
            self.notice = Some(Notice::new(words::STARTED_AGAIN));
        }
        if self.opened.is_some() && self.opened_host().is_none() {
            self.opened = None;
            self.port_filter = Filter::default();
            if self.pane != Pane::Hosts {
                self.dialog = None;
                self.pane = Pane::Hosts;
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
            self.ports.selected = None;
        }
        self.ports.follow(&self.port_ids());
        self.show_next_question();
        self.tell_shown_host()
    }

    fn interrupt(&mut self, text: String) {
        self.interrupted = true;
        self.notice = Some(Notice::new(text));
    }

    pub fn went_down(&mut self, down: Down) {
        if self.dialog.is_some() {
            self.interrupt(words::DIALOG_CLOSED.into());
        }
        self.interrupted |= self.filter().typing;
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
        let is_typing = self.host_filter.typing || self.port_filter.typing;
        if self.dialog.is_none() && !self.interrupted && !is_typing && !self.waiting.is_empty() {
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

    pub fn reply(&mut self, id: &ActionId, outcome: Outcome, now: Instant) {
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
        self.replied(id, outcome, was_asked, now);
        if was_asked {
            // The next keys were meant for the answer.
            self.interrupted = true;
            let ended = || Notice::new(ask::LOGIN_ENDED);
            self.notice.get_or_insert_with(ended);
        }
        self.show_next_question();
    }

    fn replied(&mut self, id: &ActionId, outcome: Outcome, was_asked: bool, now: Instant) {
        let Some(place) = self.pending.iter().position(|(ours, _)| ours == id) else {
            return;
        };
        let (_, action) = self.pending.remove(place);
        let (error, ssh_text) = match outcome {
            Outcome::Failed { error, ssh_text } => (error, ssh_text),
            Outcome::Done { host_id, .. } => {
                if matches!(action, Action::AddHost { .. }) {
                    self.host_added(host_id);
                }
                return;
            }
        };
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
                    let notice = words::failure(&action, &error, &ssh_text, state);
                    let text = notice.map_or_else(|| ask::CANNOT_ADD.into(), |notice| notice.text);
                    form.failed(text);
                }
            }
            return;
        }
        // Never in place of what the user does elsewhere, or about a host that is out of sight.
        let is_free = self.pane == Pane::Ports
            && self.dialog.is_none()
            && !self.port_filter.typing
            && !was_asked;
        if let Action::Connect { host_id } = &action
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
        if let Some(form) = other_port(state, &action, &error, now)
            && is_free
            && self.opened.as_ref() == Some(&form.host_id)
        {
            return self.open_dialog(Dialog::Port(form));
        }
        if let Some(notice) = words::failure(&action, &error, &ssh_text, state) {
            self.notice = Some(notice);
        }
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
                self.host_filter.typing = false;
                self.port_filter.typing = false;
            }
            return vec![];
        }
        self.notice = None;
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
            Command::Trust if !self.seen.is_all() => {
                self.scroll = self.seen.lines;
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
            Command::FocusPorts => self.go_to(Pane::Ports),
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
            Command::DisconnectNow(host_id) => {
                self.dialog = None;
                return self.send(Action::Disconnect { host_id });
            }
            Command::AddHost => match self.state.as_ref().and_then(|it| it.hosts_file_problem) {
                Some(problem) => self.notice = Some(Notice::new(words::hosts_file(problem))),
                None => self.open_dialog(Dialog::AddHost(AddForm::default())),
            },
            Command::RemoveHost(host_id) => self.ask_to_remove(host_id),
            Command::RemoveHostNow(host_id) => {
                self.dialog = None;
                return self.send(Action::RemoveHost { host_id });
            }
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
            Command::PickPort(host, port) => {
                let form = self.pick_port(host, &port);
                form.into_iter().for_each(|form| self.open_dialog(form));
            }
            Command::ByNumber(host) => {
                let form = self.by_number(host);
                form.into_iter().for_each(|form| self.open_dialog(form));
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
                if let Some(Dialog::Port(form)) = &mut self.dialog {
                    form.on_local = !form.on_local;
                }
            }
            Command::Submit => return self.submit(now),
            Command::Cancel => self.dialog = None,
        }
        vec![]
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
        if self.state.is_none() || self.told.as_ref() == Some(&self.opened) {
            return vec![];
        }
        self.told = Some(self.opened.clone());
        vec![Effect::Send(Action::ShowHost {
            host_id: self.opened.clone(),
            shows_list: Some(true),
        })]
    }

    fn open(&mut self, id: HostId) -> Vec<Effect> {
        let host = self
            .state
            .as_ref()
            .and_then(|state| lists::host(state, &id));
        let Some(host) = host else { return vec![] };
        // A host that failed has its own key to try again.
        let connects = host.connection == Connection::NotConnected;
        if self.opened.as_ref() != Some(&id) {
            self.opened = Some(id.clone());
            self.tunnels = Cursor::default();
            self.ports = Cursor::default();
            self.port_filter = Filter::default();
        }
        self.pane = Pane::Ports;
        let mut effects = self.tell_shown_host();
        if connects {
            effects.extend(self.send(Action::Connect { host_id: id }));
        }
        effects
    }

    fn move_by(&mut self, step: isize) {
        match self.pane {
            Pane::Hosts => {
                let rows = self.host_ids();
                self.hosts.move_by(&rows, step);
            }
            Pane::Tunnels => {
                let rows = self.tunnel_ids();
                self.tunnels.move_by(&rows, step);
            }
            Pane::Ports => {
                let rows = self.port_ids();
                self.ports.move_by(&rows, step);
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
            Pane::Ports => {
                let rows = self.port_ids();
                self.ports.enter(&rows);
            }
        }
    }

    fn filter(&mut self) -> &mut Filter {
        match self.pane {
            Pane::Hosts => &mut self.host_filter,
            Pane::Tunnels | Pane::Ports => &mut self.port_filter,
        }
    }

    /// The first match is selected, so that enter works on it next.
    fn filter_changed(&mut self) {
        if self.pane == Pane::Hosts {
            let rows = self.host_ids();
            self.hosts.follow(&rows);
            self.hosts.enter(&rows);
        } else {
            let rows = self.port_ids();
            self.ports.follow(&rows);
            self.ports.enter(&rows);
        }
    }

    fn scroll_by(&mut self, lines: isize) {
        self.scroll = self.scroll.saturating_add_signed(lines);
        self.follows_field = false;
    }

    fn edit(&mut self, edit: Edit) {
        if let Some(Dialog::Port(form)) = &mut self.dialog {
            form.edit(|number| number.edit(edit));
            return;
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

    fn pick_port(&self, host_id: HostId, port: &PortId) -> Option<Dialog> {
        let host = lists::host(self.state.as_ref()?, &host_id)?;
        let ports = lists::ports(&host.scan, "");
        let (_, port) = ports.into_iter().find(|(id, _)| id == port)?;
        let (title, text) = words::pick_port(port.program.as_ref(), port.port);
        Some(Dialog::Port(PortForm {
            host_id,
            title,
            text,
            is_warning: false,
            server: None,
            server_port: port.port,
            local: Number::suggest(port.port),
            opened_by_itself: None,
            on_local: true,
            problem: None,
        }))
    }

    fn by_number(&self, host_id: HostId) -> Option<Dialog> {
        let host = lists::host(self.state.as_ref()?, &host_id)?;
        let (title, text) = words::by_number(host);
        Some(Dialog::Port(PortForm {
            host_id,
            title,
            text,
            is_warning: false,
            server: Some(Number::empty()),
            server_port: 0,
            local: Number::empty(),
            opened_by_itself: None,
            on_local: false,
            problem: None,
        }))
    }

    fn submit(&mut self, now: Instant) -> Vec<Effect> {
        let Some(Dialog::Port(form)) = &mut self.dialog else {
            return vec![];
        };
        if (form.opened_by_itself).is_some_and(|opened| now.duration_since(opened) < TOO_SOON) {
            return vec![];
        }
        let Some(action) = form.action() else {
            form.problem = Some(words::WRONG_PORT.into());
            return vec![];
        };
        self.dialog = None;
        self.send(action)
    }
}

/// A pasted text without the line break at its end. `None` when it has another one, or anything
/// else that is a key and no letter.
pub fn one_line(text: &str) -> Option<&str> {
    let line = text.trim_end_matches(['\r', '\n']);
    (!line.contains(|c: char| c.is_control() && c != '\t')).then_some(line)
}

/// The question that follows when the local port of a new tunnel cannot be used.
fn other_port(state: &State, action: &Action, error: &Error, now: Instant) -> Option<PortForm> {
    let Action::Forward {
        host_id,
        server_port,
        local_port,
    } = action
    else {
        return None;
    };
    let Error::Refused {
        reason,
        tunnel_id: None,
    } = error
    else {
        return None;
    };
    let (title, text, free) = words::other_port(reason, *local_port, *server_port, host_id, state)?;
    Some(PortForm {
        host_id: host_id.clone(),
        title,
        text,
        is_warning: true,
        server: None,
        server_port: *server_port,
        local: Number::suggest(free),
        opened_by_itself: Some(now),
        on_local: true,
        problem: None,
    })
}
