//! A box over the panes that has the keys. When its text does not fit, a part of it shows, and
//! its keys always do.

use super::keys::{self, Hint};
use super::{First, Layout, window};
use crate::proto::prompt::{Prompt, Question};
use crate::proto::state::{Connection, Host};
use crate::proto::{HostId, State};
use crate::tui::add_host::{AddForm, FIELDS};
use crate::tui::app::{App, Cursor, Dialog, Pane};
use crate::tui::form::{Goal, Number, PortForm};
use crate::tui::login::LoginForm;
use crate::tui::settings::{Row, SettingsForm};
use crate::tui::subject::Anyone;
use crate::tui::text::{cut_middle, cut_start, width as cells};
use crate::tui::words::ask;
use crate::tui::{lists, text, words};

/// With less room a question could not be read.
pub(super) const MIN_SIZE: (u16, u16) = (40, 8);

#[derive(Debug, Clone, PartialEq)]
pub struct DialogBox {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub title: String,
    pub is_warning: bool,
    /// The ones on the screen.
    pub lines: Vec<DialogLine>,
    /// How many are out of sight.
    pub above: usize,
    pub below: usize,
    /// The field or row that the keys are for is on the screen, if there is one.
    pub shows_field: bool,
    pub keys: Vec<Vec<Hint>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogLine {
    Text(String),
    /// What the text is about: a quote, a fingerprint, a command.
    Strong(String),
    Blank,
    Field {
        label: String,
        value: String,
        width: usize,
    },
    Problem(String),
    /// Keys and signs, beside each other when there is room.
    Help {
        left: Option<words::help::Line>,
        right: Option<words::help::Line>,
    },
    /// Of a list in the dialog.
    Row {
        text: String,
        value: String,
        current: bool,
    },
}

impl DialogLine {
    /// The columns of a row, up to the end of its value.
    pub const ROW: usize = 48;
}

/// A dialog before anybody knows how much of it fits.
struct Content {
    x: usize,
    /// In the middle of the screen when missing.
    y: Option<usize>,
    width: usize,
    title: String,
    is_warning: bool,
    lines: Vec<DialogLine>,
    layout: Layout,
    field: Option<Focus>,
}

/// What the keys are for.
#[derive(Clone, Copy)]
struct Focus {
    /// Its line.
    at: usize,
    /// The lines that belong to it: what it is about, and what is wrong with it.
    first: usize,
    last: usize,
}

impl Focus {
    fn on(line: usize) -> Self {
        Self {
            at: line,
            first: line,
            last: line,
        }
    }
}

impl Content {
    fn new(x: usize, width: usize, title: String) -> Self {
        Self {
            x,
            y: None,
            width,
            title,
            is_warning: false,
            lines: vec![],
            layout: Layout::TwoPanes,
            field: None,
        }
    }

    fn centered(most: usize, wide: usize, title: String) -> Self {
        let width = most.min(wide.saturating_sub(2));
        Self::new((wide - width) / 2, width, title)
    }

    fn title_room(&self) -> usize {
        self.width.saturating_sub(6)
    }

    /// The columns for text.
    fn room(&self) -> usize {
        self.width.saturating_sub(4)
    }

    fn wrapped(&mut self, text: &str, line: fn(String) -> DialogLine) {
        let lines = text::wrap(text, self.room());
        self.lines.extend(lines.into_iter().map(line));
    }

    fn text(&mut self, text: &str) {
        self.wrapped(text, DialogLine::Text);
    }

    fn strong(&mut self, text: &str) {
        self.wrapped(text, DialogLine::Strong);
    }

    /// About the field with the keys, if it comes after it.
    fn problem(&mut self, text: Option<&str>) {
        let Some(text) = text else { return };
        self.wrapped(text, DialogLine::Problem);
        if let Some(field) = &mut self.field {
            field.last = self.lines.len() - 1;
        }
    }

    fn blank(&mut self) {
        self.lines.push(DialogLine::Blank);
    }

