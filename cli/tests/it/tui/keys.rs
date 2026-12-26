//! What a key does, and that it does it to the row the user saw.

use app::proto::state::{Connection, Direction, ListeningPort, Scan, TunnelStatus};
use app::proto::{Action, HostId, Label, State, TunnelId};
use app::tui::app::{Command, Effect, Pane};
use app::tui::keyboard;
use app::tui::lists;
use app::tui::view::HostLine;
use app::tui::view::{Body, DetailBody};
use app::tui::words;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::{Screen, fixture};

fn show(id: &str) -> Effect {
    Effect::Send(Action::ShowHost {
        host_id: Some(HostId::from(id)),
        shows_list: Some(true),
    })
}

fn forward(id: &str, server_port: u16, local_port: u16) -> Effect {
    Effect::Send(Action::Forward {
        host_id: HostId::from(id),
        server_port,
        local_port,
    })
}

/// The port in the selected row.
fn selected_port(screen: &mut Screen) -> Option<u16> {
    let Body::Panes {
        detail: Some(detail),
        ..
    } = screen.view().body
    else {
        return None;
    };
    let DetailBody::Lists {
        ports: Some(ports), ..
    } = detail.body
    else {
        return None;
    };
    let row = ports.rows.into_iter().find(|row| row.current)?;
    Some(row.port.parse().unwrap())
}

#[test]
fn moving_through_the_hosts_does_nothing_else() {
    let mut screen = Screen::of("state-main");
    screen.keys("down*20 up*3 home end / birch! enter down*3 esc");
    assert_eq!(screen.take_effects(), []);
    assert!(screen.app.opened.is_none());
}

#[test]
fn enter_opens_and_connects_only_what_is_not_connected() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter");
    assert_eq!(screen.take_effects(), [show("h1")]);
    // Beside an open host, moving still changes nothing.
    screen.keys("backtab tab backtab down*3");
    assert_eq!(screen.take_effects(), []);
    assert_eq!(screen.app.opened, Some(HostId::from("h1")));

    let mut screen = Screen::of("state-main");
    screen.keys("down*4");
    let id = screen.app.hosts.selected.clone().unwrap();
    let state = screen.app.state.as_ref().unwrap();
    let host = state.hosts.iter().find(|host| host.id == id).unwrap();
    assert_eq!(host.connection, Connection::NotConnected);
    screen.keys("enter");
    let connect = Effect::Send(Action::Connect {
        host_id: id.clone(),
    });
    assert_eq!(screen.take_effects(), [show(&id.0), connect]);
}

#[test]
fn the_selection_follows_its_port_when_the_list_changes() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter down*9");
    screen.take_effects();
    let port = selected_port(&mut screen).unwrap();
    // Another program starts, on a lower port.
    screen.change(|state| {
        let Scan::Done { ports, .. } = &mut state.hosts[0].scan else {
            panic!("no scan");
        };
        let mut new = ports[0].clone();
        new.port = 1;
        ports.insert(0, new);
    });
    assert_eq!(selected_port(&mut screen), Some(port));
    screen.keys("enter");
    assert_eq!(screen.take_effects(), [forward("h1", port, port)]);
}

#[test]
fn enter_never_hits_the_row_that_took_the_place() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter down*9");
    screen.take_effects();
    let port = selected_port(&mut screen).unwrap();
    let Scan::Done { ports, .. } = &screen.app.state.as_ref().unwrap().hosts[0].scan else {
        panic!("no scan");
    };
    let next = ports
        .iter()
        .map(|row| row.port)
        .find(|&next| next > port)
        .unwrap();
    screen.change(|state| {
        let Scan::Done { ports, .. } = &mut state.hosts[0].scan else {
            panic!("no scan");
        };
        ports.retain(|row| row.port != port);
    });
    assert_eq!(selected_port(&mut screen), None);
    screen.keys("enter p x");
    assert_eq!(screen.take_effects(), []);
    assert!(!screen.text().contains("enter forward"));
    // The next step goes to the row that is there now.
    screen.keys("down");
    assert_eq!(selected_port(&mut screen), Some(next));
}

