//! What the user can do with tunnels, settings and hidden hosts, and what a key must never do.

use std::time::Duration;

use app::proto::action::{OpenTo, ShownProgram};
use app::proto::reply::{Error, Field, ValueProblem, cannot_look};
use app::proto::state::{
    CannotTell, ClosedReason, ConnectFailure, Connection, Direction, FileProblem, Refusal, Scan,
    TunnelStatus, Warning, WhoCanConnect,
};
use app::proto::{
    Action, DaemonMessage, ForeignText, HostId, Label, Outcome, Prompt, State, TunnelId,
};
use app::tui::app::{Dialog, Effect, Pane};
use app::tui::view::{Body, DetailBody, View};
use app::tui::words::Down;
use crossterm::event::KeyCode;

use super::{Screen, fixture, message};

const SECOND: Duration = Duration::from_secs(1);

fn failed(error: Error) -> Outcome {
    Outcome::Failed {
        error,
        ssh_text: ForeignText::default(),
    }
}

const DONE: Outcome = Outcome::Done {
    host_id: None,
    tunnel_id: None,
};

fn expose(local_port: u16, server_port: u16, open_to: OpenTo) -> Action {
    Action::Expose {
        host_id: HostId::from("h1"),
        local_port,
        server_port,
        open_to,
        program: match open_to {
            OpenTo::Anyone => shown(Some("python3")),
            OpenTo::ServerOnly => None,
        },
    }
}

fn shown(name: Option<&str>) -> Option<ShownProgram> {
    let name = name.map(Label::from);
    Some(ShownProgram { name })
}

fn would_open() -> Outcome {
    failed(Error::Closed {
        reason: ClosedReason::WouldOpenToAnyone,
        tunnel_id: None,
    })
}

/// After the keys that got the screen to where the test starts.
fn after(fixture: &str, keys: &str) -> Screen {
    let mut screen = Screen::of(fixture);
    screen.keys(keys).view();
    screen.take_effects();
    screen
}

/// The one action of the last keys.
fn action(screen: &mut Screen) -> Action {
    match &screen.take_effects()[..] {
        [Effect::Send(action)] => action.clone(),
        other => panic!("not one action: {other:?}\n{}", screen.text()),
    }
}

/// The question on the screen has been there long enough.
fn read(screen: &mut Screen) -> &mut Screen {
    screen.view();
    screen.wait(SECOND);
    screen
}

fn other_program(state: &mut State, port: u16, name: &str) {
    let Scan::Done { ports, .. } = &mut state.local_scan else {
        panic!("no scan");
    };
    let row = ports.iter_mut().find(|row| row.port == port).unwrap();
    row.program = Some(Label::from(name));
}

/// It is closed, says why, and the next keys do nothing until enter.
fn assert_interrupted(screen: &mut Screen, why: &str) {
    assert!(screen.app.dialog.is_none(), "{}", screen.text());
    let text = screen.words_from(0);
    assert!(text.contains(why), "{text}");
    screen.keys("y x e s p a down");
    assert_eq!(screen.take_effects(), []);
    assert!(screen.app.dialog.is_none());
    assert!(screen.words_from(0).contains(why));
    screen.keys("enter");
    assert!(!screen.app.interrupted);
    assert_eq!(screen.take_effects(), []);
}

// This machine

#[test]
fn a_port_of_this_machine_is_exposed_to_the_server_only() {
    let mut screen = after("state-main", "enter 2 down");
    screen.keys("enter");
    assert_eq!(action(&mut screen), expose(4000, 4000, OpenTo::ServerOnly));
    screen.keys("p 80! enter");
    assert_eq!(action(&mut screen), expose(4000, 80, OpenTo::ServerOnly));
    assert!(screen.app.dialog.is_none());
    // The number of the other side follows the first one, until the user types it.
    let mut screen = Screen::new({
        let mut state = fixture("state-main");
        state.local_scan = Scan::NoTool;
        state
    });
    screen.keys("enter 2 p 5000!");
    screen.take_effects();
    screen.keys("enter");
    assert_eq!(action(&mut screen), expose(5000, 5000, OpenTo::ServerOnly));
    screen.keys("p 5000! tab 80! enter");
    assert_eq!(action(&mut screen), expose(5000, 80, OpenTo::ServerOnly));
}

/// A key of one tab does not reach the other one.
#[test]
fn both_tabs_keep_their_own_row_and_filter() {
    let mut screen = after(
        "state-main",
        "enter down*3 / nginx! enter 2 down / python! enter",
    );
    assert_eq!(screen.app.port_filter.text, "nginx");
    assert_eq!(screen.app.local_filter.text, "python");
    let port = |screen: &Screen| screen.app.local_ports.selected.as_ref().unwrap().port;
    assert_eq!(port(&screen), 4000);
    screen.keys("1");
    assert_eq!(screen.app.ports.selected.as_ref().unwrap().port, 443);
    screen.keys("2 enter");
    assert_eq!(action(&mut screen), expose(4000, 4000, OpenTo::ServerOnly));
    // The filter finds the ports of the system too.
    screen.keys("esc / rapport! enter");
    assert_eq!(port(&screen), 49152);
    // Another host starts with nothing of it.
    screen.keys("backtab*2 down enter 2");
    assert!(!screen.app.local_filter.is_on());
}

/// The rescan is of the list that shows.
#[test]
fn a_rescan_is_of_the_list_that_shows() {
    let mut screen = after("state-main", "enter r");
    let host_id = Some(HostId::from("h1"));
    let mut again = after("state-main", "enter");
    again.keys("r");
    assert_eq!(action(&mut again), Action::Scan { host_id });
    screen.keys("2 r");
    assert_eq!(action(&mut screen), Action::Scan { host_id: None });
}

// Open to anyone

