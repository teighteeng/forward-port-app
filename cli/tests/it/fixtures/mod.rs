//! What `fixtures/` holds. Shared by the test that compares and the command that writes.

mod flows;
mod messages;
mod states;
mod world;

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;

use app::proto::askpass::{AskpassReply, AskpassRequest};
use app::proto::{ClientMessage, DaemonMessage};
use serde::Serialize;

pub struct Fixture {
    pub name: &'static str,
    /// Titles in `docs/design-src/tui.txt` whose data this is.
    pub tui: &'static [&'static str],
    /// Titles in `docs/design-src/build.mjs` of popover screens and windows with no TUI twin.
    pub popover: &'static [&'static str],
    /// What it shows, if no screen does. Empty otherwise.
    pub not_drawn: &'static str,
    pub body: Body,
}

#[derive(Serialize)]
#[serde(untagged)]
#[allow(clippy::large_enum_variant)] // a few dozen of them, in tests only
pub enum Body {
    Client(ClientMessage),
    Daemon(DaemonMessage),
    AskpassRequest(AskpassRequest),
    AskpassReply(AskpassReply),
    /// Not made from the types alone: what a daemon of the future could send.
    Newer(serde_json::Value),
    Flow(Flow),
}

/// Several messages in order.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Flow {
    Flow { steps: Vec<Step> },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Step {
    Message {
        from: Party,
        to: Party,
        message: Box<Body>,
    },
    /// This side closes its connection to the daemon, or the daemon its connection to it.
    Disconnect { from: Party, to: Party },
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Party {
    Daemon,
    Tui,
    MenuBar,
    Askpass,
}

/// Obvious fakes for what a user types. A test checks that only answers hold them.
pub const FAKE_ANSWERS: [&str; 2] = ["not-a-real-password-1", "not-a-real-password-2"];

/// Design screens that need no message of their own, and why.
pub const NO_FIXTURE: &[(&str, &str)] = &[
    ("34x24, too narrow", "only the size of the terminal"),
    ("80x10, too short", "only the size of the terminal"),
    ("80x24, help", "fixed text"),
    ("40x24, help", "fixed text"),
];

/// The same for popover screens with no TUI twin.
pub const NO_FIXTURE_POPOVER: &[(&str, &str)] = &[
    ("Expose menu", "a menu over `state-main`"),
    ("Forward menu", "a menu over `state-main`"),
    ("Tunnel menu, saved tunnel", "a menu over `state-main`"),
    ("Host actions menu", "a menu over `state-main`"),
    ("Settings and quit menu", "a menu over `state-main`"),
    (
        "Tunnels, menu on a saved tunnel",
        "a menu over `state-main`",
    ),
    (
        "No tunnels, long program names",
        "`state-worst` has the names, `state-worst-empty` has no tunnels",
    ),
    (
        "Menu bar icon: idle, active, needs a look",
        "follows from the tunnels and connections of any state",
    ),
];

pub fn all() -> Vec<Fixture> {
    let mut all = states::all();
    all.extend(messages::all());
    all.extend(flows::all());
    all
}

pub fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures")
}

/// File name and content of everything in the folder.
pub fn files() -> BTreeMap<String, String> {
    let all = all();
    let mut files = BTreeMap::from([("README.md".to_string(), readme(&all))]);
    for fixture in &all {
        let mut text = serde_json::to_string_pretty(&fixture.body).unwrap();
        text.push('\n');
        let twice = files.insert(format!("{}.json", fixture.name), text);
        assert!(twice.is_none(), "two fixtures named {}", fixture.name);
    }
    files
}

fn readme(all: &[Fixture]) -> String {
    let mut text = format!(
        "# Message fixtures

Written by `cargo run --example write-fixtures`, run in `cli/`, from the Rust types in
`cli/src/proto/` and the data in `cli/tests/it/fixtures/`. Do not edit them by hand: `cargo test`
fails on any difference.

- Every file is one JSON object with a \"type\". `state-*`, `reply-*`, `welcome-*` and
  `prompt-*` are lines the daemon sends (on the wire without the spaces).
- `flow-*` and `list-*` have the type `flow`: steps with `from` and `to`, in order. A flow is
  one conversation; a list only shows one of each message that no other file has.
- \"Now\" is {now} in all of them, so `scanned_at` {scanned} reads \"8 s ago\".
- `state-from-newer-daemon` has fields and a `who_can_connect` that do not exist. A client must
  read it, ignore the fields, and show that tunnel as open to anyone.

## Screens

A screen is listed at the data it needs. A dialog, form, filter or selection that is not sent
yet belongs to the client and is not in the data. Popover screens are named only where the TUI
has no twin.

| Fixture | Design screens |
|---|---|
",
        now = world::NOW,
        scanned = world::NOW - 8,
    );
    for fixture in all {
        let mut screens = fixture.tui.to_vec();
        let popover: Vec<_> = (fixture.popover.iter())
            .map(|title| format!("{title} (popover)"))
            .collect();
        screens.extend(popover.iter().map(String::as_str));
        assert!(screens.is_empty() != fixture.not_drawn.is_empty());
        let screens = if screens.is_empty() {
            format!("Not drawn: {}", fixture.not_drawn)
        } else {
            screens.join("; ")
        };
        writeln!(text, "| `{}` | {screens} |", fixture.name).unwrap();
    }
    text.push_str("\n## Screens without a fixture\n\n| Screen | Why |\n|---|---|\n");
    for (title, why) in NO_FIXTURE {
        writeln!(text, "| {title} | {why} |").unwrap();
    }
    for (title, why) in NO_FIXTURE_POPOVER {
        writeln!(text, "| {title} (popover) | {why} |").unwrap();
    }
    text
}
