//! What the help says besides the keys themselves.

use crate::tui::app::{Pane, Tab};

pub const TITLE: &str = "Keys";
pub const SIGNS: &str = "Marks";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Heading(&'static str),
    /// A key or a sign, and what it is for.
    Sign(&'static str, &'static str),
}

/// The list that the keys are for.
pub fn pane(pane: Pane, tab: Tab) -> &'static str {
    match (pane, tab) {
        (Pane::Hosts, _) => "Hosts",
        (Pane::Tunnels, _) => "Tunnels",
        (Pane::Ports, Tab::Server) => "Server ports",
        (Pane::Ports, Tab::ThisMachine) => "This machine",
        (Pane::All, _) => "Tunnels, all hosts",
    }
}

pub fn signs() -> impl Iterator<Item = (&'static str, &'static str)> {
    [
        ("!", "needs a look"),
        ("?", "nobody could check it"),
        ("*", "the pane in use"),
        (">", "the row in use"),
        ("->", "program on the server"),
        ("<-", "program is here"),
        ("~", "a name goes on here"),
    ]
    .into_iter()
}
