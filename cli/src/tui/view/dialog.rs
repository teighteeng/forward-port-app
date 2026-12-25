//! A box over the panes that has the keys. More kinds come with task 13, and scrolling.

use super::keys::{self, Hint};
use crate::proto::HostId;
use crate::tui::app::{App, Dialog, Number, PortForm};
use crate::tui::text::wrap;
use crate::tui::{lists, words};

#[derive(Debug, Clone, PartialEq)]
pub struct DialogBox {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub title: String,
    pub is_warning: bool,
    pub lines: Vec<DialogLine>,
    pub keys: Vec<Vec<Hint>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogLine {
    Text(String),
    Blank,
    Field { label: &'static str, value: String },
    Problem(&'static str),
}

/// Inside the pane of the host, which starts at `left`, or in the middle without one.
pub(super) fn build(app: &App, left: usize, wide: usize) -> Option<DialogBox> {
    let (x, width) = match wide - left {
        0 => (wide.saturating_sub(50) / 2, wide.min(50)),
        pane => (left + 1, pane.saturating_sub(2)),
    };
    let form = match app.dialog.as_ref()? {
        Dialog::Port(form) => form,
        Dialog::Disconnect(id) => return disconnect(app, id, x, width),
    };
    let mut lines: Vec<_> = (wrap(&form.text, width.saturating_sub(4)).into_iter())
        .map(DialogLine::Text)
        .collect();
    lines.push(DialogLine::Blank);
    lines.extend(fields(form));
    lines.extend(form.problem.map(DialogLine::Problem));
    lines.push(DialogLine::Blank);
    Some(DialogBox {
        x,
        // Under the tunnels when there are few of them, as the design has it.
        y: if form.is_warning || form.server.is_some() {
            7
        } else {
            8
        },
        width,
        title: form.title.clone(),
        is_warning: form.is_warning,
        lines,
        keys: keys::rows(keys::of(app).hints, width.saturating_sub(2)),
    })
}

fn disconnect(app: &App, id: &HostId, x: usize, width: usize) -> Option<DialogBox> {
    let state = app.state.as_ref()?;
    let host = lists::host(state, id)?;
    let (title, text) = words::disconnect(host, lists::tunnels(state, id).len());
    Some(DialogBox {
        x,
        y: 8,
        width,
        title,
        is_warning: true,
        lines: vec![DialogLine::Text(text), DialogLine::Blank],
        keys: keys::rows(keys::of(app).hints, width.saturating_sub(2)),
    })
}

fn fields(form: &PortForm) -> Vec<DialogLine> {
    let field = |label, number: &Number| DialogLine::Field {
        label,
        value: number.text.clone(),
    };
    let Some(server) = &form.server else {
        return vec![field("Local port", &form.local)];
    };
    let labels = match form.on_local {
        false => ["> Port on the server   ", "  Port on this machine "],
        true => ["  Port on the server   ", "> Port on this machine "],
    };
    vec![field(labels[0], server), field(labels[1], &form.local)]
}
