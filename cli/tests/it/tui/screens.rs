//! Screens that the design does not have, in `screens.txt`. After a change that is meant:
//! `FWD_WRITE_SCREENS=1 cargo test --test it tui::screens`, and read the difference.

use std::fmt::Write;

use super::{Screen, message};
use app::client::Update;
use app::proto::DaemonMessage;
use app::tui::app::App;
use app::tui::view;
use app::tui::words::Down;

/// Name, fixture, keys.
const SCREENS: &[(&str, &str, &str)] = &[
    ("Connecting", "state-connecting", "down*4 enter"),
    ("Reconnecting", "state-reconnecting", "enter"),
    ("Scan failed", "state-scan-failed", "down enter"),
    (
        "Two programs on one port",
        "state-same-port-twice",
        "down enter down*3",
    ),
    ("Forward refused", "state-forward-refused", "enter tab*2"),
    ("Host added", "state-host-added", ""),
    ("Login shell failed", "state-login-shell-failed", ""),
    (
        "Saved tunnels need a newer build",
        "state-saved-tunnels-need-newer-build",
        "",
    ),
    (
        "Added hosts need a newer build",
        "state-added-hosts-need-newer-build",
        "",
    ),
    ("Expose, confirming", "state-expose-confirming", "enter"),
    ("From a newer daemon", "state-from-newer-daemon", "enter"),
    ("Hosts dropped", "state-hosts-dropped", "enter"),
    ("Several problems", "state-problems", "enter tab*2"),
    ("No tunnels", "state-no-tunnels", "enter"),
    ("Host key changed", "state-host-key-changed", "down enter"),
    (
        "Login open in a terminal",
        "state-login-in-terminal",
        "down enter",
    ),
    (
        "Host key of a jump host changed",
        "state-host-key-changed-jump",
        "/ maple-db! enter*3 c",
    ),
    (
        "Touch a security key",
        "state-touch-key",
        "/ maple-db! enter*2",
    ),
    ("Remove a host", "state-host-added", "/ spruce! enter x"),
    ("Add a host, refused", "state-main", "a Spruce! enter"),
    ("Before any host is open", "state-main", ""),
    ("60 hosts before any is open", "state-worst", "down*30"),
    (
        "Disconnect with tunnels, beside a host",
        "state-main",
        "enter tab d",
    ),
    ("Disconnect with tunnels, no host open", "state-main", "d"),
    (
        "A wrong port number",
        "state-no-scan-tool",
        "down*2 enter p 70000! enter",
    ),
];

/// Name, question, keys.
const QUESTIONS: &[(&str, &str, &str)] = &[
    (
        "Password of a jump host",
        "prompt-jump-host-password",
        "enter",
    ),
    ("A question of a ProxyCommand", "prompt-proxy-command", ""),
    ("An answer on its way", "prompt-code", "1! enter"),
    ("Its dialog closed", "prompt-code", "1! enter esc"),
];

const DOWN: &[Down] = &[
    Down::Starting,
    Down::WaitingToTakeOver,
    Down::Handover,
    Down::Lost,
    Down::Ended,
    Down::KeepsEnding,
    Down::UpdateNeeded(Update::UseTheNewerOne),
    Down::UpdateNeeded(Update::InstallApp),
    Down::UpdateNeeded(Update::BuildWithScript),
    Down::Unreadable,
    Down::StateTooLong,
];

fn all() -> String {
    let mut text = String::new();
    let mut add = |name: &str, screen: &mut Screen| {
        let lines: Vec<_> = (screen.lines().iter())
            .map(|line| line.trim_end().to_string())
            .collect();
        write!(text, "## {name}\n{}\n\n", lines.join("\n")).unwrap();
    };
    for (name, fixture, keys) in SCREENS {
        add(name, Screen::of(fixture).keys(keys));
    }
    for (name, prompt, keys) in QUESTIONS {
        let mut screen = Screen::of("state-login-in-terminal");
        screen.app.client_id = Some("c2".into());
        screen.keys("down enter").prompt(prompt).keys(keys);
        add(name, &mut screen);
    }
    for down in DOWN {
        let mut screen = Screen::of("state-main");
        screen.app.went_down(down.clone());
        add(&format!("{down:?}"), &mut screen);
    }
    text
}

#[test]
fn screens_without_a_design_stay_as_they_are() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/tui/screens.txt");
    let text = all();
    if std::env::var_os("FWD_WRITE_SCREENS").is_some() {
        std::fs::write(path, &text).unwrap();
    }
    let saved = std::fs::read_to_string(path).unwrap();
    for (now, saved) in text.split("## ").zip(saved.split("## ")) {
        assert!(now == saved, "now:\n{now}\nsaved:\n{saved}");
    }
    assert_eq!(text.len(), saved.len());
}

/// Every state that the daemon can send, in every pane and in sizes down to nothing.
#[test]
fn every_fixture_can_be_drawn_in_any_size() {
    for file in std::fs::read_dir(crate::fixtures::dir()).unwrap() {
        let name = file.unwrap().file_name().into_string().unwrap();
        let Some(name) = name
            .strip_suffix(".json")
            .filter(|name| name.starts_with("state-"))
        else {
            continue;
        };
        let DaemonMessage::State(state) = message(name) else {
            panic!("{name}");
        };
        for keys in [
            "",
            "enter",
            "enter tab",
            "enter tab*2",
            "enter p",
            "down*2 enter p",
            "/ a!",
        ] {
            let mut screen = Screen::new(state.clone());
            screen.keys(keys);
            for size in [(80, 24), (200, 60), (80, 25), (81, 24), (300, 24)] {
                screen.size = size;
                let first = screen.view();
                assert_eq!(
                    first,
                    screen.view(),
                    "{name}, {keys}: drawing moves the rows"
                );
                screen.lines();
            }
            for size in [
                (79, 24),
                (80, 23),
                (40, 10),
                (10, 3),
                (1, 1),
                (0, 0),
                (300, 2),
            ] {
                let view = view::build(&screen.app, size);
                let text =
                    super::lines(&super::paint(&view, app::tui::draw::Colors::On)).join("\n");
                if size == (40, 10) {
                    let key = match view.dialog {
                        Some(_) => "esc cancel",
                        None => "q quit",
                    };
                    assert!(text.contains(key), "{name}, {keys}:\n{text}");
                }
            }
        }
    }
    let _ = view::build(&App::default(), (80, 24));
}