    /// The current one stays in sight.
    fn row(&mut self, text: &str, value: &str, current: bool) {
        if current {
            self.field = Some(Focus::on(self.lines.len()));
        }
        let room = match value.is_empty() {
            true => self.room(),
            false => self.room().min(DialogLine::ROW) - cells(value) - 1,
        };
        self.lines.push(DialogLine::Row {
            text: cut_middle(text, room.saturating_sub(2)),
            value: value.into(),
            current,
        });
    }

    fn field(&mut self, label: &str, value: &str, width: usize, has_keys: bool) {
        if has_keys {
            self.field = Some(Focus::on(self.lines.len()));
        }
        let width = width.min(self.room().saturating_sub(cells(label) + 1));
        self.lines.push(DialogLine::Field {
            label: label.into(),
            // The end is where the next letter goes, and one cell shows that.
            value: cut_start(value, width.saturating_sub(2)),
            width,
        });
    }

    /// A title that does not fit is there as text too: it can be what the question is about.
    fn name_all_of_title(&mut self) {
        if cells(&self.title) <= self.title_room() {
            return;
        }
        let title = text::wrap(&self.title, self.room());
        let added = title.len();
        self.lines
            .splice(0..0, title.into_iter().map(DialogLine::Strong));
        if let Some(field) = &mut self.field {
            field.at += added;
            field.first += added;
            field.last += added;
        }
    }