/// The one rule for every question of this kind, see `seen.rs`.
#[test]
fn only_y_opens_a_port_to_anyone_and_only_after_reading() {
    let tunnel = fixture("state-program-changed").tunnels[0].clone();
    let to_anyone = Action::AllowAnyone {
        tunnel_id: tunnel.id,
        program: Some(ShownProgram {
            name: tunnel.program,
        }),
    };
    let cases = [
        (
            "state-main",
            "enter 2 down e",
            expose(4000, 4000, OpenTo::Anyone),
        ),
        (
            "state-program-changed",
            "enter backtab e",
            to_anyone.clone(),
        ),
        ("state-program-changed", "enter 2 down e", to_anyone.clone()),
        ("state-program-changed", "t e", to_anyone),
    ];
    for (name, keys, yes) in cases {
        let mut screen = after(name, keys);
        assert!(
            matches!(screen.app.dialog, Some(Dialog::Anyone(_))),
            "{keys}"
        );
        screen.keys("y");
        assert_eq!(screen.take_effects(), [], "{name}, {keys}");
        assert!(screen.dialog_words().contains("came too early"));
        read(&mut screen).keys("y");
        assert_eq!(action(&mut screen), yes, "{name}, {keys}");
        assert!(screen.app.dialog.is_none());

        for no in ["enter", "esc"] {
            let mut screen = after(name, keys);
            read(&mut screen).keys(no);
            assert_eq!(screen.take_effects(), [], "{name}, {keys}");
            assert!(screen.app.dialog.is_none());
        }
        // Nothing else says yes.
        let mut screen = after(name, keys);
        read(&mut screen).keys("Y e a o x q t 1 2 down");
        assert_eq!(screen.take_effects(), [], "{name}, {keys}");
        assert!(screen.app.dialog.is_some());
    }
}

/// In a terminal that shows a part of the question, y moves on to the rest.
#[test]
fn y_does_not_count_before_the_last_line_was_there() {
    let mut screen = after("state-program-changed", "enter backtab e");
    for _ in 0..20 {
        let view = app::tui::view::build(&screen.app, (40, 8));
        screen.app.drawn(&view, screen.now);
        screen.wait(SECOND * 2);
        let is_all = view.dialog.as_ref().is_some_and(|dialog| dialog.below == 0);
        screen.press_on(&view, KeyCode::Char('y'));
        if !is_all {
            assert_eq!(screen.take_effects(), []);
            continue;
        }
        assert!(matches!(action(&mut screen), Action::AllowAnyone { .. }));
        return;
    }
    panic!("the end never shows");
}

#[test]
fn the_server_only_is_the_other_choice() {
    let mut screen = after("state-main", "enter 2 down e");
    screen.keys("s");
    assert_eq!(action(&mut screen), expose(4000, 4000, OpenTo::ServerOnly));
    // Not when the server does not do that.
    let mut screen = after("state-main", "enter 2 down");
    screen.keys("enter").refuse("reply-would-open-to-anyone");
    screen.keys("s");
    assert_eq!(screen.take_effects(), []);
    read(&mut screen).keys("y");
    assert_eq!(action(&mut screen), expose(4000, 4000, OpenTo::Anyone));
}

/// The daemon takes the program that is there at that moment.
#[test]
fn a_yes_is_never_for_another_program() {
    let same = "is not the same any more";
    let mut screen = after("state-main", "enter 2 down e");
    read(&mut screen).change(|state| other_program(state, 3000, "deno"));
    assert!(screen.app.dialog.is_some(), "that is another port");
    screen.change(|state| other_program(state, 4000, "ruby"));
    assert_interrupted(&mut screen, same);

    // Also when it has stopped.
    let mut screen = after("state-main", "enter 2 down e");
    screen.change(|state| {
        let Scan::Done { ports, .. } = &mut state.local_scan else {
            panic!("no scan");
        };
        ports.retain(|row| row.port != 4000);
    });
    assert_interrupted(&mut screen, same);

    // And for one that is closed because of that.
    let mut screen = after("state-program-changed", "t e");
    read(&mut screen).change(|state| state.tunnels[0].program = Some(Label::from("perl")));
    assert_interrupted(&mut screen, same);

    // The key was pressed before the next picture.
    let mut screen = after("state-main", "enter 2 down e");
    let seen = read(&mut screen).view();
    screen.change(|state| other_program(state, 4000, "ruby"));
    screen.press_on(&seen, KeyCode::Char('y'));
    assert_eq!(screen.take_effects(), []);
    let mut screen = after("state-program-changed", "enter backtab");
    let seen = screen.view();
    screen.change(|state| state.tunnels[0].program = Some(Label::from("perl")));
    screen.press_on(&seen, KeyCode::Char('e'));
    assert!(
        screen.app.dialog.is_none(),
        "it would ask about the old one"
    );
    assert!(screen.words_from(0).contains(same));
}

/// The daemon compares it at the moment of opening: a scan can be an hour old by then.
#[test]
fn a_yes_names_the_program_that_the_question_showed() {
    let set = |state: &mut State, is_there, name: Option<&str>| {
        let Scan::Done { ports, .. } = &mut state.local_scan else {
            panic!("no scan");
        };
        ports.retain(|row| row.port != 4000 || is_there);
        for row in ports.iter_mut().filter(|row| row.port == 4000) {
            row.program = name.map(Label::from);
        }
    };
    let new = "state-main";
    let closed = "state-program-changed";
    // Which question, what is there now, and what the daemon gets.
    let cases = [
        (new, true, Some("ruby"), shown(Some("ruby"))),
        (new, true, None, shown(None)),
        (closed, true, None, shown(None)),
        // The first one that comes is meant, and the question says so.
        (closed, false, None, None),
    ];
    for (fixture_name, is_there, name, wanted) in cases {
        let mut state = fixture(fixture_name);
        let keys = match fixture_name == new {
            true => "enter 2 down e",
            false => {
                state.tunnels[0].local_port = 4000;
                state.tunnels[0].program = None;
                state.tunnels[0].program_before = None;
                "t e"
            }
        };
        set(&mut state, is_there, name);
        let mut screen = Screen::new(state);
        screen.keys(keys).take_effects();
        read(&mut screen);
        let words = screen.dialog_words();
        match name {
            Some(name) => assert!(words.contains(name), "{words}"),
            None if is_there => assert!(words.contains("cannot see which program"), "{words}"),
            None => assert!(words.contains("the first program that comes"), "{words}"),
        }
        screen.keys("y");
        let (Action::Expose { program, .. } | Action::AllowAnyone { program, .. }) =
            action(&mut screen)
        else {
            panic!("another action");
        };
        assert_eq!(program, wanted, "{fixture_name}, {name:?}");
    }
}

