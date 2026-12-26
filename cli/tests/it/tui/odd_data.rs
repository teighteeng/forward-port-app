//! Names and states that are longer, wider or worse than the usual ones.

use app::proto::state::{ClosedReason, Direction, Refusal, TunnelStatus, Warning, WhoCanConnect};
use app::proto::{Label, TunnelId};
use app::tui::draw::Colors;
use app::tui::lists;
use app::tui::text::width;
use ratatui::style::{Color, Modifier};

use super::{Screen, fixture, lines};

fn every_status() -> Vec<TunnelStatus> {
    vec![
        TunnelStatus::Opening,
        TunnelStatus::Checking,
        TunnelStatus::Open,
        TunnelStatus::Reconnecting,
        TunnelStatus::Stopped,
        TunnelStatus::NotRunning,
        TunnelStatus::Closed {
            reason: ClosedReason::OpenedToAnyone,
        },
        TunnelStatus::Refused {
            reason: Refusal::Other,
            ssh_text: Default::default(),
        },
    ]
}

/// Whatever else is true of the tunnel, and however long the other texts are.
#[test]
fn open_to_anyone_is_never_cut_or_left_out() {
    for (who, sign) in [
        (WhoCanConnect::Anyone, "! anyone"),
        (WhoCanConnect::NotConfirmed, "? unknown"),
    ] {
        for status in every_status() {
            // The first scan decides within seconds what that one is.
            if who == WhoCanConnect::NotConfirmed && status == TunnelStatus::Checking {
                continue;
            }
            let mut state = fixture("state-open-to-anyone");
            let tunnel = (state.tunnels.iter_mut())
                .find(|tunnel| lists::maybe_anyone(tunnel))
                .unwrap();
            let Direction::Expose {
                who_can_connect, ..
            } = &mut tunnel.direction
            else {
                panic!("a forward is never open to anyone");
            };
            *who_can_connect = who;
            tunnel.status = status.clone();
            tunnel.program = Some(Label::from(
                "a program with a very long name, longer than all",
            ));
            (tunnel.local_port, tunnel.server_port) = (65535, 65535);
            for keys in ["enter", "enter tab", "enter tab*2"] {
                let mut screen = Screen::new(state.clone());
                let text = screen.keys(keys).text();
                assert!(text.contains(sign), "{status:?}\n{text}");
                // In the list of hosts too.
                assert!(text.contains("!atlas-staging"), "{status:?}\n{text}");
            }
        }
    }
}

#[test]
fn open_to_anyone_is_named_when_its_row_is_out_of_sight() {
    let mut state = fixture("state-open-to-anyone");
    let open = (state.tunnels.iter())
        .find(|tunnel| lists::maybe_anyone(tunnel))
        .unwrap()
        .clone();
    for number in 0..9 {
        let mut tunnel = open.clone();
        tunnel.id = TunnelId::from(format!("more-{number}").as_str());
        state.tunnels.push(tunnel);
    }
    let mut screen = Screen::new(state);
    for keys in ["enter", "tab*2", "down*5", "end"] {
        let text = screen.keys(keys).text();
        let rows = text.matches("! anyone").count();
        let hidden = 10 - rows;
        assert!(rows > 0, "{text}");
        assert!(
            text.contains(&format!("! {hidden} open to anyone")),
            "{text}"
        );
    }
}

const LONG: &str =
    "северный-сервер-数据库服务器-プロダクション-👩‍💻-e\u{301}e\u{301}-replica-0000000002";

/// The right edge of every pane is where it was.
fn assert_frame(screen: &mut Screen) {
    let buffer = screen.buffer(Colors::On);
    let view = screen.view();
    let bottom = buffer.area.height - view.keys.len().max(1) as u16 - view.notice.len() as u16;
    for y in 0..bottom {
        for x in [0, buffer.area.width - 1] {
            let symbol = buffer[(x, y)].symbol();
            let all = lines(&buffer).join("\n");
            assert!("┌┐└┘│├┤".contains(symbol), "{x}, {y}: {symbol:?}\n{all}");
        }
    }
    for line in lines(&buffer) {
        assert_eq!(width(&line), 80, "{line}");
    }
}