/// The list changes between the last picture and the key.
#[test]
fn a_key_means_what_the_picture_said() {
    let mut screen = Screen::of("state-main");
    screen.keys("down");
    let seen = screen.view();
    let Body::Panes {
        hosts: Some(hosts), ..
    } = &seen.body
    else {
        panic!("no hosts");
    };
    let is_current = |line: &&HostLine| matches!(line, HostLine::Host { current: true, .. });
    assert!(format!("{:?}", hosts.rows.iter().find(is_current)).contains("pine-metrics"));
    screen.change(|state| state.hosts.reverse());
    let id = screen.app.hosts.selected.clone().unwrap();
    screen.press_on(&seen, KeyCode::Enter);
    assert_eq!(screen.take_effects(), [show(&id.0)]);

    // Two tunnels at once must not come from one row.
    let mut screen = Screen::of("state-main");
    screen.keys("enter tab*2");
    let seen = screen.view();
    let id = screen.app.tunnels.selected.clone().unwrap();
    screen.take_effects();
    screen.change(|state| state.tunnels.retain(|tunnel| tunnel.id != id));
    screen.press_on(&seen, KeyCode::Char('x'));
    let stop = Effect::Send(Action::Stop { tunnel_id: id });
    assert_eq!(screen.take_effects(), [stop]);
    screen.keys("x");
    assert_eq!(screen.take_effects(), []);
}

#[test]
fn a_tunnel_stops_from_both_lists() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter down*6");
    screen.take_effects();
    screen.keys("x");
    let from_port = screen.take_effects();
    assert!(matches!(
        &from_port[..],
        [Effect::Send(Action::Stop { .. })]
    ));
    screen.keys("backtab x");
    let from_tunnel = screen.take_effects();
    assert!(matches!(
        &from_tunnel[..],
        [Effect::Send(Action::Stop { .. })]
    ));
}

/// It is older than the program that ssh reaches now.
#[test]
fn a_tunnel_to_a_program_that_ssh_does_not_reach_any_more_stays_at_its_row() {
    let mut state = fixture("state-same-port-twice");
    let port_id = |state: &State, program: &str| {
        let host = state
            .hosts
            .iter()
            .find(|h| h.id == HostId::from("h2"))
            .unwrap();
        let rows = lists::ports(&host.scan, "");
        let row = |(_, row): &&(_, &ListeningPort)| row.program == Some(program.into());
        let row = rows.iter().find(row).unwrap().1.clone();
        (host.clone(), row)
    };
    let (pine, node) = port_id(&state, "node");
    let (_, java) = port_id(&state, "java");
    assert!(node.not_reached && !java.not_reached);
    let mut tunnel = (fixture("state-main").tunnels.into_iter())
        .find(|tunnel| tunnel.direction == Direction::Forward)
        .unwrap();
    (tunnel.host_id, tunnel.server_port) = (pine.id.clone(), 8080);
    tunnel.status = TunnelStatus::Open;
    for (program, at_node) in [(Some("node"), true), (Some("java"), false), (None, false)] {
        tunnel.program = program.map(Label::from);
        state.tunnels = vec![tunnel.clone()];
        let has_it = |row| !lists::forwards_of(&state, &pine, row).is_empty();
        assert_eq!(
            (has_it(&node), has_it(&java)),
            (at_node, !at_node),
            "{program:?}"
        );
        let footer = words::port(&node, Some(&java), has_it(&node));
        assert_eq!(footer.starts_with("ssh reaches java"), !at_node, "{footer}");
    }
}

#[test]
fn a_refused_tunnel_can_be_retried() {
    let mut screen = Screen::of("state-forward-refused");
    screen.keys("enter tab*2");
    screen.take_effects();
    assert!(screen.text().contains("enter retry"));
    screen.keys("enter");
    let effects = screen.take_effects();
    assert!(matches!(&effects[..], [Effect::Send(Action::Start { .. })]));
}

#[test]
fn a_local_port_is_picked() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter down*4 p");
    let port = screen.take_effects().pop();
    assert_eq!(port, Some(show("h1")));
    // The first digit replaces the suggestion.
    screen.keys("9001! q enter");
    let effects = screen.take_effects();
    assert!(
        matches!(
            &effects[..],
            [Effect::Send(Action::Forward {
                local_port: 9001,
                ..
            })]
        ),
        "{effects:?}"
    );
    assert!(screen.app.dialog.is_none());
    screen.keys("p esc");
    assert_eq!(screen.take_effects(), []);
}

