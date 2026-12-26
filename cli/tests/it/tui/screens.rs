//! Screens that the design does not have, in `screens.txt`. After a change that is meant:
//! `FWD_WRITE_SCREENS=1 cargo test --test it tui::screens`, and read the difference.

use std::fmt::Write;

use super::{Screen, message};
use app::client::Update;
use app::proto::action::OpenTo;
use app::proto::state::{Connection, Direction, Scan, TunnelStatus, WhoCanConnect};
use app::proto::{DaemonMessage, State};
use app::tui::app::App;
use app::tui::view;
use app::tui::words::{Down, Notice};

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

type Change = fn(&mut State);

fn nothing(_: &mut State) {}

fn a_program_without_a_name(state: &mut State) {
    let Scan::Done { ports, .. } = &mut state.local_scan else {
        panic!("no scan");
    };
    (ports[1].program, ports[1].usually) = (None, None);
}

fn may_miss_ports(state: &mut State) {
    for scan in [&mut state.local_scan, &mut state.hosts[0].scan] {
        let Scan::Done { may_miss_ports, .. } = scan else {
            panic!("no scan");
        };
        *may_miss_ports = true;
    }
}

fn only_system_ports(state: &mut State) {
    let Scan::Done { ports, .. } = &mut state.local_scan else {
        panic!("no scan");
    };
    ports.retain(|port| port.system);
}

fn is_lost_for_good(state: &mut State) {
    let tunnel = &mut state.tunnels[0];
    (tunnel.status, tunnel.auto_reconnect) = (TunnelStatus::Stopped, false);
}

fn agreed_to_anyone(state: &mut State) {
    let tunnel = state.tunnels.last_mut().unwrap();
    tunnel.direction = Direction::Expose {
        asked_for: OpenTo::Anyone,
        who_can_connect: WhoCanConnect::Nobody,
    };
}

