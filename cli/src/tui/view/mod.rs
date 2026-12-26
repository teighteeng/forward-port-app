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
use super::text::{cut_end, width, wrap};
use super::words::{self, Message, Status};

/// Below this there is only a text that says so.
pub const MIN_SIZE: (u16, u16) = (40, 12);

/// What fits beside each other. How many rows there are is another matter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// The list of hosts, and one host beside it.
    TwoPanes,
    /// One of them at a time.
    OnePane,
    /// Also without the columns that another line repeats.
    Tiny,
}

impl Layout {
    pub fn of(wide: usize) -> Self {
        match wide {
            80.. => Self::TwoPanes,
            50.. => Self::OnePane,
            _ => Self::Tiny,
        }
    }

    pub fn is_tiny(self) -> bool {
        self == Self::Tiny
    }
}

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
    /// One of them, or both.
    Panes {
        hosts: Option<HostsPane>,
        detail: Option<DetailPane>,
    },
    /// The tunnels of all hosts.
    All(AllPane),
}

/// A message, wrapped, in the middle of the rows it gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// The columns left of it.
    pub margin: usize,
    /// Empty rows above it.
    pub top: usize,
    pub title: Vec<String>,
    /// No blank line below the title, because there is no room for one.
    pub is_tight: bool,
    pub text: Vec<String>,
    /// What ssh or a server wrote.
    pub quote: Vec<String>,
}

impl Block {
    fn new(message: &Message, width: usize, rows: usize) -> Self {
        const MARGIN: usize = 3;
        let wide = width.saturating_sub(2 * MARGIN);
        let narrow = wide.min(46);
        let mut title = wrap(&message.title, narrow);
        title.truncate(rows);
        let mut text = wrap(&message.text, narrow);
        let mut quote: Vec<_> = (message.ssh_text.lines().iter())
            .flat_map(|line| wrap(line, wide))
            .collect();
        // The end of it says most.
        let room = rows.saturating_sub(title.len() + text.len() + 3);
        let left_out = quote.len().saturating_sub(room);
        quote.drain(..left_out);
        if !quote.is_empty() {
            let head = match left_out {
                0 => "ssh says:",
                _ => "ssh says, the last lines:",
            };
            quote.insert(0, head.into());
            quote.insert(0, String::new());
        } else if left_out > 0 {
            text.push(words::MORE_TEXT.into());
        }
        let is_tight = title.len() + 1 + text.len() > rows;
        let room = rows.saturating_sub(title.len() + usize::from(!is_tight));
        let text = shortened(text, room, narrow);
        let height = title.len() + usize::from(!is_tight) + text.len() + quote.len();
        Self {
            margin: MARGIN,
            top: rows.saturating_sub(height + 1) / 2,
            title,
            is_tight,
            text,
            quote,
        }
    }

    /// Without a frame around it, in a terminal of any size. The last row is for keys.
    fn plain(message: &Message, wide: usize, high: usize) -> Self {
        const MARGIN: usize = 2;
        let cells = wide.saturating_sub(2 * MARGIN);
        let (title, text) = (wrap(&message.title, cells), wrap(&message.text, cells));
        let height = title.len() + 1 + text.len();
        Self {
            margin: MARGIN,
            top: (high / 3).min(high.saturating_sub(height + 1)),
            title,
            is_tight: false,
            text,
            quote: vec![],
        }
    }
}

