//! Every size of the terminal: what must never be missing, and lists that are far too long.

use std::time::{Duration, Instant};

use app::proto::action::OpenTo;
use app::proto::state::{
    Connection, Direction, Scan, Tunnel, TunnelStatus, Warning, WhoCanConnect,
};
use app::proto::{Action, HostId, Label, State, TunnelId};
use app::tui::app::{App, Command, Dialog, Pane};
use app::tui::draw::Colors;
use app::tui::lists;
use app::tui::text::width;
use app::tui::view::{self, AllLine, Body, DetailBody, HostLine, View};
use app::tui::words::Notice;
use crossterm::event::KeyCode;

use super::{Screen, fixture, lines, paint};

/// What every picture must say, whatever its size. The random tests use it too.
pub fn says_enough(app: &App, view: &View, text: &str, size: (u16, u16)) -> Result<(), String> {
    let Some(state) = &app.state else {
        return Ok(());
    };
    let must = |is_so: bool, what: &str| match is_so {
        true => Ok(()),
        false => Err(what.to_string()),
    };
    if app.interrupted {
        return must(text.contains("enter continue"), "no enter continue");
    }
    if let Some(dialog) = &view.dialog {
        return must(
            !dialog.keys.is_empty() && !dialog.lines.is_empty(),
            "an empty dialog",
        );
    }
    if app.dialog.is_some() || size.0 < 40 || size.1 < 12 {
        return Ok(());
    }
    let hints = || view.keys.iter().flatten();
    let has_help = hints().any(|hint| hint.key == "?");
    must(view.typing || has_help, "no help")?;
    // What opens or stops something has its name on the screen.
    for (_, command) in &view.more_keys {
        let is_risky = matches!(
            command,
            Command::AskToOpen(_)
                | Command::Yes(_)
                | Command::Send(
                    Action::Stop { .. } | Action::Start { .. } | Action::Connect { .. }
                )
        );
        must(!is_risky, &format!("{command:?} has no name"))?;
    }
    for hint in hints().filter(|hint| hint.key == "enter") {
        if let Command::Send(Action::Start { tunnel_id }) = &hint.commands[0].1 {
            let tunnel = state.tunnels.iter().find(|it| it.id == *tunnel_id);
            let opens = tunnel.is_some_and(Tunnel::asks_for_anyone);
            let says = hint.label.contains("open to anyone");
            must(opens == says, "enter does not say what it opens")?;
        }
    }
    for (hint, command) in
        hints().flat_map(|hint| hint.commands.iter().map(move |it| (hint, &it.1)))
    {
        if let Command::Send(Action::Connect { host_id }) = command {
            let opens = lists::connects_to_anyone(state, host_id);
            let says = hint.label.contains("open to anyone");
            must(opens == says, "the key does not say what connecting opens")?;
        }
    }
    let is_open = |id: Option<&HostId>| {
        let mut tunnels = state.tunnels.iter();
        tunnels.any(|it| lists::maybe_anyone(it) && id.is_none_or(|id| it.host_id == *id))
    };
    let is_open = match &view.body {
        Body::All(pane) => {
            let mut rows = pane.lines.iter();
            let is_current = |line: &AllLine| match line {
                AllLine::Tunnel { row, .. } => row.current,
                AllLine::Heading(_) => false,
            };
            let is_there = app.all.selected.is_none() || rows.any(is_current);
            must(pane.message.is_some() || is_there, "no selected tunnel")?;
            !app.all_filter.is_on() && is_open(app.scope.as_ref())
        }
        Body::Panes {
            hosts,
            detail: Some(detail),
        } => {
            // Only the pane that has the keys, when there is room for one.
            must(hosts.is_some() || app.pane != Pane::Hosts, "the wrong pane")?;
            if let DetailBody::Lists { tunnels, ports } = &detail.body {
                let is_there = tunnels.rows.iter().any(|row| row.current);
                let is_chosen = app.pane == Pane::Tunnels && app.tunnels.selected.is_some();
                must(!is_chosen || is_there, "no selected tunnel")?;
                if app.pane == Pane::Ports {
                    let ports = ports.as_ref().ok_or("no ports")?;
                    let is_there = ports.message.is_some() || !ports.rows.is_empty();
                    must(is_there, "no row of the ports")?;
                    let chosen = match app.tab {
                        app::tui::app::Tab::Server => app.ports.selected.is_some(),
                        app::tui::app::Tab::ThisMachine => app.local_ports.selected.is_some(),
                    };
                    let is_there = ports.rows.iter().any(|row| row.current);
                    must(ports.message.is_some() || !chosen || is_there, "no port")?;
                }
            }
            is_open(app.opened.as_ref())
        }
        Body::Panes { hosts, .. } => {
            let hosts = hosts.as_ref().ok_or("nothing at all")?;
            let is_current = |line: &HostLine| matches!(line, HostLine::Host { current: true, .. });
            let is_there = app.hosts.selected.is_none() || hosts.rows.iter().any(is_current);
            must(hosts.message.is_some() || is_there, "no selected host")?;
            // The keys of a pane that is not there do not work.
            let more = view.more_keys.iter().map(|(_, command)| command);
            let mut all = more.chain(hints().flat_map(|it| it.commands.iter().map(|it| &it.1)));
            let is_of_host = all.any(|command| {
                matches!(
                    command,
                    Command::ShowPorts(_) | Command::NextPane(_) | Command::OtherList
                )
            });
            must(!is_of_host, "a key of the other pane")?;
            false
        }
        _ => false,
    };
    let says = ["! anyone", "? unknown", "open to anyone"]
        .iter()
        .any(|sign| text.contains(sign));
    must(!is_open || says, "an open port is not said")
}

