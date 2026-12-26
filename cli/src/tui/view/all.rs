//! The tunnels of all hosts, or of one of them, also the saved ones that do not run.

use super::detail::{TunnelRow, row};
use super::{Block, FilterLine, First, banner, window};
use crate::proto::State;
use crate::tui::app::App;
use crate::tui::lists;
use crate::tui::text::{cut_middle, wrap};
use crate::tui::words::{self, Kind, Status, tunnels};

#[derive(Debug, Clone, PartialEq)]
pub struct AllPane {
    pub width: usize,
    pub height: usize,
    pub title: String,
    /// Each line, and whether a new warning starts there.
    pub banner: Vec<(bool, String)>,
    pub filter: Option<FilterLine>,
    pub lines: Vec<AllLine>,
    /// In place of lines.
    pub message: Option<Block>,
    /// How many are out of sight. Never leaves out one that is open to anyone.
    pub more: Vec<Status>,
    /// About the selected tunnel: its host, its program, and whole sentences.
    pub footer: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AllLine {
    Heading(String),
    Tunnel { row: TunnelRow, host: String },
}

pub(super) fn build(app: &App, width: usize, height: usize, first: &mut First) -> AllPane {
    let state = app.state.as_ref().expect("the caller has one");
    let mut pane = AllPane {
        width,
        height,
        title: format!("* {}", tunnels::all_title(state, app.scope.as_ref())),
        banner: banner(&about_saved(state), width.saturating_sub(6), height / 3),
        filter: FilterLine::of(&app.all_filter),
        lines: vec![],
        message: None,
        more: vec![],
        footer: vec![],
    };
    let mut room = height.saturating_sub(2);
    if !pane.banner.is_empty() {
        room = room.saturating_sub(pane.banner.len() + 1);
    }
    room = room.saturating_sub(usize::from(pane.filter.is_some()));

    let sections = lists::all_tunnels(state, &app.all_filter.text, app.scope.as_ref());
    if sections.is_empty() {
        let message = match &app.scope {
            _ if app.all_filter.is_on() => tunnels::no_tunnel_matches(&app.all_filter.text),
            Some(host) => tunnels::no_tunnels_of(state, host),
            None => tunnels::no_tunnels(),
        };
        pane.message = Some(Block::new(&message, width, room));
        return pane;
    }

    let selected = app.all.selected.as_ref();
    let mut lines = Vec::new();
    // Whether a port that is open to anyone would go out of sight with each line.
    let mut is_open = Vec::new();
    for (section, tunnels) in sections {
        let title = tunnels::section(section);
        lines.push(AllLine::Heading(format!("{title} {}", tunnels.len())));
        is_open.push(false);
        for tunnel in tunnels {
            let name = lists::host(state, &tunnel.host_id).map_or("", |host| host.name.as_str());
            let mut row = row(state, tunnel, width);
            row.current = selected == Some(&tunnel.id);
            if row.current {
                pane.footer = vec![name.to_string(), words::tunnel_flags(tunnel)];
                let notice = words::tunnel_notice(state, tunnel).unwrap_or_default();
                pane.footer.extend(wrap(&notice, width.saturating_sub(6)));
                pane.footer.retain(|line| !line.is_empty());
            }
            row.notice.clear();
            is_open.push(lists::maybe_anyone(tunnel));
            lines.push(AllLine::Tunnel {
                row,
                host: name.to_string(),
            });
        }
    }
    // The heading of the columns, and the rule below the list.
    room = room.saturating_sub(2);
    pane.footer.truncate(room.saturating_sub(4));
    if let Some(host) = pane.footer.first_mut() {
        *host = cut_middle(host, width.saturating_sub(6));
    }
    room = room.saturating_sub(pane.footer.len());

    let is_current = |line: &AllLine| matches!(line, AllLine::Tunnel { row, .. } if row.current);
    let place = lines.iter().position(is_current);
    first.all = window(first.all, place, lines.len(), room);
    let is_heading = |line: &AllLine| matches!(line, AllLine::Heading(_));
    // A heading goes with its first tunnel.
    if first.all > 0 && place == Some(first.all) && room > 1 {
        first.all -= usize::from(is_heading(&lines[first.all - 1]));
    }
    let mut end = (first.all + room).min(lines.len());
    if end > first.all && is_heading(&lines[end - 1]) {
        end -= 1;
    }
    let number = |lines: &[AllLine]| lines.iter().filter(|line| !is_heading(line)).count();
    let (above, below) = (number(&lines[..first.all]), number(&lines[end..]));
    let hidden = is_open[..first.all].iter().chain(&is_open[end..]);
    let open = hidden.filter(|is_open| **is_open).count();
    if open > 0 {
        pane.more.push(words::hidden_open(open));
    }
    pane.more.extend(words::hidden(above, below));
    pane.lines = lines.drain(first.all..end).collect();
    pane
}

/// Here a missing tunnel would be looked for.
fn about_saved(state: &State) -> Vec<String> {
    let warnings = words::warnings(state).into_iter();
    let about_saved = warnings.filter(|(kind, _)| *kind == Kind::SavedFile);
    about_saved.map(|(_, text)| text).collect()
}