/// The daemon found another program, so nothing is open. No new question by itself: the list
/// may still name the one from before.
#[test]
fn a_yes_that_came_too_late_says_so() {
    let mut screen = after("state-main", "enter 2 down e");
    read(&mut screen).keys("y");
    let yes = action(&mut screen);
    let error = Error::Closed {
        reason: ClosedReason::ProgramChanged,
        tunnel_id: None,
    };
    screen.answer(yes, failed(error));
    assert!(screen.app.dialog.is_none());
    let words = screen.words_from(0);
    let same = "The program on port 4000 of this machine is not the same any more. Nothing was";
    assert!(words.contains(same), "{words}");
    assert!(!words.contains("question was closed"), "{words}");
}

#[test]
fn a_host_that_is_in_the_ssh_config_too_says_which_one_is_used() {
    let sentence = "Your SSH config also has a host spruce-api. This one is used here.";
    let mut screen = after("state-host-added-same-name", "/ spruce! enter*2");
    let mut words = screen.words_from(28);
    screen.change(|state| {
        let host = state.hosts.last_mut().unwrap();
        host.connection = Connection::Connected { response_ms: 24 };
    });
    words += &screen.words_from(28);
    assert_eq!(words.matches(sentence).count(), 2, "{words}");
    let mut other = after("state-host-added", "/ spruce! enter*2");
    assert!(!other.words_from(28).contains("Your SSH config"));
}

/// Enter does not ask again, so its key says it, and a sentence too.
#[test]
fn enter_says_when_it_opens_a_port_to_anyone_again() {
    let refused = TunnelStatus::Refused {
        reason: Refusal::Other,
        ssh_text: ForeignText::default(),
    };
    let cases = [
        (TunnelStatus::NotRunning, "enter start"),
        (TunnelStatus::Stopped, "enter start"),
        (refused, "enter retry"),
    ];
    for (status, key) in cases {
        for (asked_for, is_said) in [(OpenTo::Anyone, true), (OpenTo::ServerOnly, false)] {
            let mut state = fixture("state-program-changed");
            state.tunnels.truncate(1);
            let tunnel = &mut state.tunnels[0];
            tunnel.host_id = "h1".into();
            tunnel.status = status.clone();
            tunnel.direction = Direction::Expose {
                asked_for,
                who_can_connect: WhoCanConnect::Nobody,
            };
            let mut screen = Screen::new(state);
            for keys in ["t", "esc enter backtab"] {
                screen.keys(keys);
                // One that does not run is only in the list of all.
                if status == TunnelStatus::NotRunning && keys != "t" {
                    continue;
                }
                let words = screen.words_from(0);
                assert!(words.contains(key), "{words}");
                let has = |text: &str| words.contains(text) == is_said;
                assert!(has(&format!("{key}, open to anyone")), "{words}");
                assert!(has("to anyone."), "{status:?} {words}");
            }
        }
    }
}

#[test]
fn a_question_about_a_tunnel_goes_away_with_it() {
    // Name, keys, and whether the answer needs no reading.
    let cases = [
        ("state-program-changed", "t e"),
        ("state-expose-refused", "enter backtab p"),
        ("state-main", "t end s"),
        ("state-main", "t end p"),
    ];
    for (name, keys) in cases {
        for is_gone in [true, false] {
            let mut screen = after(name, keys);
            assert!(screen.app.dialog.is_some(), "{keys}");
            let id = screen.app.all.selected.clone();
            let id = id.or(screen.app.tunnels.selected.clone()).unwrap();
            screen.change(|state| match is_gone {
                true => state.tunnels.retain(|tunnel| tunnel.id != id),
                false => {
                    let mut tunnels = state.tunnels.iter_mut();
                    tunnels.find(|tunnel| tunnel.id == id).unwrap().status =
                        TunnelStatus::Reconnecting;
                }
            });
            let why = match is_gone {
                true => "is no longer in the list, so the question was closed",
                false => "has changed, so the question was closed",
            };
            assert_interrupted(&mut screen, why);
        }
    }
}

#[test]
fn a_question_goes_away_with_the_connection_of_its_host() {
    let mut screen = after("state-main", "enter 2 down e");
    screen.change(|state| state.hosts[0].connection = Connection::Dropped);
    assert_interrupted(&mut screen, "atlas-staging is not connected any more.");
}

// Replies

/// Whatever the user does by then, nothing opens over it.
#[test]
fn a_reply_never_opens_a_question_over_something_else() {
    for keys in [
        "/",
        "p",
        "e",
        "1",
        "backtab",
        "backtab*2",
        "backtab*2 a",
        "backtab*2 ,",
        "t",
        "t f",
        "t /",
        "Q",
    ] {
        let mut screen = after("state-main", "enter 2 down enter");
        screen.keys(keys);
        screen.take_effects();
        let before = format!("{:?}", screen.app.dialog);
        screen.answer(expose(4000, 4000, OpenTo::ServerOnly), would_open());
        assert_eq!(format!("{:?}", screen.app.dialog), before, "{keys}");
        let text = screen.words_from(0);
        assert!(text.contains("Nothing is open."), "{keys}: {text}");
    }
    // Not over a question of a login, and not when one waits.
    let mut screen = after("state-main", "enter 2 down enter");
    let DaemonMessage::Prompt(prompt) = message("prompt-code") else {
        panic!("no prompt");
    };
    screen.app.prompt(Prompt {
        action_id: "other".into(),
        ..prompt
    });
    screen.answer(expose(4000, 4000, OpenTo::ServerOnly), would_open());
    assert!(matches!(screen.app.dialog, Some(Dialog::Login(_))));

    let mut screen = after("state-main", "enter 2 down enter");
    screen.answer(expose(4000, 4000, OpenTo::ServerOnly), would_open());
    assert!(matches!(screen.app.dialog, Some(Dialog::Anyone(_))));
}

