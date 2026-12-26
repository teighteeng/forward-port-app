//! What is on the screen: from what the app knows to rows of text, without drawing. Every row
//! that does not fit is already left out here, and every line is already wrapped. Only cutting
//! a text to its column is left to the drawing, which knows the columns.

mod all;
mod detail;
mod dialog;
mod hosts;
mod keys;

use crossterm::event::KeyCode;

pub use all::{AllLine, AllPane};
pub use detail::{DetailBody, DetailPane, PortRow, Ports, TunnelRow, Tunnels};
pub use dialog::{DialogBox, DialogLine};
pub use hosts::{HostLine, HostsPane};
pub use keys::Hint;

use super::app::{App, Command, Pane};
use super::text::wrap;
use super::words::{self, Message};

/// Below this there is only a text that says so, until task 14.
pub const MIN_SIZE: (u16, u16) = (80, 24);

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub width: u16,
    pub height: u16,
    pub body: Body,
    pub dialog: Option<DialogBox>,
    /// Lines above the keys.
    pub notice: Vec<String>,
    pub notice_is_warning: bool,
    /// The keys that work now, as rows at the bottom.
    pub keys: Vec<Vec<Hint>>,
    /// These work too. The screen does not need to name them.
    pub more_keys: Vec<(KeyCode, Command)>,
    /// Letters are text, not keys.
    pub typing: bool,
    pub first: First,
}

/// The first row of each list that is on the screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct First {
    pub hosts: usize,
    pub tunnels: usize,
    pub ports: usize,
    pub local_ports: usize,
    /// Of the tunnels of all hosts, with the headings between them.
    pub all: usize,
    /// Of the text in the dialog.
    pub dialog: usize,
}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)] // there is one of them
pub enum Body {
    /// Without any box, for a terminal of any size.
    Plain(Block),
    /// One box with a message.
    Message { title: String, block: Block },
    Panes {
        hosts: HostsPane,
        detail: Option<DetailPane>,
    },
    /// The tunnels of all hosts.
    All(AllPane),
}

/// A message, wrapped, in the middle of the rows it gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Empty rows above it.
    pub top: usize,
    pub title: Vec<String>,
    pub text: Vec<String>,
    /// What ssh or a server wrote.
    pub quote: Vec<String>,
}

impl Block {
    /// The columns left and right of it.
    pub const MARGIN: usize = 3;

    fn new(message: &Message, width: usize, rows: usize) -> Self {
        let wide = width.saturating_sub(2 * Self::MARGIN);
        let narrow = wide.min(46);
        let title = wrap(&message.title, narrow);
        let text = wrap(&message.text, narrow);
        let mut quote: Vec<_> = (message.ssh_text.lines().iter())
            .flat_map(|line| wrap(line, wide))
            .collect();
        // The end of it says most.
        let room = rows.saturating_sub(title.len() + text.len() + 3);
        quote.drain(..quote.len().saturating_sub(room));
        if !quote.is_empty() {
            quote.insert(0, "ssh says:".into());
            quote.insert(0, String::new());
        }
        let height = title.len() + 1 + text.len() + quote.len();
        Self {
            top: rows.saturating_sub(height + 1) / 2,
            title,
            text,
            quote,
        }
    }
}

/// A line with the filter above a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterLine {
    pub text: String,
    /// Shows where the next letter goes.
    pub typing: bool,
}

impl FilterLine {
    fn of(filter: &super::app::Filter) -> Option<Self> {
        filter.is_on().then(|| Self {
            text: filter.text.clone(),
            typing: filter.typing,
        })
    }
}

/// The whole screen for this size.
pub fn build(app: &App, size: (u16, u16)) -> View {
    if size.0 >= MIN_SIZE.0 && size.1 >= MIN_SIZE.1 {
        return panes(app, size);
    }
    // The keys of a dialog, or of what came in its place, must not turn into others here.
    let shows_dialog = size.0 >= dialog::MIN_SIZE.0 && size.1 >= dialog::MIN_SIZE.1;
    let message = match app.dialog.is_some() && !shows_dialog {
        true => words::too_small_to_ask(size.0, size.1),
        false => words::too_small(size.0, size.1),
    };
    let block = Block::new(
        &message,
        size.0.into(),
        usize::from(size.1).saturating_sub(1),
    );
    if app.dialog.is_some() && shows_dialog {
        let set = keys::of(app);
        let mut view = View {
            body: Body::Plain(block),
            typing: set.typing,
            more_keys: set.more,
            ..empty(app, size)
        };
        view.dialog = dialog::build(app, 0, size, &mut view.first);
        return view;
    }
    let keys = match (app.interrupted, app.dialog.is_some()) {
        (true, _) => keys::of(app).hints,
        (false, true) => vec![],
        (false, false) => vec![keys::quit()],
    };
    View {
        body: Body::Plain(block),
        keys: keys::rows(keys, size.0.into()),
        dialog: None,
        ..empty(app, size)
    }
}