/// The frame is whole, and nothing is wider than the screen.
fn has_whole_frame(view: &View, text: &str) -> Result<(), String> {
    let below = view.keys.len().max(1) + view.notice.len();
    let high = usize::from(view.height).saturating_sub(below);
    let has_frame = !matches!(view.body, Body::Plain(_));
    for (y, line) in text.lines().enumerate() {
        let cells = width(line);
        if cells != usize::from(view.width) {
            return Err(format!("line {y} has {cells} cells"));
        }
        let ends = [line.chars().next(), line.chars().last()];
        let is_frame = |c: &Option<char>| c.is_some_and(|c| "┌┐└┘│├┤".contains(c));
        if has_frame && y < high && !ends.iter().all(is_frame) {
            return Err(format!("line {y} has no frame"));
        }
    }
    Ok(())
}

fn assert_fine(screen: &mut Screen, about: &str) {
    let view = screen.view();
    let buffer = paint(&view, Colors::Off);
    let text = lines(&buffer).join("\n");
    let size = screen.size;
    // Nothing goes over the edge of a dialog.
    if let Some(dialog) = &view.dialog {
        let high = dialog.lines.len() + dialog.keys.len() + 2;
        for y in dialog.y..dialog.y + high {
            for x in [dialog.x, dialog.x + dialog.width - 1] {
                let symbol = buffer[(x as u16, y as u16)].symbol();
                let is_edge = "┌┐└┘│".contains(symbol);
                assert!(is_edge, "{about}, {size:?}: line {y}\n{text}");
            }
        }
    }
    let result =
        says_enough(&screen.app, &view, &text, size).and_then(|()| has_whole_frame(&view, &text));
    if let Err(what) = result {
        panic!("{about}, {size:?}: {what}\n{text}");
    }
    assert_eq!(
        view,
        screen.view(),
        "{about}, {size:?}: drawing moves the rows"
    );
}

const WIDE: [u16; 7] = [40, 49, 50, 60, 79, 80, 120];
const HIGH: [u16; 5] = [12, 13, 15, 18, 24];

fn assert_fine_in_every_size(screen: &mut Screen, about: &str) {
    for wide in WIDE {
        for high in HIGH {
            screen.size = (wide, high);
            assert_fine(screen, about);
        }
    }
}

const KEYS: [&str; 15] = [
    "",
    "end",
    "enter",
    "enter end",
    "enter 2 down",
    "enter backtab",
    "enter backtab end",
    "t",
    "t end",
    "enter ?",
    "enter down p",
    "enter 2 down e",
    ",",
    "Q",
    "d",
];

#[test]
fn every_state_says_enough_in_every_size() {
    let mut names = vec![];
    for file in std::fs::read_dir(crate::fixtures::dir()).unwrap() {
        let name = file.unwrap().file_name().into_string().unwrap();
        let name = name.strip_suffix(".json").unwrap_or_default();
        if name.starts_with("state-") {
            names.push(name.to_string());
        }
    }
    let each = names.len().div_ceil(8);
    std::thread::scope(|scope| {
        for names in names.chunks(each) {
            scope.spawn(move || {
                for (name, keys) in names.iter().flat_map(|name| KEYS.map(|keys| (name, keys))) {
                    let mut screen = Screen::of(name);
                    screen.keys(keys);
                    assert_fine_in_every_size(&mut screen, &format!("{name}, {keys}"));
                }
            });
        }
    });
}

/// Everything that takes rows at once: a warning, a long notice, many keys and a filter.
#[test]
fn the_ports_keep_a_row_when_everything_wants_one() {
    let mut state = fixture("state-open-to-anyone");
    state.hosts[0].also_in_ssh_config = true;
    let notice = "A long notice that says what happened and why. ".repeat(9);
    for keys in [
        "enter 2 / 0! enter",
        "enter / 0! enter",
        "enter / 0! enter backtab",
    ] {
        let mut screen = Screen::new(state.clone());
        screen.keys(keys);
        for wide in [40, 60, 80] {
            for high in 12..=24 {
                screen.size = (wide, high);
                screen.app.notice = Some(Notice::new(notice.clone()));
                assert_fine(&mut screen, keys);
                let text = screen.text();
                let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
                let is_said = words.contains("(more: make the terminal higher)")
                    || words.matches("A long").count() == 9;
                assert!(is_said, "the notice is cut without a word\n{text}");
            }
        }
    }
}