/// One function knows every field, and this goes through all of them.
#[test]
fn a_question_of_a_login_waits_while_somebody_types() {
    let fields = [
        ("state-main", "/"),
        ("state-main", "enter /"),
        ("state-main", "enter 2 /"),
        ("state-main", "t /"),
        ("state-main", "a"),
        ("state-main", ", enter"),
        ("state-main", "enter down*4 p"),
        ("state-main", "enter 2 down p"),
        ("state-main", "t end p"),
        ("state-no-scan-tool", "down*2 enter p"),
    ];
    for (name, keys) in fields {
        let mut screen = after(name, keys);
        assert!(screen.app.is_typing() && screen.view().typing, "{keys}");
        let before = screen.app.dialog.as_ref().map(std::mem::discriminant);
        let DaemonMessage::Prompt(prompt) = message("prompt-code") else {
            panic!("no prompt");
        };
        screen.app.prompt(prompt);
        screen.keys("7! backspace");
        let now = screen.app.dialog.as_ref().map(std::mem::discriminant);
        assert_eq!(now, before, "{keys}");
        assert!(
            !matches!(screen.app.dialog, Some(Dialog::Login(_))),
            "{keys}"
        );
        // And comes as soon as they are done.
        for _ in 0..2 {
            if !matches!(screen.app.dialog, Some(Dialog::Login(_))) {
                screen.keys("esc");
            }
        }
        assert!(
            matches!(screen.app.dialog, Some(Dialog::Login(_))),
            "{keys}"
        );
    }
}

/// The view and the program must agree on it, or letters turn into keys.
#[test]
fn every_screen_with_a_field_takes_letters() {
    for file in ["state-main", "state-worst", "state-problems"] {
        for keys in [
            "",
            "/",
            "enter",
            "enter /",
            "enter 2 /",
            "t",
            "t /",
            "t f",
            ",",
            ", enter",
            "a",
            "Q",
            "enter p",
            "enter 2 e",
            "t end p",
            "t end s",
            ", down*2 enter",
        ] {
            let mut screen = after(file, keys);
            assert_eq!(
                screen.app.is_typing(),
                screen.view().typing,
                "{file}, {keys}"
            );
        }
    }
}

// Tunnels

#[test]
fn tunnels_are_saved_forgotten_and_reconnect() {
    let change = |id: &str, saved, auto_reconnect| Action::ChangeTunnel {
        tunnel_id: TunnelId::from(id),
        saved,
        auto_reconnect,
        start_at_login: None,
    };
    let mut screen = after("state-main", "t");
    screen.keys("s");
    assert_eq!(action(&mut screen), change("t1", Some(false), None));
    screen.keys("a");
    assert_eq!(action(&mut screen), change("t1", None, Some(false)));
    // Only a saved one keeps that.
    screen.keys("down a");
    assert_eq!(screen.take_effects(), []);
    screen.keys("s");
    assert_eq!(action(&mut screen), change("t2", Some(true), None));

    // One that does not run would be gone, so that asks.
    screen.keys("end s");
    assert_eq!(screen.take_effects(), []);
    screen.keys("enter");
    assert!(screen.app.dialog.is_none());
    assert_eq!(screen.take_effects(), []);
    screen.keys("s y");
    assert_eq!(action(&mut screen), change("t6", Some(false), None));
    screen.keys("a");
    assert_eq!(action(&mut screen), change("t6", None, Some(true)));
    screen.keys("enter");
    let tunnel_id = TunnelId::from("t6");
    assert_eq!(action(&mut screen), Action::Start { tunnel_id });
}

#[test]
fn an_address_is_copied_and_opened() {
    let copied = |keys: &str| {
        let mut screen = after("state-main", keys);
        screen.keys("c").take_effects()
    };
    let copy = |text: &str| vec![Effect::Copy(text.into())];
    assert_eq!(copied("t"), copy("localhost:5432"));
    assert_eq!(copied("enter down*6"), copy("localhost:5432"));
    // Of a port on the server, for a program there.
    assert_eq!(copied("t down*2"), copy("localhost:3000"));
    let mut screen = after("state-main", "t down*2");
    assert!(
        screen
            .keys("c")
            .words_from(0)
            .contains("for programs on atlas-staging")
    );
    assert_eq!(screen.keys("o").take_effects(), copy("localhost:3000"));

    let mut screen = after("state-main", "t");
    let open = |url: &str| [Effect::OpenUrl(url.into())];
    assert_eq!(
        screen.keys("o").take_effects(),
        open("http://localhost:5432")
    );
    screen.app.cannot_open("http://localhost:5432");
    assert!(screen.words_from(0).contains("Open it by hand"));
    screen.change(|state| state.tunnels[0].server_port = 443);
    let effects = screen.keys("o").take_effects();
    assert_eq!(effects, open("https://localhost:5432"));
}

#[test]
fn another_port_must_be_free_in_the_list() {
    let mut screen = after("state-main", "t end up p");
    // The number that it has now is no change, and no other tunnel has it.
    screen.keys("6379! enter");
    assert_eq!(screen.take_effects(), []);
    let text = screen.dialog_words();
    let taken = "! Port 6379 on this machine belongs to the tunnel localhost:6379 to redis-server \
                 at atlas-staging.";
    assert!(
        text.contains(taken) && text.contains("Local port 6379"),
        "{text}"
    );
    screen.keys("ctrl-u 6380! enter");
    let change = Action::ChangePort {
        tunnel_id: TunnelId::from("t5"),
        port: 6380,
    };
    assert_eq!(action(&mut screen), change);
    assert!(screen.app.dialog.is_none());

    // On the server only the ports of the same host count, and none of this machine.
    let mut screen = after("state-main", "t end p 3000!");
    screen.keys("enter");
    assert!(matches!(
        action(&mut screen),
        Action::ChangePort { port: 3000, .. }
    ));
    let mut state = fixture("state-main");
    let host_id = state.tunnels[2].host_id.clone();
    state.tunnels.last_mut().unwrap().host_id = host_id;
    let mut screen = Screen::new(state);
    screen.keys("t end p 3000! enter");
    let text = screen.dialog_words();
    assert!(
        text.contains("! Port 3000 on atlas-staging belongs to"),
        "{text}"
    );
    // A saved one that does not run counts too.
    let mut screen = after("state-main", "t");
    screen.change(|state| state.tunnels[0].status = TunnelStatus::Stopped);
    screen.keys("home p 8443! enter");
    let text = screen.dialog_words();
    assert!(text.contains("the saved tunnel localhost:8443"), "{text}");
}