fn empty(app: &App, (width, height): (u16, u16)) -> View {
    View {
        width,
        height,
        body: Body::Plain(Block {
            top: 0,
            title: vec![],
            text: vec![],
            quote: vec![],
        }),
        dialog: None,
        notice: vec![],
        notice_is_warning: app.notice.as_ref().is_some_and(|notice| notice.is_warning),
        keys: vec![],
        more_keys: vec![],
        typing: false,
        first: First {
            hosts: app.hosts.first,
            tunnels: app.tunnels.first,
            ports: app.ports.first,
            local_ports: app.local_ports.first,
            all: app.all.first,
            dialog: app.scroll,
        },
    }
}

/// The normal layout, for any size: [`build`] keeps it from the sizes it was not made for.
pub fn panes(app: &App, size: (u16, u16)) -> View {
    let (wide, high) = (usize::from(size.0), usize::from(size.1));
    let mut view = empty(app, size);
    let set = keys::of(app);
    view.typing = set.typing;
    view.more_keys = set.more;
    let rows = keys::rows(set.hints, wide);
    // An open dialog shows its own keys.
    let in_dialog = app.dialog.is_some();
    view.keys = if in_dialog { vec![] } else { rows };
    view.notice = notice(app, wide);
    let below = view.keys.len().max(1) + view.notice.len();
    let high = high.saturating_sub(below);

    if app.state.is_none() {
        view.body = Body::Message {
            title: "Forward Port".into(),
            block: Block::new(&app.down.message(), wide, high.saturating_sub(2)),
        };
        return view;
    }
    if app.pane == Pane::All {
        view.body = Body::All(all::build(app, wide, high, &mut view.first));
        view.dialog = dialog::build(app, wide, size, &mut view.first);
        return view;
    }
    let left = match app.opened_host() {
        None => wide,
        // A third at 80 columns. A wide terminal has room for longer names.
        Some(_) => (wide * 28 / 80).clamp(28.min(wide), 44),
    };
    let hosts = hosts::build(app, left, high, &mut view.first);
    let detail = detail::build(app, left, wide - left, high, &mut view.first);
    view.dialog = dialog::build(app, left, size, &mut view.first);
    view.body = Body::Panes { hosts, detail };
    view
}

fn notice(app: &App, wide: usize) -> Vec<String> {
    let Some(notice) = &app.notice else {
        return vec![];
    };
    let mut lines = wrap(&notice.text, wide.saturating_sub(4));
    for line in &notice.ssh_text.lines()[notice.ssh_text.lines().len().saturating_sub(2)..] {
        lines.extend(wrap(&format!("ssh: {line}"), wide.saturating_sub(4)));
    }
    lines.truncate(6);
    lines
}

/// The first row to show, so that the selected one is on the screen and no room is left over.
fn window(first: usize, selected: Option<usize>, rows: usize, room: usize) -> usize {
    let first = first.min(rows.saturating_sub(room));
    match selected {
        Some(selected) if selected < first => selected,
        Some(selected) if selected >= first + room => selected + 1 - room,
        _ => first,
    }
}

/// Wrapped, with the sign of a warning in front of each text. A text that has no room is counted
/// and not cut in the middle of a sentence.
fn banner(texts: &[String], cells: usize, most: usize) -> Vec<(bool, String)> {
    let mut lines: Vec<(bool, String)> = Vec::new();
    for (number, text) in texts.iter().enumerate() {
        let text = wrap(text, cells);
        let is_last = number + 1 == texts.len();
        if lines.len() + text.len() + usize::from(!is_last) > most && number > 0 {
            let more = wrap(&words::more_warnings(texts.len() - number), cells);
            lines.extend(more.into_iter().take(1).map(|line| (true, line)));
            break;
        }
        let text = text.into_iter().enumerate();
        lines.extend(text.map(|(number, line)| (number == 0, line)));
    }
    lines.truncate(most);
    lines
}