#[test]
fn a_port_is_forwarded_by_number_without_a_scan() {
    let mut screen = Screen::of("state-no-scan-tool");
    screen.keys("down*2 enter");
    let id = screen.app.opened.clone().unwrap();
    screen.take_effects();
    screen.keys("p 5432! enter");
    assert_eq!(screen.take_effects(), [forward(&id.0, 5432, 5432)]);
    screen.keys("p 5432! tab 15432! enter");
    assert_eq!(screen.take_effects(), [forward(&id.0, 5432, 15432)]);
    for wrong in ["0!", "65536!", "999999999!", "backspace", ""] {
        screen.keys(&format!("p {wrong} enter"));
        assert_eq!(screen.take_effects(), [], "{wrong}");
        assert!(screen.app.dialog.is_some());
        screen.keys("esc");
    }
}

#[test]
fn letters_of_a_filter_are_not_keys() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter / qrxp!");
    screen.take_effects();
    assert_eq!(screen.app.port_filter.text, "qrxp");
    screen.keys("backspace*4 node! enter");
    let port = selected_port(&mut screen);
    assert!(port.is_some());
    assert!(screen.text().contains("esc clear filter"));
    screen.keys("esc");
    assert!(!screen.app.port_filter.is_on());
    // It stays on the row it had found.
    assert_eq!(selected_port(&mut screen), port);
    // The other list has its own.
    screen.keys("backtab*2 / maple! enter");
    assert_eq!(screen.app.pane, Pane::Hosts);
    assert!(!screen.app.port_filter.is_on() && screen.app.host_filter.is_on());
}

#[test]
fn quit_leaves_the_tunnels() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter q");
    assert_eq!(screen.take_effects(), [show("h1"), Effect::Quit]);
}

#[test]
fn control_keys_and_key_releases() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter p");
    let view = screen.view();
    let press = |code, modifiers| keyboard::command(&view, KeyEvent::new(code, modifiers));
    let c = |c| press(KeyCode::Char(c), KeyModifiers::CONTROL);
    assert_eq!(c('c'), Some(Command::Quit));
    assert_eq!(c('z'), Some(Command::Suspend));
    assert_eq!(c('p'), None);
    assert_eq!(press(KeyCode::Char('1'), KeyModifiers::ALT), None);
    let mut release = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    release.kind = KeyEventKind::Release;
    assert_eq!(keyboard::command(&view, release), None);
}

/// Every hint has a key that does something, and no key has two meanings on one screen.
#[test]
fn every_key_that_is_shown_works() {
    for name in [
        "state-main",
        "state-worst",
        "state-problems",
        "state-open-to-anyone",
    ] {
        for keys in [
            "",
            "enter",
            "enter down",
            "enter tab",
            "enter tab*2",
            "enter 2",
            "enter 2 down",
            "enter 2 v end",
            "t",
            "t end",
            "t f",
            ",",
            ", down*2 enter",
        ] {
            let mut screen = Screen::of(name);
            let view = screen.keys(keys).view();
            let dialog = view.dialog.iter().flat_map(|dialog| &dialog.keys);
            let hints = dialog.chain(&view.keys).flatten();
            let mut commands: Vec<_> = hints
                .inspect(|hint| assert!(!hint.commands.is_empty(), "{hint:?}"))
                .flat_map(|hint| &hint.commands)
                .chain(&view.more_keys)
                .collect();
            commands.dedup();
            for (number, (key, command)) in commands.iter().enumerate() {
                let other = commands[..number].iter().find(|(other, _)| other == key);
                let is_same = other.is_none_or(|(_, other)| other == command);
                assert!(is_same, "{name}, {keys}: {command:?} and {other:?}");
            }
        }
    }
}

#[test]
fn a_tunnel_that_is_gone_is_not_stopped() {
    let mut state = fixture("state-main");
    let id = TunnelId::from("other");
    let mut other = state.tunnels[0].clone();
    other.id = id.clone();
    other.status = TunnelStatus::Stopped;
    state.tunnels.push(other);
    let mut screen = Screen::new(state);
    screen.keys("enter tab*2 end");
    screen.take_effects();
    screen.change(|state| state.tunnels.retain(|tunnel| tunnel.id != id));
    screen.keys("x enter");
    let effects = screen.take_effects();
    let is_about_it = |effect: &Effect| {
        matches!(effect, Effect::Send(Action::Stop { tunnel_id } | Action::Start { tunnel_id })
            if *tunnel_id == id)
    };
    assert!(!effects.iter().any(is_about_it), "{effects:?}");
}