#[test]
fn another_port_that_opens_to_anyone_asks_first() {
    let mut state = fixture("state-main");
    state.tunnels.last_mut().unwrap().direction = Direction::Expose {
        asked_for: OpenTo::Anyone,
        who_can_connect: WhoCanConnect::Nobody,
    };
    let mut screen = Screen::new(state);
    screen.keys("t end p 8026! enter");
    screen.take_effects();
    assert!(matches!(screen.app.dialog, Some(Dialog::Anyone(_))));
    screen.keys("y");
    assert_eq!(screen.take_effects(), []);
    read(&mut screen).keys("y");
    let change = Action::ChangePort {
        tunnel_id: TunnelId::from("t6"),
        port: 8026,
    };
    assert_eq!(action(&mut screen), change);
}

/// The Mac app says it in the same words.
#[test]
fn a_tunnel_that_does_not_reconnect_says_so() {
    let lost = "Its connection was lost, and it does not reconnect by itself.";
    let mut state = fixture("state-main");
    state.tunnels[0].status = TunnelStatus::Stopped;
    let mut screen = Screen::new(state);
    screen.keys("enter");
    assert!(!screen.words_from(28).contains(lost));
    screen.change(|state| state.tunnels[0].auto_reconnect = false);
    assert!(screen.words_from(28).contains(lost));
    // The message of the host says it then.
    screen.change(|state| state.hosts[0].connection = Connection::Dropped);
    assert!(!screen.words_from(28).contains(lost));
}

/// Whatever has ended the connection, the stopped tunnels open again with it, and nothing asks.
#[test]
fn a_key_that_connects_says_that_a_port_opens_to_anyone() {
    let failed = Connection::Failed {
        reason: ConnectFailure::Unreachable,
        ssh_text: ForeignText::default(),
    };
    let cases = [
        (Connection::NotConnected, "enter connect", "Connecting"),
        (Connection::NeedsLogin, "enter log in", "Logging in"),
        (Connection::Dropped, "enter reconnect", "Reconnecting"),
        (failed, "r try again", "Trying again"),
    ];
    for (connection, key, start) in cases {
        let mut state = fixture("state-main");
        state.tunnels.retain(|tunnel| tunnel.host_id.0 == "h1");
        state.tunnels.truncate(1);
        state.hosts[0].connection = connection.clone();
        let tunnel = &mut state.tunnels[0];
        tunnel.status = TunnelStatus::Stopped;
        tunnel.server_port = 4321;
        tunnel.direction = Direction::Expose {
            asked_for: OpenTo::ServerOnly,
            who_can_connect: WhoCanConnect::Nobody,
        };
        for size in [(80, 24), (60, 24), (40, 24)] {
            let mut screen = Screen::new(state.clone());
            screen.size = size;
            screen.app.hosts.selected = Some(HostId::from("h1"));
            screen.keys("enter");
            assert!(!screen.text().contains("to anyone"), "{}", screen.text());
            screen.change(|state| {
                state.tunnels[0].direction = Direction::Expose {
                    asked_for: OpenTo::Anyone,
                    who_can_connect: WhoCanConnect::Nobody,
                };
            });
            let text = screen.text();
            assert!(text.contains(&format!("{key}, open to anyone")), "{text}");
            let from = if size.0 == 80 { 28 } else { 0 };
            let sentence = format!("{start} opens port 4321 on atlas-staging to anyone.");
            assert!(screen.words_from(from).contains(&sentence), "{text}");
        }
        // "enter open" in the list of hosts does not say it, so it does not connect.
        state.tunnels[0].direction = Direction::Expose {
            asked_for: OpenTo::Anyone,
            who_can_connect: WhoCanConnect::Nobody,
        };
        let mut screen = Screen::new(state);
        screen.app.hosts.selected = Some(HostId::from("h1"));
        screen.keys("enter");
        let sent = screen.take_effects();
        let connects = |it: &Effect| matches!(it, Effect::Send(Action::Connect { .. }));
        assert!(!sent.iter().any(connects), "{connection:?}: {sent:?}");
    }
}

/// The Mac app says it in the same words.
#[test]
fn a_port_that_waits_for_a_scan_says_so() {
    let sentence = "This machine's ports cannot be scanned, so Forward Port cannot tell which \
                    program has port 4000. The port is closed until it can.";
    let mut state = fixture("state-main");
    state.tunnels.retain(|tunnel| tunnel.host_id.0 == "h1");
    state.tunnels.truncate(1);
    state.local_scan = Scan::Failed {
        ssh_text: ForeignText::default(),
    };
    let tunnel = &mut state.tunnels[0];
    tunnel.local_port = 4000;
    tunnel.direction = Direction::Expose {
        asked_for: OpenTo::Anyone,
        who_can_connect: WhoCanConnect::Nobody,
    };
    tunnel.status = TunnelStatus::Reconnecting;
    tunnel.update_needs_look();
    let mut waits = state.clone();
    waits.tunnels[0].needs_look = true;
    for size in [(80, 24), (60, 24), (40, 24)] {
        for keys in ["enter backtab", "t"] {
            for (state, says) in [(&state, false), (&waits, true)] {
                let mut screen = Screen::new(state.clone());
                screen.size = size;
                screen.keys(keys);
                let from = match (size.0, keys) {
                    (80, "enter backtab") => 28,
                    _ => 0,
                };
                let text = screen.words_from(from);
                assert_eq!(text.contains(sentence), says, "{size:?}, {keys}: {text}");
                let is_listed = screen.text().contains("Needs a look");
                assert!(keys != "t" || is_listed == says, "{}", screen.text());
            }
        }
    }
}