#[test]
fn long_and_wide_names_stay_in_their_column() {
    let mut state = fixture("state-main");
    for host in &mut state.hosts {
        host.name = Label::from(LONG);
        if let Some(target) = &mut host.target {
            target.user = Label::from(LONG);
        }
        if let app::proto::state::Scan::Done { ports, .. } = &mut host.scan {
            for port in ports {
                port.program = Some(Label::from(LONG));
                (port.addresses).iter_mut().for_each(|address| {
                    *address = Label::from("2001:0db8:85a3:0000:0000:8a2e:0370:7334%long");
                });
            }
        }
    }
    for tunnel in &mut state.tunnels {
        tunnel.program = Some(Label::from(LONG));
        tunnel.program_before = Some(Label::from(LONG));
    }
    if let app::proto::state::Scan::Done { ports, .. } = &mut state.local_scan {
        for port in ports {
            port.program = Some(Label::from(LONG));
            (port.port, port.addresses) = (
                port.port.saturating_add(50_000),
                vec![Label::from("2001:0db8:85a3:0000:0000:8a2e:0370:7334%long")],
            );
        }
    }
    state.hosts[4].hidden = true;
    state.warnings = vec![Warning::LocalNetwork {
        host_ids: state.hosts.iter().map(|host| host.id.clone()).collect(),
    }];
    for keys in [
        "",
        "/ сервер!",
        "enter",
        "enter down*9",
        "enter down*5 p",
        "enter tab",
        "enter tab*2",
        "enter / 数据库! enter",
        "/ 数据库服务器数据库服务器数据库服务器数据库服务器数据库服务器!",
        "enter 2",
        "enter 2 end",
        "enter 2 / 数据库! enter",
        "enter 2 down p",
        "enter 2 down e",
        "t",
        "t end",
        "t end s",
        "t end p",
        "t down*2 c",
        "t / 数据库服务器数据库服务器数据库服务器数据库服务器数据库服务器!",
        "t / nothing!",
        "t f",
        "t f down enter",
        ",",
        ", down*2 enter",
        "Q",
    ] {
        let mut screen = Screen::new(state.clone());
        assert_frame(screen.keys(keys));
    }
}

/// A program of another user has no name, so nobody knows whether it is still the same one.
#[test]
fn a_program_without_a_name_is_not_called_another_one() {
    let mut state = fixture("state-program-changed");
    let tunnel = &mut state.tunnels[0];
    (tunnel.program, tunnel.program_before) = (None, None);
    let (local, port) = (tunnel.local_port, tunnel.server_port);
    let mut screen = Screen::new(state);
    let text = screen.keys("enter tab").words_from(28);
    let expected = format!(
        "Forward Port does not know which program port {local} on this machine is meant for. \
         Port {port} on atlas-staging would be open to anyone, so it stays closed until you choose."
    );
    assert!(text.contains(&expected), "{text}");
    assert!(!text.contains("Another program"), "{text}");
}

/// Text from outside must not move the cursor or change colours.
#[test]
fn control_characters_do_not_reach_the_terminal() {
    let mut state = fixture("state-main");
    state.hosts[0].name = Label::from("a\u{1b}[31mb\r\n\u{202e}c\u{200b}");
    let mut screen = Screen::new(state);
    screen.keys("enter");
    let text = screen.lines().concat();
    assert!(!text.contains(|c: char| c.is_control()), "{text:?}");
    assert_frame(&mut screen);
}

#[test]
fn colour_is_never_the_only_sign() {
    for name in [
        "state-main",
        "state-worst",
        "state-problems",
        "state-open-to-anyone",
    ] {
        for keys in [
            "",
            "enter down",
            "enter tab*2",
            "enter down*4 p",
            "enter 2",
            "t",
            "t f",
            ",",
        ] {
            let mut screen = Screen::of(name);
            screen.keys(keys);
            for size in [(80, 24), (60, 24), (40, 24), (40, 12)] {
                screen.size = size;
                let colored = screen.buffer(Colors::On);
                let plain = screen.buffer(Colors::Off);
                assert_eq!(lines(&colored), lines(&plain));
                let mut reversed = false;
                for cell in plain.content() {
                    assert_eq!((cell.fg, cell.bg), (Color::Reset, Color::Reset));
                    reversed |= cell.modifier.contains(Modifier::REVERSED);
                }
                // The row of a dialog has its own mark.
                let text = lines(&plain).join("\n");
                let is_marked = reversed || text.contains("│ > ");
                assert!(
                    is_marked,
                    "{name}, {keys}, {size:?}: no selected row\n{text}"
                );
                for cell in colored.content() {
                    // Only the 16 of the terminal, which its owner picks.
                    assert!(!matches!(cell.fg, Color::Rgb(..) | Color::Indexed(_)));
                    assert_eq!(cell.bg, Color::Reset);
                }
            }
        }
    }
}