/// Never without a word about the lines that have no room.
fn shortened(mut lines: Vec<String>, most: usize, cells: usize) -> Vec<String> {
    if lines.len() > most {
        lines.truncate(most);
        if let Some(last) = lines.last_mut() {
            *last = match width(words::MORE_TEXT) <= cells {
                true => words::MORE_TEXT.into(),
                false => format!("{}~", cut_end(last, cells.saturating_sub(1))),
            };
        }
    }
    lines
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
    let (wide, high) = (usize::from(size.0), usize::from(size.1));
    let is_asked = app.dialog.is_some();
    if size.0 >= MIN_SIZE.0 && size.1 >= MIN_SIZE.1 {
        return panes(app, size);
    }
    // The keys of a dialog, or of what came in its place, must not turn into others here.
    let shows_dialog = size.0 >= dialog::MIN_SIZE.0 && size.1 >= dialog::MIN_SIZE.1;
    let message = match is_asked && !shows_dialog {
        true => words::too_small_to_ask(size.0, size.1),
        false => words::too_small(size.0, size.1, MIN_SIZE),
    };
    let block = Block::plain(&message, wide, high);
    if is_asked && shows_dialog {
        let layout = Layout::of(wide);
        let set = keys::of(app, layout);
        let mut view = View {
            body: Body::Plain(block),
            typing: set.typing,
            more_keys: commands(set.more),
            ..empty(app, size)
        };
        view.dialog = dialog::build(app, wide, size, &mut view.first);
        return view;
    }
    let keys = match (app.interrupted, is_asked) {
        (true, _) => keys::of(app, Layout::of(wide)).hints,
        (false, true) => vec![],
        (false, false) => vec![keys::quit(wide >= 22)],
    };
    View {
        body: Body::Plain(block),
        keys: keys::rows(keys, wide),
        dialog: None,
        ..empty(app, size)
    }
}

fn empty(app: &App, (width, height): (u16, u16)) -> View {
    View {
        width,
        height,
        body: Body::Plain(Block {
            margin: 0,
            top: 0,
            title: vec![],
            is_tight: false,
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

/// Everything but [`Body::Plain`].
fn panes(app: &App, size: (u16, u16)) -> View {
    let (wide, high) = (usize::from(size.0), usize::from(size.1));
    let layout = Layout::of(wide);
    let mut view = empty(app, size);
    let set = keys::fit(keys::of(app, layout), wide, high);
    view.typing = set.typing;
    view.more_keys = commands(set.more);
    // An open dialog shows its own keys.
    view.keys = match app.dialog {
        Some(_) => vec![],
        None => keys::rows(set.hints, wide),
    };
    view.notice = notice(app, wide, high, view.keys.len().max(1));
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
    // The columns of the list of hosts, and where the host beside it starts.
    let (list, start) = match (app.opened_host(), layout) {
        (None, _) => (wide, wide),
        // A third at 80 columns. A wide terminal has room for longer names.
        (Some(_), Layout::TwoPanes) => {
            let list = (wide * 28 / 80).clamp(28, 44);
            (list, list)
        }
        (Some(_), _) if app.pane == Pane::Hosts => (wide, wide),
        (Some(_), _) => (0, 0),
    };
    let hosts = (list > 0).then(|| hosts::build(app, list, high, &mut view.first));
    let detail = match start < wide {
        true => detail::build(app, start, wide - start, high, &mut view.first),
        false => None,
    };
    view.dialog = dialog::build(app, start, size, &mut view.first);
    view.body = Body::Panes { hosts, detail };
    view
}

fn commands(hints: Vec<Hint>) -> Vec<(KeyCode, Command)> {
    hints.into_iter().flat_map(|hint| hint.commands).collect()
}

/// In a low terminal it gives way first, but never without a word.
fn notice(app: &App, wide: usize, high: usize, keys: usize) -> Vec<String> {
    /// What every list needs at least.
    const PANE: usize = 9;
    let Some(notice) = &app.notice else {
        return vec![];
    };
    let cells = wide.saturating_sub(4);
    let mut lines = wrap(&notice.text, cells);
    for line in &notice.ssh_text.lines()[notice.ssh_text.lines().len().saturating_sub(2)..] {
        lines.extend(wrap(&format!("ssh: {line}"), cells));
    }
    let most = high.saturating_sub(keys + PANE).clamp(1, 6);
    shortened(lines, most, cells)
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
        // Also the first one can be too long.
        let text = shortened(wrap(text, cells), most.max(1), cells);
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

/// Tunnels that are out of sight, in as many words as there is room for. The ones that are open
/// to anyone are always named.
fn out_of_sight(open: usize, ways: [Vec<Status>; 2], cells: usize) -> Vec<Status> {
    let [long, short] = ways;
    let first: Vec<_> = (open > 0)
        .then(|| words::hidden_open(open))
        .into_iter()
        .collect();
    let with = |rest: Vec<Status>| [first.clone(), rest].concat();
    let fits = |parts: &Vec<Status>| {
        let text: usize = parts.iter().map(|part| width(&part.text) + 2).sum();
        text <= cells
    };
    let long = with(long);
    if fits(&long) { long } else { with(short) }
}