// All tunnels

#[test]
fn the_tunnels_of_all_hosts_have_their_own_screen() {
    let show = |host: Option<&str>, shows_list| {
        Effect::Send(Action::ShowHost {
            host_id: host.map(HostId::from),
            shows_list: Some(shows_list),
        })
    };
    let mut screen = after("state-main", "enter backtab down");
    screen.keys("t");
    assert_eq!(screen.take_effects(), [show(Some("h1"), false)]);
    let tunnel = screen.app.tunnels.selected.clone();
    screen.keys("f down*2 enter");
    assert_eq!(screen.app.scope, Some(HostId::from("h2")));
    assert!(screen.text().contains("* Tunnels, pine-metrics"));
    screen.keys("x");
    assert!(matches!(action(&mut screen), Action::Stop { tunnel_id } if tunnel_id.0 == "t4"));
    // Esc ends the filter first, then goes back to where the user was.
    screen.keys("/ prom! enter esc");
    assert_eq!(screen.app.pane, Pane::All);
    screen.take_effects();
    screen.keys("esc");
    assert_eq!(screen.app.pane, Pane::Tunnels);
    assert_eq!(screen.app.tunnels.selected, tunnel);
    assert_eq!(screen.take_effects(), [show(Some("h1"), true)]);
    // The next time it shows all of them.
    screen.keys("t");
    assert_eq!(screen.app.scope, None);
}

#[test]
fn a_host_that_is_gone_ends_its_list() {
    let mut screen = after("state-main", "t f down*2 enter");
    screen.change(|state| {
        state.hosts.retain(|host| host.id.0 != "h2");
        state.tunnels.retain(|tunnel| tunnel.host_id.0 != "h2");
    });
    assert_interrupted(
        &mut screen,
        "pine-metrics is no longer in the list of hosts.",
    );
    assert_eq!((screen.app.pane, &screen.app.scope), (Pane::All, &None));

    // The host behind that screen is gone: esc goes to the list.
    let mut screen = after("state-main", "enter t");
    screen.change(|state| {
        state.hosts.retain(|host| host.id.0 != "h1");
        state.tunnels.retain(|tunnel| tunnel.host_id.0 != "h1");
    });
    assert!(!screen.app.interrupted);
    screen.keys("esc");
    assert_eq!(screen.app.pane, Pane::Hosts);
}

/// In the list below the edge there can be a port that is open to anyone.
#[test]
fn an_open_port_out_of_sight_is_counted() {
    let mut screen = after("state-worst", "t end");
    for size in [(80, 20), (80, 13), (60, 20), (40, 24), (40, 12)] {
        screen.size = size;
        let text = screen.text();
        assert!(text.contains("! 1 open to anyone, "), "{text}");
    }
}

// Settings

/// Another client can change them while they are open here.
#[test]
fn settings_send_only_what_the_user_changed() {
    let change = |scan_every_seconds, auto_reconnect| Action::ChangeSettings {
        scan_every_seconds,
        auto_reconnect,
    };
    let mut screen = after("state-main", ",");
    screen.keys("enter 30!");
    screen.change(|state| {
        state.settings.auto_reconnect = false;
        state.settings.scan_every_seconds = 60;
    });
    assert!(
        screen
            .dialog_words()
            .contains("Reconnect dropped tunnels no")
    );
    screen.keys("enter");
    let sent = action(&mut screen);
    assert_eq!(sent, change(Some(30), None));
    // Until the answer, no key changes it.
    screen.keys("9! enter");
    assert_eq!(screen.take_effects(), []);
    screen.answer(sent, DONE);
    assert!(
        screen
            .dialog_words()
            .contains("Scan for ports every 60 seconds")
    );

    screen.keys("down enter");
    assert_eq!(action(&mut screen), change(None, Some(true)));
    screen.keys("esc");
    assert!(screen.app.dialog.is_none());

    for (wrong, right) in [("4", "5"), ("3601", "3600"), ("0", "9"), ("999999", "10")] {
        screen.keys(&format!(", enter {wrong}! enter"));
        assert_eq!(screen.take_effects(), [], "{wrong}");
        let text = screen.dialog_words();
        assert!(text.contains("from 5 to 3600"), "{text}");
        assert!(text.contains(&format!("seconds {wrong}")), "{text}");
        screen.keys(&format!("ctrl-u {right}! enter"));
        let sent = action(&mut screen);
        assert_eq!(sent, change(right.parse().ok(), None));
        screen.answer(sent, DONE);
        screen.keys("esc");
    }
    // Nothing typed is nothing changed.
    screen.keys(", enter enter");
    assert_eq!(screen.take_effects(), []);
    screen.keys("enter ctrl-u enter");
    assert_eq!(screen.take_effects(), []);
}

#[test]
fn settings_that_cannot_be_changed_say_why() {
    let mut screen = after("state-main", ", enter 30! enter");
    let mut screen_after = |error, problem| {
        screen.app.state.as_mut().unwrap().settings_file_problem = problem;
        let sent = Action::ChangeSettings {
            scan_every_seconds: Some(30),
            auto_reconnect: None,
        };
        screen.answer(sent, failed(error));
        screen.dialog_words()
    };
    let text = screen_after(Error::CannotSave, Some(FileProblem::NeedsNewerBuild));
    assert!(
        text.contains("! Your settings are from a newer version"),
        "{text}"
    );
    let text = screen_after(Error::CannotSave, None);
    assert!(text.contains("cannot write to its state folder"), "{text}");
    let field = Field::ScanEverySeconds;
    let problem = ValueProblem::NotAllowed;
    let text = screen_after(Error::InvalidValue { field, problem }, None);
    assert!(text.contains("! This time is not allowed."), "{text}");
}