/// Name, fixture, what is different in it, keys.
const NEWER: &[(&str, &str, Change, &str)] = &[
    (
        "This machine, ports of the system",
        "state-main",
        nothing,
        "enter 2 v end",
    ),
    (
        "This machine, only ports of the system",
        "state-main",
        only_system_ports,
        "enter 2",
    ),
    (
        "This machine, no scan tool",
        "state-main",
        |state| state.local_scan = Scan::NoTool,
        "enter 2",
    ),
    (
        "A scan that may miss ports",
        "state-main",
        may_miss_ports,
        "enter",
    ),
    (
        "This machine, a scan that may miss ports",
        "state-main",
        may_miss_ports,
        "enter 2",
    ),
    (
        "Expose a port by number",
        "state-main",
        may_miss_ports,
        "enter 2 n 5000! tab 80!",
    ),
    (
        "Open to anyone, too early",
        "state-main",
        nothing,
        "enter 2 down e y",
    ),
    (
        "Open to anyone, a program without a name",
        "state-main",
        a_program_without_a_name,
        "enter 2 down e",
    ),
    (
        "Open a closed tunnel to anyone",
        "state-program-changed",
        nothing,
        "enter backtab e",
    ),
    (
        "A tunnel that does not reconnect",
        "state-main",
        is_lost_for_good,
        "enter backtab",
    ),
    (
        "Another local port",
        "state-main",
        is_lost_for_good,
        "enter backtab p 6379! enter",
    ),
    (
        "Another server port",
        "state-expose-refused",
        nothing,
        "enter 2 backtab p",
    ),
    (
        "Another server port for a saved tunnel that opens to anyone",
        "state-main",
        agreed_to_anyone,
        "t end p 8026! enter",
    ),
    (
        "Forget a saved tunnel",
        "state-main",
        agreed_to_anyone,
        "t end s",
    ),
    (
        "All tunnels, a filter without a match",
        "state-main",
        nothing,
        "t / nope! enter",
    ),
    ("All tunnels, filtered", "state-worst", nothing, "t / kube!"),
    (
        "All tunnels, saved ones of a newer build",
        "state-saved-tunnels-need-newer-build",
        nothing,
        "t",
    ),
    (
        "All tunnels, a damaged file",
        "state-saved-and-settings-damaged",
        nothing,
        "t",
    ),
    ("Pick a host", "state-worst", nothing, "t f down"),
    (
        "Settings, a wrong time",
        "state-main",
        nothing,
        ", enter 4! enter",
    ),
    ("Settings, reconnect", "state-main", nothing, ", down"),
    (
        "Settings, a damaged file",
        "state-saved-and-settings-damaged",
        nothing,
        ",",
    ),
    ("Hidden hosts", "state-main", nothing, ", down*2 enter"),
    ("No hidden hosts", "state-worst", nothing, ", down*2"),
    (
        "Stop all, one tunnel",
        "state-expose-checking",
        nothing,
        "Q",
    ),
    ("Stop all, many hosts", "state-worst", nothing, "Q"),
    ("Stop all, no tunnels", "state-no-tunnels", nothing, "Q"),
    ("Stop all, on its way", "state-main", nothing, "Q y"),
    (
        "An address that was copied",
        "state-main",
        nothing,
        "enter 2 c",
    ),
    (
        "Opened in the browser",
        "state-main",
        nothing,
        "enter down*6 o",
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

/// Name, size, state, keys. Those that the design shows are compared in design.rs.
const SMALL: &[(&str, (u16, u16), &str, &str)] = &[
    ("Help", (80, 24), "state-main", "enter ?"),
    ("Help, 60", (60, 24), "state-main", "enter ?"),
    ("Help, 40", (40, 24), "state-main", "enter ?"),
    ("Tunnels, 60", (60, 24), "state-main", "enter backtab"),
    ("Tunnels, 40", (40, 24), "state-main", "enter backtab"),
    ("Hosts, 60x12", (60, 12), "state-problems", ""),
    ("Hosts, 40x12", (40, 12), "state-problems", ""),
    (
        "Ports, 60x12",
        (60, 12),
        "state-open-to-anyone",
        "enter down",
    ),
    (
        "Ports, 40x12",
        (40, 12),
        "state-open-to-anyone",
        "enter down",
    ),
    (
        "Tunnels, 80x13",
        (80, 13),
        "state-problems",
        "enter backtab",
    ),
    (
        "Tunnels, 40x12",
        (40, 12),
        "state-problems",
        "enter backtab",
    ),
    ("All tunnels, 40x12", (40, 12), "state-problems", "t"),
    ("80x16", (80, 16), "state-open-to-anyone", "enter down"),
    ("80x20", (80, 20), "state-open-to-anyone", "enter down"),
    ("80x23", (80, 23), "state-open-to-anyone", "enter down"),
    (
        "Network changed, 40",
        (40, 24),
        "state-network-changed",
        "enter",
    ),
    ("Failed, 40", (40, 24), "state-unreachable", "down*8 enter"),
    ("Forward, 40x8", (40, 8), "state-main", "enter down p"),
    ("Change port, 40x12", (40, 12), "state-worst", "t end p"),
    (
        "Expose to anyone, 40x8",
        (40, 8),
        "state-main",
        "enter 2 down e",
    ),
    ("Settings, 40", (40, 24), "state-main", ","),
    ("Stop all, 40x12", (40, 12), "state-main", "Q"),
    (
        "Remove a host, 40x12",
        (40, 12),
        "state-host-added",
        "/ spruce! enter x",
    ),
    ("39 columns", (39, 24), "state-main", "enter"),
    ("11 rows", (80, 11), "state-main", "enter"),
    ("Both", (30, 6), "state-main", "enter"),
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
    for (name, fixture, change, keys) in NEWER {
        let mut state = super::fixture(fixture);
        change(&mut state);
        add(name, Screen::new(state).keys(keys));
    }
    for (name, prompt, keys) in QUESTIONS {
        let mut screen = Screen::of("state-login-in-terminal");
        screen.app.client_id = Some("c2".into());
        screen.keys("down enter").prompt(prompt).keys(keys);
        add(name, &mut screen);
    }
    for (name, size, fixture, keys) in SMALL {
        // Pressed where there is room, and then the window gets small.
        let mut screen = Screen::of(fixture);
        screen.keys(keys);
        screen.size = *size;
        add(name, &mut screen);
    }
    // What waits for the user or for a scan, and what a key opens to anyone again.
    let public = |status, needs_look, connection| {
        let mut state = super::fixture("state-main");
        let tunnel = &mut state.tunnels[0];
        tunnel.direction = Direction::Expose {
            asked_for: OpenTo::Anyone,
            who_can_connect: WhoCanConnect::Nobody,
        };
        (tunnel.status, tunnel.needs_look) = (status, needs_look);
        state.hosts[0].connection = connection;
        state
    };
    let connected = Connection::Connected { response_ms: 12 };
    let waits = public(TunnelStatus::Reconnecting, true, connected);
    let dropped = public(TunnelStatus::Stopped, true, Connection::Dropped);
    let needs_login = public(TunnelStatus::Stopped, true, Connection::NeedsLogin);
    for size in [(80, 24), (60, 24), (40, 24), (40, 12)] {
        for (name, state, keys) in [
            ("Waits for a scan", &waits, "enter backtab"),
            ("Waits for a scan, all tunnels", &waits, "t"),
            ("Reconnect opens to anyone", &dropped, "enter"),
            ("Log in opens to anyone", &needs_login, "enter"),
        ] {
            let mut screen = Screen::new(state.clone());
            screen.app.hosts.selected = Some("h1".into());
            screen.keys(keys);
            screen.size = size;
            add(&format!("{name}, {size:?}"), &mut screen);
        }
    }
    // Everything that takes rows, at once.
    for size in [(80, 13), (60, 13), (40, 13), (80, 18)] {
        let mut state = super::fixture("state-open-to-anyone");
        state.hosts[0].also_in_ssh_config = true;
        let mut screen = Screen::new(state);
        screen.keys("enter 2 / 0! enter");
        let notice = "A long notice that says what happened and why. ".repeat(9);
        screen.app.notice = Some(Notice::new(notice));
        screen.size = size;
        add(&format!("The worst sum, {size:?}"), &mut screen);
    }
    for prompt in ["prompt-new-host-key", "prompt-key-passphrase"] {
        for size in [(40, 24), (40, 8)] {
            let mut screen = Screen::of("state-login-in-terminal");
            screen.app.client_id = Some("c2".into());
            screen.keys("down enter").prompt(prompt);
            screen.size = size;
            add(&format!("{prompt}, {size:?}"), &mut screen);
        }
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
    let mut fixtures = vec![];
    for file in std::fs::read_dir(crate::fixtures::dir()).unwrap() {
        let name = file.unwrap().file_name().into_string().unwrap();
        let Some(name) = name
            .strip_suffix(".json")
            .filter(|name| name.starts_with("state-"))
        else {
            continue;
        };
        fixtures.push(name.to_string());
    }
    std::thread::scope(|scope| {
        for name in &fixtures {
            scope.spawn(|| draw_in_any_size(name));
        }
    });
    let _ = view::build(&App::default(), (80, 24));
}

fn draw_in_any_size(name: &str) {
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
        "enter 2",
        "enter 2 down e",
        "enter 2 p",
        "t",
        "t end",
        "t end p",
        "t end s",
        "t f",
        ",",
        ", enter",
        ", down*2 enter",
        "Q",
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
            let text = super::lines(&super::paint(&view, app::tui::draw::Colors::On)).join("\n");
            if size == (40, 10) {
                let ways_out: &[&str] = match view.dialog {
                    Some(_) => &["esc cancel", "enter cancel", "esc close", "esc back"],
                    None => &["q quit"],
                };
                let is_there = ways_out.iter().any(|key| text.contains(key));
                assert!(is_there, "{name}, {keys}:\n{text}");
            }
        }
    }
}