    fn fit(mut self, app: &App, high: usize, first: &mut First) -> DialogBox {
        self.name_all_of_title();
        let mut hints = keys::of(app, self.layout).hints;
        let mut keys = keys::rows(hints.clone(), self.width.saturating_sub(2));
        let fits = |keys: usize| (high.saturating_sub(keys + 2)).max(1);
        if self.lines.len() > fits(keys.len()) {
            // Room above the keys, which is not there now.
            self.lines.pop_if(|line| *line == DialogLine::Blank);
        }
        if self.lines.len() > fits(keys.len()) {
            hints.push(keys::scroll());
            keys = keys::rows(hints, self.width.saturating_sub(2));
        }
        let room = fits(keys.len());
        let field = self.field.filter(|_| app.follows_field);
        first.dialog = window(
            first.dialog,
            field.map(|it| it.last),
            self.lines.len(),
            room,
        );
        first.dialog = window(
            first.dialog,
            field.map(|it| it.first),
            self.lines.len(),
            room,
        );
        let end = first.dialog + room;
        let shown = first.dialog..end;
        let shows_field = (self.field)
            .is_none_or(|field| shown.contains(&field.first) && shown.contains(&field.at));
        let below = self.lines.len().saturating_sub(first.dialog + room);
        self.lines.truncate(first.dialog + room);
        self.lines.drain(..first.dialog);
        let height = self.lines.len() + keys.len() + 2;
        let middle = high.saturating_sub(2 + height) / 2;
        DialogBox {
            x: self.x,
            y: (self.y.unwrap_or(middle)).min(high.saturating_sub(height)),
            width: self.width,
            title: self.title,
            is_warning: self.is_warning,
            lines: self.lines,
            above: first.dialog,
            below,
            shows_field,
            keys,
        }
    }
}

/// `left` is where the pane of the open host starts, or the width of the screen without one.
pub(super) fn build(
    app: &App,
    left: usize,
    (wide, high): (u16, u16),
    first: &mut First,
) -> Option<DialogBox> {
    let (wide, high) = (usize::from(wide), usize::from(high));
    // Inside the pane, where its list stays in sight.
    let beside = |title: String| match wide - left {
        0 => Content::centered(50, wide, title),
        pane => Content::new(left + 1, pane.saturating_sub(2), title),
    };
    let state = app.state.as_ref()?;
    let host = |id: &HostId| lists::host(state, id);
    let mut content = match app.dialog.as_ref()? {
        Dialog::Port(form) => {
            let id = match &form.goal {
                Goal::Forward(id) | Goal::Expose(id) => id,
                Goal::Change(tunnel) => &tunnel.host_id,
            };
            // The host behind it says it too, when it is that one and has room, or the text of
            // another server port does.
            let is_alone = wide < super::MIN_SIZE.0.into() || high < super::MIN_SIZE.1.into();
            let is_behind = left < wide && app.opened.as_ref() == Some(id);
            let is_said = match &form.goal {
                Goal::Change(tunnel) => !tunnel.is_forward && !form.is_warning,
                Goal::Forward(_) | Goal::Expose(_) => false,
            };
            let name = host(id).filter(|_| is_alone || !(is_behind || is_said));
            let name = name.map(|host| host.name.as_str());
            port(form, name, beside(form.title.clone()))
        }
        Dialog::Anyone(question) => anyone(state, question, beside),
        Dialog::Forget(tunnel) => {
            let (title, text) = words::tunnels::forget(state, tunnel);
            yes_or_no(beside(title), &text)
        }
        Dialog::Settings(form) => settings(state, form, wide),
        Dialog::HiddenHosts(cursor) => hidden_hosts(state, cursor, wide),
        Dialog::PickHost(cursor) => pick_host(state, cursor, wide),
        Dialog::StopAll { is_sent } => stop_all(state, *is_sent, wide),
        Dialog::Disconnect(id) => {
            let (title, text) = words::disconnect(host(id)?, lists::tunnels(state, id).len());
            yes_or_no(beside(title), &text)
        }
        Dialog::RemoveHost(id) => {
            let tunnels = state.tunnels.iter().filter(|it| it.host_id == *id).count();
            yes_or_no(beside(ask::remove_title(host(id)?)), &ask::remove(tunnels))
        }
        Dialog::Login(form) => login(state, form, wide),
        Dialog::KeyChanged { host_id, is_copied } => key_changed(host(host_id)?, *is_copied, wide)?,
        Dialog::AddHost(form) => add_host(form, wide),
        Dialog::Help => help(app, state, wide),
    };
    content.layout = Layout::of(wide);
    // It says why nothing happened, below the text that was not read.
    let is_said = |line: &DialogLine| matches!(line, DialogLine::Problem(_));
    if app.is_too_early && !content.lines.iter().any(is_said) {
        content.problem(Some(ask::TOO_EARLY));
        content.blank();
    }
    if app.pane == Pane::All {
        content.y = None;
    } else if content.layout.is_tiny() {
        content.y = content.y.map(|y| y.min(7));
    }
    Some(content.fit(app, high, first))
}

fn anyone(state: &State, question: &Anyone, beside: impl Fn(String) -> Content) -> Content {
    let mut content = beside(String::new());
    content.title = words::tunnels::anyone_title(question, content.title_room());
    yes_or_no(content, &words::tunnels::anyone(state, question))
}

/// The keys of the list behind it, from the same place that gives them to the keyboard, so it
/// never names one that does nothing.
fn help(app: &App, state: &State, wide: usize) -> Content {
    use words::help as say;
    /// The columns of the design.
    const TWO: usize = 74;
    let mut content = Content::centered(TWO, wide, say::TITLE.into());
    let set = keys::of_pane(app, state, Layout::of(wide));
    let mut keys = vec![say::Line::Heading(say::pane(app.pane, app.tab))];
    let named = set.hints.iter().chain(&set.more);
    keys.extend(
        named
            .filter(|hint| !hint.label.is_empty() && hint.key != "?")
            .map(|hint| say::Line::Sign(hint.key, hint.label)),
    );
    let mut signs = vec![say::Line::Heading(say::SIGNS)];
    signs.extend(say::signs().map(|(sign, text)| say::Line::Sign(sign, text)));
    if content.width == TWO {
        let rows = keys.len().max(signs.len());
        let mut signs = signs.into_iter();
        let mut keys = keys.into_iter();
        for _ in 0..rows {
            content.lines.push(DialogLine::Help {
                left: keys.next(),
                right: signs.next(),
            });
        }
    } else {
        let line = |left| DialogLine::Help {
            left: Some(left),
            right: None,
        };
        content.lines.extend(keys.into_iter().map(line));
        content.blank();
        content.lines.extend(signs.into_iter().map(line));
    }
    content.blank();
    content
}

/// The columns of the design.
const SETTINGS: usize = 58;

fn settings(state: &State, form: &SettingsForm, wide: usize) -> Content {
    use words::settings as say;
    let mut content = Content::centered(SETTINGS, wide, say::TITLE.into());
    content.y = Some(4);
    let settings = &state.settings;
    for row in Row::ALL {
        let is_on = form.on == row;
        match (row, &form.time) {
            (Row::ScanTime, Some(time)) => {
                content.field(&format!("> {}", say::NEW_TIME), &time.text, 9, true);
                content.problem(form.problem.as_deref());
            }
            (Row::ScanTime, None) => {
                let room = content.room().min(DialogLine::ROW);
                let time = say::scan_time(settings, room);
                content.row(say::SCAN, &time, is_on);
            }
            (Row::Reconnect, _) => content.row(say::RECONNECT, say::reconnect(settings), is_on),
            (Row::HiddenHosts, _) => {
                let number = lists::hidden(state).count().to_string();
                content.row(say::HIDDEN, &number, is_on);
            }
        }
    }
    content.blank();
    let about = match form.on {
        Row::ScanTime => (form.time.is_some() && form.problem.is_none()).then_some(say::TIMES),
        Row::Reconnect => Some(say::FOR_NEW_ONES),
        Row::HiddenHosts => (lists::hidden(state).next().is_none()).then_some(say::NONE_HIDDEN),
    };
    if let Some(about) = about {
        content.text(about);
        content.blank();
    }
    if form.time.is_none()
        && let Some(problem) = &form.problem
    {
        // Not about the row with the keys, which stays in sight.
        content.wrapped(problem, DialogLine::Problem);
        content.blank();
    } else if let Some(problem) = state.settings_file_problem {
        content.text(&words::settings_file(problem));
        content.blank();
    }
    content
}

fn hidden_hosts(state: &State, cursor: &Cursor<HostId>, wide: usize) -> Content {
    let mut content = Content::centered(SETTINGS, wide, words::settings::HIDDEN.into());
    content.y = Some(4);
    for host in lists::hidden(state) {
        let is_on = cursor.selected.as_ref() == Some(&host.id);
        content.row(host.name.as_str(), "", is_on);
    }
    content.blank();
    content
}

fn pick_host(state: &State, cursor: &Cursor<Option<HostId>>, wide: usize) -> Content {
    let mut content = Content::centered(SETTINGS, wide, words::tunnels::PICK_HOST.into());
    content.y = Some(4);
    let all = cursor.selected == Some(None);
    content.row(words::tunnels::ALL_HOSTS, "", all);
    for host in lists::hosts_with_tunnels(state) {
        let is_on = cursor.selected.as_ref() == Some(&Some(host.id.clone()));
        content.row(host.name.as_str(), "", is_on);
    }
    content.blank();
    content
}

fn stop_all(state: &State, is_sent: bool, wide: usize) -> Content {
    let (title, text) = match is_sent {
        true => (
            words::tunnels::STOPPING_TITLE.into(),
            words::tunnels::STOPPING.into(),
        ),
        false => words::tunnels::stop_all(state),
    };
    let mut content = Content::centered(SETTINGS, wide, title);
    content.is_warning = !is_sent;
    content.text(&text);
    content.blank();
    content
}

fn port(form: &PortForm, host: Option<&str>, mut content: Content) -> Content {
    content.is_warning = form.is_warning;
    // Under the tunnels when there are few of them, as the design has it.
    content.y = Some(match form.is_warning || form.program.is_some() {
        true => 7,
        false => 8,
    });
    content.text(&form.text);
    content.blank();
    let start = content.lines.len();
    if let Some(host) = host {
        let label = "Host ";
        let room = content.room().saturating_sub(cells(label));
        content.text(&format!("{label}{}", cut_middle(host, room)));
    }
    let mut field = |label: &str, number: &Number, has_keys| {
        content.field(label, &number.text, 9, has_keys);
    };
    let label = match form.picks_local() {
        true => "Local port",
        false => "Server port",
    };
    match &form.program {
        None => field(label, &form.port, true),
        Some(program) => {
            let sign = |has_keys| if has_keys { ">" } else { " " };
            let places = ["Port on the server   ", "Port on this machine "];
            let (from, to) = match form.goal {
                Goal::Expose(_) => (places[1], places[0]),
                _ => (places[0], places[1]),
            };
            let from = format!("{} {from}", sign(!form.on_port));
            field(&from, program, !form.on_port);
            field(
                &format!("{} {to}", sign(form.on_port)),
                &form.port,
                form.on_port,
            );
        }
    }
    if let Some(field) = content.field.as_mut().filter(|_| host.is_some()) {
        field.first = start;
    }
    content.problem(form.problem.as_deref());
    content.blank();
    content
}

fn yes_or_no(mut content: Content, text: &str) -> Content {
    content.y = Some(8);
    content.is_warning = true;
    content.text(text);
    content.blank();
    content
}

/// The widest of the design.
const WIDE: usize = 64;

/// Nothing here says what the user has typed, or how much.
fn login(state: &State, form: &LoginForm, wide: usize) -> Content {
    let prompt = &form.prompt;
    let host = lists::host(state, &prompt.host_id);
    let name = host.map_or(prompt.login_host.as_str(), |host| host.name.as_str());
    let question = ask::question(prompt, name);
    let title = match &question {
        Some(ask) => ask.title.clone(),
        None => ask::new_key_title(prompt),
    };
    let mut content = Content::centered(WIDE, wide, title);
    if form.is_sent {
        content.text(&ask::sent(
            prompt,
            host.and_then(|host| host.touch_key.as_ref()),
        ));
        content.blank();
        return content;
    }
    let Some(ask) = question else {
        new_host_key(prompt, name, &mut content);
        for problem in form.problems() {
            content.problem(Some(problem));
            content.blank();
        }
        return content;
    };
    content.text(&ask.text);
    ask.quote.iter().for_each(|line| content.strong(line));
    content.blank();
    content.field(ask.field, "", 32, true);
    form.problems()
        .for_each(|problem| content.problem(Some(problem)));
    content.problem(prompt.wrong_answer.then_some(ask.wrong));
    content.text(ask::NOTHING_SHOWS);
    content.blank();
    if !ask.warning.is_empty() {
        content.text(&ask.warning);
        content.blank();
    }
    content
}

fn new_host_key(prompt: &Prompt, name: &str, content: &mut Content) {
    let Question::NewHostKey {
        address,
        key_type,
        fingerprint,
        known_hosts_file,
    } = &prompt.question
    else {
        return;
    };
    content.is_warning = true;
    let [before, after] = ask::new_key(prompt, name, address, known_hosts_file);
    content.text(&before);
    content.blank();
    content.text(&format!("{} fingerprint", key_type.as_str()));
    content.strong(fingerprint.as_str());
    content.blank();
    content.text(&after);
    content.blank();
}

fn key_changed(host: &Host, is_copied: bool, wide: usize) -> Option<Content> {
    let Connection::HostKeyChanged {
        saved_fingerprint,
        fingerprint,
        remove_command,
        jump_host,
        ..
    } = &host.connection
    else {
        return None;
    };
    let jump_host = jump_host.as_ref();
    let title = ask::key_changed_title(jump_host.unwrap_or(&host.name), wide < WIDE + 2);
    let mut content = Content::centered(WIDE, wide, title);
    content.is_warning = true;
    content.text(&ask::key_changed(&host.name, jump_host));
    content.blank();
    content.text("Saved fingerprint");
    match saved_fingerprint {
        Some(saved) => content.strong(saved.as_str()),
        None => content.text(ask::NO_SAVED_KEY),
    }
    content.text("Fingerprint now");
    content.strong(fingerprint.as_str());
    content.blank();
    content.text(ask::REMOVE_KEY);
    content.strong(remove_command.as_str());
    content.blank();
    if is_copied {
        content.text(ask::COPIED);
        content.blank();
    }
    Some(content)
}

fn add_host(form: &AddForm, wide: usize) -> Content {
    let mut content = Content::centered(58, wide, "Add a host".into());
    content.text(ask::ADD_HOST);
    content.blank();
    for (place, field) in FIELDS.into_iter().enumerate() {
        let sign = if place == form.on { ">" } else { " " };
        let label = format!("{sign} {:16}", ask::field(field));
        let width = match field {
            crate::proto::reply::Field::Port => 8,
            _ => 30,
        };
        content.field(&label, form.text(place), width, place == form.on);
    }
    content.problem(form.problem.as_deref());
    content.text(match form.is_sent {
        true => ask::ADDING,
        false => ask::MAY_STAY_EMPTY,
    });
    content.blank();
    content
}