#[test]
fn a_host_is_hidden_and_shown_again() {
    let hide = |id: &str, hidden| Action::HideHost {
        host_id: HostId::from(id),
        hidden,
    };
    let mut screen = after("state-main", "down*3 enter esc");
    screen.keys("backtab h");
    let sent = action(&mut screen);
    let Action::HideHost { host_id, hidden } = &sent else {
        panic!("{sent:?}");
    };
    assert!(hidden);
    let id = host_id.clone();
    screen.change(|state| {
        let mut hosts = state.hosts.iter_mut();
        hosts.find(|host| host.id == id).unwrap().hidden = true;
    });
    screen.answer(sent, DONE);
    let text = screen.words_from(0);
    assert!(
        text.contains("is hidden. To show it again, press ,"),
        "{text}"
    );
    assert!(
        screen.app.opened.is_none(),
        "it is not beside the list any more"
    );
    screen.take_effects();

    screen.keys(", down*2 enter down*2 enter");
    let sent = action(&mut screen);
    assert!(matches!(&sent, Action::HideHost { hidden: false, .. }));
    // The last one goes: back to the settings, where the next enter opens nothing.
    screen.change(|state| state.hosts.iter_mut().for_each(|host| host.hidden = false));
    assert!(screen.dialog_words().starts_with("Settings"));
    screen.keys("enter");
    assert_eq!(screen.take_effects(), []);

    // One with a tunnel stays until that has stopped.
    let mut screen = after("state-main", "h");
    screen.change(|state| state.hosts[0].hidden = true);
    screen.answer(hide("h1", true), DONE);
    assert!(
        screen
            .words_from(0)
            .contains("as soon as its tunnels have stopped")
    );
    screen.keys("h");
    assert_eq!(action(&mut screen), hide("h1", false));
}

// Quit

#[test]
fn stop_all_asks_and_then_quits() {
    for no in ["enter", "esc"] {
        let mut screen = after("state-main", "enter Q");
        assert!(screen.dialog_words().contains("Stop 4 tunnels and quit?"));
        screen.keys(no);
        assert_eq!(screen.take_effects(), []);
        assert!(screen.app.dialog.is_none());
    }
    let mut screen = after("state-main", "enter Q");
    screen.keys("q");
    assert_eq!(screen.take_effects(), [Effect::Quit]);

    let mut screen = after("state-main", "enter Q");
    screen.keys("y y y");
    assert_eq!(action(&mut screen), Action::StopAll);
    // It stays until everything is closed.
    screen.answer(Action::StopAll, DONE);
    assert_eq!(screen.take_effects(), [Effect::Quit]);

    let mut screen = after("state-main", "Q y");
    let outcome = Outcome::Failed {
        error: Error::Other,
        ssh_text: ForeignText::new("an ssh from before a crash may still run"),
    };
    screen.answer(Action::StopAll, outcome);
    assert_eq!(screen.take_effects(), []);
    let text = screen.words_from(0);
    assert!(text.contains("Not everything was stopped"), "{text}");
    assert!(text.contains("may still run"), "{text}");

    // Without a tunnel there is nothing to ask.
    let mut screen = after("state-no-tunnels", "");
    screen.keys("Q");
    assert_eq!(action(&mut screen), Action::StopAll);
    // Whoever closes the dialog wants to stay.
    screen.keys("esc");
    screen.answer(Action::StopAll, DONE);
    assert_eq!(screen.take_effects(), []);

    let mut screen = after("state-main", "Q y");
    screen.app.sent("a1".into(), Action::StopAll);
    screen.app.went_down(Down::Lost);
    let text = screen.words_from(0);
    assert!(text.contains("ended before this was done"), "{text}");
}

// Files that cannot be used

#[test]
fn what_cannot_be_saved_says_why() {
    let save = Action::ChangeTunnel {
        tunnel_id: TunnelId::from("t2"),
        saved: Some(true),
        auto_reconnect: None,
        start_at_login: None,
    };
    let said = |change: fn(&mut State), action: &Action| {
        let mut state = fixture("state-main");
        change(&mut state);
        let mut screen = Screen::new(state);
        screen.keys("t");
        screen.answer(action.clone(), failed(Error::CannotSave));
        screen.words_from(0)
    };
    let newer: fn(&mut State) = |state| state.warnings.push(Warning::SavedTunnelsNeedNewerBuild);
    let text = said(newer, &save);
    let why = "Nothing was saved. Your saved tunnels are from a newer version of Forward Port";
    assert!(text.contains(why), "{text}");
    let damaged: fn(&mut State) = |state| state.saved_file_problem = Some(FileProblem::Damaged);
    let text = said(damaged, &save);
    assert!(text.contains("no copy of it could be made"), "{text}");
    let text = said(|_| {}, &save);
    assert!(text.contains("cannot write to its state folder"), "{text}");
    let hosts: fn(&mut State) =
        |state| state.hosts_file_problem = Some(FileProblem::NeedsNewerBuild);
    let hide = Action::HideHost {
        host_id: HostId::from("h1"),
        hidden: true,
    };
    let text = said(hosts, &hide);
    assert!(
        text.contains("list of added hosts is from a newer version"),
        "{text}"
    );
}

/// Beside an open host the list has no room for it.
#[test]
fn a_new_warning_shows_once_wherever_the_user_is() {
    for keys in ["enter", "t"] {
        let mut screen = after("state-main", keys);
        let set = |state: &mut State| state.settings_file_problem = Some(FileProblem::Damaged);
        screen.change(set);
        assert!(screen.words_from(0).contains("settings.json"), "{keys}");
        screen.keys("down");
        screen.change(|_| {});
        assert!(!screen.words_from(0).contains("settings.json"), "{keys}");
    }
}