/// Names of 64 and of 255 letters, wide ones and ones with parts, and far too many of each.
fn huge() -> State {
    let mut state = fixture("state-main");
    let host = state.hosts[0].clone();
    let names = [
        "a-server-with-a-name-of-sixty-four-letters-that-ends-in-a-number-1".to_string(),
        "數據庫伺服器".repeat(14),
        "e\u{301}".repeat(85),
        format!("{}-1", "x".repeat(253)),
        "👩\u{200d}💻".repeat(20),
    ];
    let label = |number: usize| Label::from(names[number % 5].as_str());
    state.hosts = (0..100)
        .map(|number| {
            let mut host = host.clone();
            host.id = HostId(format!("h{}", number + 1));
            host.name = label(number);
            if number > 3 {
                host.connection = Connection::NotConnected;
            }
            host
        })
        .collect();
    let scan = |count: usize| {
        let Scan::Done { ports, .. } = &host.scan else {
            panic!("no scan");
        };
        let addresses = [
            "0.0.0.0",
            "2001:0db8:85a3:0000:0000:8a2e:0370:7334",
            "fe80::1%enp0s31f6",
        ];
        let port = |number: usize| {
            let mut row = ports[0].clone();
            row.port = 1024 + number as u16;
            row.program = Some(label(number));
            row.addresses = (0..=number % 3)
                .map(|n| Label::from(addresses[n]))
                .collect();
            row
        };
        Scan::done(1_790_000_000, (0..count).map(port).collect())
    };
    state.hosts[0].scan = scan(2000);
    state.local_scan = scan(500);
    let tunnel = state.tunnels[0].clone();
    state.tunnels = (0..200)
        .map(|number| {
            let is_expose = number % 3 == 0;
            Tunnel {
                id: TunnelId(format!("t{number}")),
                // Twelve of the first one.
                host_id: HostId(format!("h{}", if number < 12 { 1 } else { number / 2 })),
                direction: match is_expose {
                    false => Direction::Forward,
                    true => Direction::Expose {
                        asked_for: OpenTo::Anyone,
                        who_can_connect: match number % 9 {
                            0 => WhoCanConnect::Anyone,
                            _ => WhoCanConnect::NotConfirmed,
                        },
                    },
                },
                local_port: 1024 + number,
                server_port: 40_000 + number,
                program: Some(label(number.into())),
                status: match number % 7 {
                    5 => TunnelStatus::NotRunning,
                    6 => TunnelStatus::Reconnecting,
                    _ => TunnelStatus::Open,
                },
                saved: true,
                ..tunnel.clone()
            }
        })
        .collect();
    state.warnings = vec![Warning::LocalNetwork {
        host_ids: state.hosts.iter().map(|host| host.id.clone()).collect(),
    }];
    state
}

#[test]
fn far_too_much_of_everything_still_fits() {
    let state = huge();
    std::thread::scope(|scope| {
        for keys in KEYS {
            let state = state.clone();
            scope.spawn(move || {
                let mut screen = Screen::new(state);
                screen.keys(keys);
                assert_fine_in_every_size(&mut screen, keys);
            });
        }
    });
}

/// Drawing happens for every key and every state, so it must never be felt.
#[test]
fn a_draw_is_quick() {
    const TIMES: u32 = 10;
    let mut slowest = Duration::ZERO;
    for keys in [
        "",
        "enter end",
        "enter 2 end",
        "enter backtab",
        "t end",
        "enter ?",
    ] {
        for size in [(80, 24), (40, 12), (300, 100)] {
            let mut screen = Screen::new(huge());
            screen.keys(keys);
            screen.size = size;
            // The quickest one: the others waited for the other programs of a busy machine.
            let each = (0..TIMES).map(|_| {
                let start = Instant::now();
                let view = view::build(&screen.app, size);
                paint(&view, Colors::On);
                start.elapsed()
            });
            let each = each.min().unwrap();
            println!("{keys:14} {size:?} {each:?}");
            slowest = slowest.max(each);
        }
    }
    // Without optimisation. The program itself takes far less.
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
}

