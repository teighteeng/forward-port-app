//! What changes by itself while the user is about to press a key: the key must not do something
//! that they did not mean.

use std::time::Duration;

use app::proto::state::{Connection, Tunnel};
use app::proto::{Action, HostId, State, TunnelId};
use app::tui::app::{Effect, Pane};
use app::tui::lists;
use app::tui::words::Down;

use super::{Screen, fixture};

fn disconnect(id: &str) -> Effect {
    Effect::Send(Action::Disconnect {
        host_id: HostId::from(id),
    })
}

fn remove_host(state: &mut State, id: &str) {
    state.hosts.retain(|host| host.id != HostId::from(id));
}

#[test]
fn disconnecting_with_tunnels_asks_first() {
    for open_one in ["", "enter tab"] {
        let mut screen = Screen::of("state-main");
        screen.keys(open_one).take_effects();
        screen.keys("d");
        let text = screen.text();
        assert!(text.contains("! Disconnect atlas-staging?"), "{text}");
        assert!(text.contains("Its 3 tunnels stop."), "{text}");
        assert!(text.contains("enter cancel  y disconnect"), "{text}");
        // A second d, enter and esc all leave it alone.
        screen.keys("d d enter d esc");
        assert_eq!(screen.take_effects(), []);
        assert!(screen.app.dialog.is_none());
        screen.keys("d y");
        assert_eq!(screen.take_effects(), [disconnect("h1")]);
        assert!(screen.app.dialog.is_none());
    }
}

#[test]
fn disconnecting_without_tunnels_does_not_ask() {
    let mut screen = Screen::of("state-no-tunnels");
    assert_eq!(screen.keys("d").take_effects(), [disconnect("h1")]);
}

/// A connection that is being made again still has the tunnels from before.
#[test]
fn cancelling_a_connection_with_tunnels_asks_too() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter").take_effects();
    screen.change(|state| state.hosts[0].connection = Connection::Connecting);
    assert_eq!(screen.keys("x").take_effects(), []);
    assert_eq!(screen.keys("y").take_effects(), [disconnect("h1")]);
}

#[test]
fn the_question_closes_with_its_connection() {
    let changes: [fn(&mut State); 2] = [
        |state| state.hosts[0].connection = Connection::Dropped,
        |state| remove_host(state, "h1"),
    ];
    for change in changes {
        let mut screen = Screen::of("state-main");
        screen.keys("d");
        screen.change(change);
        assert!(screen.app.dialog.is_none());
        // The enter that was meant to cancel opens nothing.
        assert_eq!(screen.keys("y d enter").take_effects(), []);
        assert!(screen.app.opened.is_none() && !screen.app.interrupted);
    }
}

#[test]
fn a_filter_whose_host_goes_never_turns_into_keys() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter / no!").take_effects();
    screen.change(|state| remove_host(state, "h1"));
    assert_eq!(screen.app.pane, Pane::Hosts);
    screen.take_effects();
    let hosts = screen.app.hosts.clone();
    screen.keys("d y q r x p / d! down backspace");
    assert_eq!(screen.take_effects(), []);
    assert_eq!(screen.app.hosts, hosts);
    assert!(screen.app.dialog.is_none() && !screen.app.host_filter.is_on());
    let text = screen.text();
    assert!(
        text.contains("atlas-staging is no longer in the list"),
        "{text}"
    );
    assert!(text.contains("enter continue"), "{text}");
    // The enter that ends typing only goes on.
    assert_eq!(screen.keys("enter").take_effects(), []);
    assert!(screen.app.opened.is_none());
    assert!(screen.text().contains("/ filter"));
}

/// Keys that were pressed on the last picture, before the change is drawn.
#[test]
fn a_key_of_the_old_picture_is_dropped_too() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter down*9").take_effects();
    let seen = screen.view();
    screen.change(|state| remove_host(state, "h1"));
    screen.take_effects();
    screen.press_on(&seen, crossterm::event::KeyCode::Enter);
    assert_eq!(screen.take_effects(), []);
}

#[test]
fn a_filter_outlives_a_lost_connection_without_becoming_keys() {
    for keys in ["enter / no!", "/ at!"] {
        let mut screen = Screen::of("state-main");
        screen.keys(keys).take_effects();
        for down in [Down::Lost, Down::Ended] {
            screen.app.went_down(down);
            assert_eq!(screen.keys("q r d").take_effects(), []);
        }
        screen.state(fixture("state-main"));
        screen.take_effects();
        screen.keys("d");
        assert_eq!(screen.take_effects(), []);
        let filters = [&screen.app.host_filter, &screen.app.port_filter];
        assert!(
            filters
                .iter()
                .any(|filter| filter.typing && filter.text.ends_with('d'))
        );
    }
}