/// Of the reasons for a closed port, the first question names the right one.
#[test]
fn every_reply_to_an_expose_is_in_words() {
    let cause = CannotTell::UnclearScan;
    for (reason, title, text) in [
        (
            ClosedReason::OpenedToAnyone,
            "would be",
            "opened port 4000 to anyone for a moment",
        ),
        (
            ClosedReason::WouldOpenToAnyone,
            "would be",
            "would open port 4000",
        ),
        (
            ClosedReason::CannotTell { cause },
            "may be",
            "cannot tell who could connect",
        ),
    ] {
        let mut screen = after("state-main", "enter 2 down enter");
        let tunnel_id = None;
        let outcome = failed(Error::Closed { reason, tunnel_id });
        screen.answer(expose(4000, 4000, OpenTo::ServerOnly), outcome);
        let words = screen.dialog_words();
        assert!(words.contains(title) && words.contains(text), "{words}");
        assert!(words.contains("Nothing is open yet."), "{words}");
    }
    let reason = Refusal::ServerSaidNo;
    let mut screen = after("state-main", "enter 2 down enter");
    let tunnel_id = None;
    let outcome = failed(Error::Refused { reason, tunnel_id });
    screen.answer(expose(4000, 4000, OpenTo::ServerOnly), outcome);
    assert!(
        screen
            .words_from(0)
            .contains("refused port 4000 and gave no reason")
    );
}

/// It is a sentence of the daemon, also beside a tunnel of the list, and no quote of ssh.
#[test]
fn a_program_that_nobody_can_see_is_said_in_words() {
    let sentence = "This machine could not be scanned, so Forward Port cannot tell which program \
                    has port 4000. Nothing was opened.";
    let blind = |tunnel_id| Outcome::Failed {
        error: Error::Refused {
            reason: Refusal::Other,
            tunnel_id,
        },
        ssh_text: cannot_look(4000),
    };
    let mut screen = after("state-main", "enter 2 down");
    screen.answer(expose(4000, 4000, OpenTo::Anyone), blind(None));
    let text = screen.words_from(0);
    assert!(text.contains(sentence) && !text.contains("ssh:"), "{text}");

    let mut state = fixture("state-main");
    let tunnel = &mut state.tunnels[0];
    tunnel.local_port = 4000;
    tunnel.status = TunnelStatus::Refused {
        reason: Refusal::Other,
        ssh_text: cannot_look(4000),
    };
    let id = tunnel.id.clone();
    let mut screen = Screen::new(state);
    screen.keys("enter");
    let start = Action::Start {
        tunnel_id: id.clone(),
    };
    screen.answer(start, blind(Some(id)));
    assert!(screen.app.notice.is_none());
    let text = screen.words_from(28);
    assert!(text.contains(sentence) && !text.contains("ssh:"), "{text}");
}

/// The host of the tunnel belongs to the number, but one of them in sight is not enough.
#[test]
fn a_typed_digit_brings_the_number_back() {
    let small = |screen: &mut Screen| {
        let view = app::tui::view::build(&screen.app, (40, 8));
        screen.app.drawn(&view, screen.now);
        view
    };
    let has = |view: &View, what: &str| format!("{:?}", view.dialog).contains(what);
    let mut only_the_host = 0;
    // From the end of the text line by line to its start.
    for lines in 1..6 {
        let mut screen = after("state-main", "t end up p");
        small(&mut screen);
        for _ in 0..lines {
            let view = small(&mut screen);
            screen.press_on(&view, KeyCode::Up);
        }
        let view = small(&mut screen);
        if has(&view, "Field") {
            continue;
        }
        only_the_host += u32::from(has(&view, "Host "));
        screen.press_on(&view, KeyCode::Enter);
        assert_eq!(screen.take_effects(), [], "{lines}");
        let mut again = after("state-main", "t end up p");
        small(&mut again);
        for _ in 0..lines {
            let view = small(&mut again);
            again.press_on(&view, KeyCode::Up);
        }
        let view = small(&mut again);
        again.press_on(&view, KeyCode::Char('7'));
        let view = small(&mut again);
        assert!(has(&view, "value: \"7\"") && has(&view, "Host "));
    }
    assert!(only_the_host > 0);
}

/// Keys and a notice share the last rows with the list, and enter is for a row of the list.
#[test]
fn a_filter_and_a_notice_leave_a_row_to_the_ports() {
    let failed = Outcome::Failed {
        error: Error::Refused {
            reason: Refusal::Other,
            tunnel_id: None,
        },
        ssh_text: cannot_look(4000),
    };
    for size in [(50, 12), (59, 12), (40, 12), (79, 12), (80, 12)] {
        let mut screen = after("state-main", "enter 2");
        screen.size = size;
        screen.keys("/ 4! enter");
        screen.answer(expose(4000, 4000, OpenTo::Anyone), failed.clone());
        assert!(screen.app.notice.is_some());
        let view = screen.view();
        let text = screen.text();
        let Body::Panes {
            detail: Some(detail),
            ..
        } = &view.body
        else {
            panic!("{text}");
        };
        let DetailBody::Lists {
            ports: Some(ports), ..
        } = &detail.body
        else {
            panic!("{text}");
        };
        assert!(ports.rows.iter().any(|row| row.current), "{size:?}\n{text}");
        assert!(!view.notice.is_empty(), "{size:?}\n{text}");
        let label = |key: &str| {
            let mut hints = view.keys.iter().flatten();
            hints.any(|hint| hint.key == key)
        };
        assert!(label("enter") && label("e") && label("esc"), "{text}");
    }
}

/// The user has moved the text, and the number is below the edge.
#[test]
fn enter_does_nothing_for_a_field_out_of_sight() {
    let mut screen = after("state-main", "enter 2 down p");
    let press = |screen: &mut Screen, code| {
        let view = app::tui::view::build(&screen.app, (40, 8));
        screen.app.drawn(&view, screen.now);
        screen.press_on(&view, code);
        screen.take_effects()
    };
    press(&mut screen, KeyCode::PageUp);
    assert_eq!(press(&mut screen, KeyCode::Enter), []);
    assert!(screen.app.dialog.is_some());
    // Now it is there.
    let sent = Effect::Send(expose(4000, 4000, OpenTo::ServerOnly));
    assert_eq!(press(&mut screen, KeyCode::Enter), [sent]);
}
