//! A box over the panes that has the keys. When its text does not fit, a part of it shows, and
//! its keys always do.

use super::keys::{self, Hint};
use super::{First, window};
use crate::proto::prompt::{Prompt, Question};
use crate::proto::state::{Connection, Host};
use crate::proto::{HostId, State};
use crate::tui::add_host::{AddForm, FIELDS};
use crate::tui::app::{App, Dialog, Number, PortForm};
use crate::tui::login::LoginForm;
use crate::tui::text::{cut_start, width as cells};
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
    /// The line with the field that has the keys, and the last one of what is wrong with it.
    field: Option<(usize, usize)>,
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
            field: None,
        }
    }

    fn centered(most: usize, wide: usize, title: String) -> Self {
        let width = most.min(wide.saturating_sub(2));
        Self::new((wide - width) / 2, width, title)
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
        if let Some((_, last)) = &mut self.field {
            *last = self.lines.len() - 1;
        }
    }

    fn blank(&mut self) {
        self.lines.push(DialogLine::Blank);
    }

    fn field(&mut self, label: &str, value: &str, width: usize, has_keys: bool) {
        if has_keys {
            self.field = Some((self.lines.len(), self.lines.len()));
        }
        let width = width.min(self.room().saturating_sub(cells(label) + 1));
        self.lines.push(DialogLine::Field {
            label: label.into(),
            // The end is where the next letter goes, and one cell shows that.
            value: cut_start(value, width.saturating_sub(2)),
            width,
        });
    }

    fn fit(mut self, app: &App, high: usize, first: &mut First) -> DialogBox {
        let mut hints = keys::of(app).hints;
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
        first.dialog = window(first.dialog, field.map(|it| it.1), self.lines.len(), room);
        first.dialog = window(first.dialog, field.map(|it| it.0), self.lines.len(), room);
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
        pane if pane == 0 || pane == wide => Content::centered(50, wide, title),
        pane => Content::new(left + 1, pane.saturating_sub(2), title),
    };
    let state = app.state.as_ref()?;
    let host = |id: &HostId| lists::host(state, id);
    let content = match app.dialog.as_ref()? {
        Dialog::Port(form) => port(form, beside(form.title.clone())),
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
    };
    Some(content.fit(app, high, first))
}

fn port(form: &PortForm, mut content: Content) -> Content {
    content.is_warning = form.is_warning;
    // Under the tunnels when there are few of them, as the design has it.
    content.y = Some(match form.is_warning || form.server.is_some() {
        true => 7,
        false => 8,
    });
    content.text(&form.text);
    content.blank();
    let mut field = |label: &str, number: &Number, has_keys| {
        content.field(label, &number.text, 9, has_keys);
    };
    match &form.server {
        None => field("Local port", &form.local, true),
        Some(server) => {
            let sign = |has_keys| if has_keys { ">" } else { " " };
            let label = format!("{} Port on the server   ", sign(!form.on_local));
            field(&label, server, !form.on_local);
            let label = format!("{} Port on this machine ", sign(form.on_local));
            field(&label, &form.local, form.on_local);
        }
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
