//! The list of hosts.

use super::{Block, FilterLine, First, banner, window};
use crate::tui::app::{App, Pane};
use crate::tui::lists;
use crate::tui::words::{self, Status};

#[derive(Debug, Clone, PartialEq)]
pub struct HostsPane {
    pub width: usize,
    pub height: usize,
    pub focused: bool,
    pub title: String,
    /// Each line, and whether a new warning starts there.
    pub banner: Vec<(bool, String)>,
    pub filter: Option<FilterLine>,
    pub rows: Vec<HostLine>,
    /// In place of rows.
    pub message: Option<Block>,
    pub above: Option<Status>,
    pub below: Option<Status>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HostLine {
    Heading(&'static str),
    Blank,
    Host {
        name: String,
        /// One of its tunnels needs a look.
        marked: bool,
        status: Status,
        current: bool,
    },
}

/// Fills the whole width while no host is open.
pub(super) fn build(app: &App, width: usize, height: usize, first: &mut First) -> HostsPane {
    let state = app.state.as_ref().expect("the caller has one");
    let client = app.client_id.as_ref();
    let focused = app.pane == Pane::Hosts;
    let number = lists::visible_hosts(state).count();
    let mut pane = HostsPane {
        width,
        height,
        focused,
        title: format!("{}Hosts {number}", if focused { "* " } else { "" }),
        banner: vec![],
        filter: FilterLine::of(&app.host_filter),
        rows: vec![],
        message: None,
        above: None,
        below: None,
    };
    let mut room = height.saturating_sub(2);
    if app.opened.is_none() {
        // Beside a host there is no room for whole sentences.
        let mut texts: Vec<_> = state.warnings.iter().map(words::warning).collect();
        texts.extend(state.hosts_file_problem.map(words::hosts_file));
        texts.extend(state.saved_file_problem.map(|_| words::saved_file()));
        texts.extend(state.settings_file_problem.map(words::settings_file));
        texts.extend(words::reconnecting(state));
        pane.banner = banner(&texts, width.saturating_sub(6), room / 2);
        if !pane.banner.is_empty() {
            room = room.saturating_sub(pane.banner.len() + 1);
        }
    }
    if pane.filter.is_some() {
        room = room.saturating_sub(2);
    }

    let groups = lists::hosts(state, &app.host_filter.text);
    if groups.is_empty() {
        let message = if state.hosts.is_empty() {
            words::no_hosts()
        } else if number == 0 {
            words::all_hidden()
        } else {
            words::no_host_matches(&app.host_filter.text)
        };
        pane.message = Some(Block::new(&message, width, room));
        return pane;
    }

    let current = match focused {
        true => app.hosts.selected.as_ref(),
        false => app.opened.as_ref(),
    };
    let mut lines = Vec::new();
    for (group, hosts) in groups {
        if !lines.is_empty() {
            lines.push(HostLine::Blank);
        }
        lines.push(HostLine::Heading(words::group(group)));
        lines.extend(hosts.into_iter().map(|host| {
            HostLine::Host {
                name: host.name.as_str().to_string(),
                marked: (state.tunnels.iter())
                    .any(|tunnel| tunnel.host_id == host.id && lists::needs_look(tunnel)),
                status: words::host_short(state, host, client),
                current: current == Some(&host.id),
            }
        }));
    }
    let is_current = |line: &HostLine| matches!(line, HostLine::Host { current: true, .. });
    let selected = lines.iter().position(is_current);
    first.hosts = window(first.hosts, selected, lines.len(), room);
    // A heading goes with its first host.
    if first.hosts > 0 && selected == Some(first.hosts) {
        let before = &lines[first.hosts - 1];
        first.hosts -= usize::from(matches!(before, HostLine::Heading(_)) && room > 1);
    }
    let end = (first.hosts + room).min(lines.len());
    let hidden = |lines: &[HostLine], what| {
        let marks = lines.iter().filter_map(|line| match line {
            HostLine::Host { marked, .. } => Some(*marked),
            _ => None,
        });
        let marks: Vec<_> = marks.collect();
        (!marks.is_empty()).then(|| words::hidden_hosts(marks.len(), what, marks.contains(&true)))
    };
    pane.above = hidden(&lines[..first.hosts], "above");
    pane.below = hidden(&lines[end..], "more below");
    pane.rows = lines.drain(first.hosts..end).collect();
    pane
}