#[test]
fn an_ended_connection_can_be_started_again_after_typing() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter / no!").take_effects();
    screen.app.went_down(Down::Ended);
    assert_eq!(screen.keys("enter r").take_effects(), [Effect::Connect]);
}

/// A tunnel goes, and the enter for it must not forward the port that was selected before.
#[test]
fn the_last_tunnel_goes_and_no_port_takes_its_place() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter down*9 backtab").take_effects();
    assert_eq!(screen.app.pane, Pane::Tunnels);
    screen.change(|state| state.tunnels.clear());
    assert_eq!(screen.keys("enter x").take_effects(), []);
}

fn port_taken(keys: &str) -> Screen {
    let mut screen = Screen::of("state-main");
    screen.keys("enter down*9 enter");
    let forward = screen.take_effects();
    screen.keys(keys);
    screen.effects = forward;
    screen.refuse("reply-local-port-taken");
    screen
}

#[test]
fn a_dialog_opens_by_itself_only_beside_its_own_list() {
    for keys in ["tab", "backtab", "/", "p"] {
        let mut screen = port_taken(keys);
        assert!(!screen.text().contains("is taken ─"), "{keys}");
        assert!(screen.app.notice.is_some(), "{keys}");
    }
    let mut screen = port_taken("tab");
    screen.wait(Duration::from_secs(2));
    let effects = screen.keys("enter").take_effects();
    let is_forward = |effect: &Effect| matches!(effect, Effect::Send(Action::Forward { .. }));
    assert!(!effects.iter().any(is_forward), "{effects:?}");
}

/// A key for the picture before can change the list behind it. Then nothing else says the host.
#[test]
fn a_dialog_that_opened_by_itself_names_its_host() {
    for size in [(40, 24), (60, 24), (80, 24)] {
        for (pane, says) in [
            (Pane::Ports, false),
            (Pane::Hosts, size.0 < 80),
            (Pane::All, true),
        ] {
            let mut screen = port_taken("");
            screen.size = size;
            screen.app.pane = pane;
            let text = screen.dialog_words();
            assert_eq!(
                text.contains("Host atlas-staging"),
                says,
                "{size:?}: {text}"
            );
        }
    }
}

#[test]
fn an_early_enter_does_not_answer_a_dialog_that_opened_by_itself() {
    let mut screen = port_taken("");
    screen.keys("enter");
    screen.wait(Duration::from_millis(999));
    assert_eq!(screen.keys("enter").take_effects(), []);
    assert!(screen.app.dialog.is_some());
    screen.wait(Duration::from_millis(1));
    let effects = screen.keys("enter").take_effects();
    assert!(matches!(
        &effects[..],
        [Effect::Send(Action::Forward { .. })]
    ));
}

/// The state with this many more hosts, all connected, and one tunnel open to anyone at a host
/// of this number.
fn many_hosts(number: usize, open_at: usize) -> State {
    let mut state = fixture("state-open-to-anyone");
    let host = state.hosts[0].clone();
    let is_open = |tunnel: &&Tunnel| lists::maybe_anyone(tunnel);
    let mut open = state.tunnels.iter().find(is_open).unwrap().clone();
    state.tunnels.clear();
    state.hosts = (0..number)
        .map(|number| {
            let mut host = host.clone();
            host.id = HostId::from(format!("many-{number}").as_str());
            host
        })
        .collect();
    open.id = TunnelId::from("open");
    open.host_id = state.hosts[open_at].id.clone();
    state.tunnels.push(open);
    state
}

#[test]
fn a_hidden_host_with_a_warning_is_counted_with_a_sign() {
    let mut screen = Screen::new(many_hosts(69, 0));
    let text = screen.text();
    assert!(
        text.contains(" more below ") && !text.contains("! 5"),
        "{text}"
    );
    let text = screen.keys("end").text();
    assert!(
        text.lines().next().unwrap().contains("─ ! 49 above ─"),
        "{text}"
    );

    let mut screen = Screen::new(many_hosts(69, 68));
    let text = screen.text();
    assert!(text.contains("─ ! 50 more below ─"), "{text}");
    let text = screen.keys("end").text();
    assert!(text.contains("─ 49 above ─"), "{text}");
}