/// Only the pane on the screen has keys, and the way back is one of them.
#[test]
fn one_pane_at_a_time_has_only_its_own_keys() {
    let mut screen = Screen::of("state-main");
    screen.size = (60, 24);
    screen.keys("enter");
    screen.take_effects();
    assert!(!screen.text().contains("Hosts 9"));
    screen.keys("tab");
    assert_eq!(screen.app.pane, Pane::Tunnels);
    screen.keys("tab");
    assert_eq!(screen.app.pane, Pane::Ports);
    screen.keys("esc");
    assert_eq!(screen.app.pane, Pane::Hosts);
    let text = screen.text();
    assert!(
        text.contains("Hosts 9") && !text.contains("Server ports"),
        "{text}"
    );
    for key in ["tab", "backtab", "1", "2", "r"] {
        screen.keys(key);
        assert_eq!(screen.app.pane, Pane::Hosts, "{key}");
    }
    assert_eq!(screen.take_effects(), []);
    // The filter goes before the pane.
    screen.keys("enter / 80! enter esc");
    assert_eq!(screen.app.pane, Pane::Ports);
    assert!(!screen.app.shown_filter().is_on());
    // With both on the screen, tab goes to the hosts, and they keep the keys when the window
    // gets narrow.
    screen.size = (80, 24);
    screen.keys("backtab*2");
    assert_eq!(screen.app.pane, Pane::Hosts);
    screen.size = (40, 24);
    assert!(!screen.text().contains("Server"));
}

/// The one place that knows what a key does is the one that the help is made of.
#[test]
fn the_help_names_every_key_that_works() {
    for (name, keys) in [
        ("state-main", ""),
        ("state-main", "enter down"),
        ("state-main", "enter down*6"),
        ("state-main", "enter 2 down"),
        ("state-main", "enter backtab"),
        ("state-problems", "t"),
    ] {
        for size in [(80, 60), (60, 60), (40, 60), (80, 12)] {
            let mut screen = Screen::of(name);
            screen.keys(keys);
            screen.size = size;
            let view = screen.view();
            screen.keys("?");
            screen.size.1 = 60;
            let words = screen.dialog_words();
            let hints = view.keys.iter().flatten();
            for hint in hints.filter(|hint| hint.key != "?") {
                let line = format!("Sign({:?}, ", hint.key);
                assert!(words.contains(&line), "{line} {words}");
            }
            for (code, _) in &view.more_keys {
                let key = match code {
                    KeyCode::Char(letter) => format!("Sign(\"{letter}\""),
                    KeyCode::BackTab => "shift-tab".into(),
                    KeyCode::PageUp | KeyCode::PageDown => "pgup/pgdn".into(),
                    KeyCode::Home | KeyCode::End => "home/end".into(),
                    KeyCode::Tab => "Sign(\"tab".into(),
                    other => panic!("{other:?} has no name in the help"),
                };
                let is_port_list = matches!(code, KeyCode::Char('1' | '2'));
                let key = if is_port_list { "1 2".into() } else { key };
                assert!(words.contains(&key), "{key} {words}");
            }
        }
    }
}

/// The keys of the list behind it do nothing, and a question of a login waits for its end.
#[test]
fn the_help_is_a_dialog_like_the_others() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter 2 down");
    screen.take_effects();
    screen.keys("? x e t a enter y 1 tab d s");
    assert_eq!(screen.take_effects(), []);
    assert_eq!(screen.app.dialog, Some(Dialog::Help));
    screen.prompt("prompt-code");
    assert_eq!(screen.app.dialog, Some(Dialog::Help));
    screen.keys("?");
    assert!(matches!(screen.app.dialog, Some(Dialog::Login(_))));
}

/// Rows that come and go above the selected one do not move it on the screen.
#[test]
fn the_selected_row_stays_where_it_is() {
    for (keys, size) in [
        ("enter down*40", (80, 24)),
        ("enter 2 down*40", (60, 24)),
        ("enter down*40", (40, 12)),
    ] {
        let mut state = huge();
        let mut screen = Screen::new(state.clone());
        screen.size = size;
        screen.keys(keys);
        let line = |screen: &mut Screen| {
            let lines = screen.lines();
            let row = lines.iter().rposition(|line| line.contains("│> ")).unwrap();
            (row, lines[row].clone())
        };
        let before = line(&mut screen);
        for scan in [&mut state.hosts[0].scan, &mut state.local_scan] {
            let Scan::Done { ports, .. } = scan else {
                panic!("no scan");
            };
            ports.drain(3..8);
        }
        screen.state(state.clone());
        assert_eq!(line(&mut screen), before);
        screen.state(huge());
        assert_eq!(line(&mut screen), before);
    }
    let mut state = huge();
    let mut screen = Screen::new(state.clone());
    screen.keys("t down*40");
    let row = |screen: &mut Screen| {
        let lines = screen.lines();
        let row = lines.iter().position(|line| line.contains("│> ")).unwrap();
        (row, lines[row].clone())
    };
    let before = row(&mut screen);
    state.tunnels.drain(2..9);
    screen.state(state);
    assert_eq!(row(&mut screen), before);
}
