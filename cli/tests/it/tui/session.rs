//! The connection to the daemon: what the screen says when it ends, and what it forgets.

use super::{Screen, fixture};
use app::client::Update;
use app::proto::reply::Error;
use app::proto::state::Connection;
use app::proto::{Action, ActionId, Answer, ClientId, DaemonMessage, HostId, Outcome, PromptId};
use app::tui::app::Effect;
use app::tui::words::Down;

fn show(id: &str) -> Effect {
    Effect::Send(Action::ShowHost {
        host_id: Some(HostId::from(id)),
        shows_list: Some(true),
    })
}

#[test]
fn an_old_state_goes_with_its_connection() {
    let mut screen = Screen::of("state-open-to-anyone");
    screen.keys("enter p");
    for down in [Down::Lost, Down::Handover, Down::Ended] {
        screen.app.went_down(down);
        let text = screen.text();
        assert!(!text.contains("atlas-staging"), "{text}");
        assert!(screen.app.dialog.is_none());
    }
}

#[test]
fn only_a_final_end_waits_for_the_user() {
    let mut screen = Screen::of("state-main");
    for down in [
        Down::Starting,
        Down::WaitingToTakeOver,
        Down::Handover,
        Down::Lost,
    ] {
        screen.app.went_down(down);
        assert!(!screen.text().contains("r try again"));
        assert_eq!(screen.keys("r").take_effects(), []);
    }
    screen
        .app
        .went_down(Down::UpdateNeeded(Update::UseTheNewerOne));
    assert!(screen.text().contains("Update needed"));
    assert!(screen.text().contains("r try again"));
    // Twice would start two connections.
    assert_eq!(screen.keys("r r").take_effects(), [Effect::Connect]);
}

#[test]
fn after_a_reconnect_the_same_host_is_open() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter");
    assert_eq!(screen.take_effects(), [show("h1")]);
    screen.app.went_down(Down::Handover);
    screen.app.connected(ClientId::from("me"));
    screen.state(fixture("state-main"));
    // The new daemon does not know it yet.
    assert_eq!(screen.take_effects(), [show("h1")]);
    assert!(screen.text().contains("─ atlas-staging ─"));
    assert!(screen.app.notice.is_none());
}

#[test]
fn a_restart_and_an_unanswered_key_are_told() {
    let mut screen = Screen::of("state-main");
    screen.app.went_down(Down::Lost);
    screen.app.connected(ClientId::from("me"));
    screen.state(fixture("state-main"));
    let notice = screen.app.notice.clone().unwrap();
    assert!(
        screen
            .text()
            .contains(notice.text.split('.').next().unwrap())
    );

    let mut screen = Screen::of("state-main");
    let action = Action::Scan { host_id: None };
    screen.app.sent(ActionId::from("a1"), action);
    screen.app.went_down(Down::Handover);
    assert!(screen.app.notice.is_some());
}

#[test]
fn a_question_is_refused_and_told() {
    let mut screen = Screen::of("state-main");
    let DaemonMessage::Prompt(prompt) = super::message("prompt-key-passphrase") else {
        panic!("not a prompt");
    };
    let id: PromptId = prompt.id.clone();
    let effects = screen.app.prompt(prompt);
    assert_eq!(effects, [Effect::Answer(id, Answer::Cancel)]);
    assert!(screen.app.notice.is_some());
}

#[test]
fn a_failed_action_shows_until_the_next_key() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter r");
    let Some(Effect::Send(action)) = screen.take_effects().pop() else {
        panic!("no action");
    };
    screen.app.sent(ActionId::from("a1"), action);
    // The same again waits for the answer to the first one.
    assert_eq!(screen.keys("r").take_effects(), []);
    let failed = Outcome::Failed {
        error: Error::Other,
        ssh_text: Default::default(),
    };
    screen.app.reply(&ActionId::from("a1"), failed, screen.now);
    assert!(screen.text().contains("\n ! "), "{}", screen.text());
    screen.keys("down");
    assert!(!screen.text().contains("\n ! "));
}

#[test]
fn a_host_that_leaves_the_list_closes() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter p");
    screen.take_effects();
    screen.change(|state| state.hosts.retain(|host| host.id != HostId::from("h1")));
    assert_eq!(
        screen.take_effects(),
        [Effect::Send(Action::ShowHost {
            host_id: None,
            shows_list: Some(true)
        })]
    );
    assert!(screen.app.opened.is_none() && screen.app.dialog.is_none());
    assert_eq!(screen.view().body, screen.view().body);
}

#[test]
fn a_reconnecting_host_keeps_its_tunnels_in_sight() {
    let mut screen = Screen::of("state-main");
    screen.keys("enter");
    screen.change(|state| state.hosts[0].connection = Connection::Dropped);
    assert!(screen.text().contains("localhost:"));
}

/// Only a stopped tunnel proves that there was a connection.
#[test]
fn a_first_try_that_needs_a_login_is_no_drop() {
    use app::proto::state::TunnelStatus;
    let mut screen = Screen::of("state-main");
    screen.keys("enter");
    let words = |screen: &mut Screen| screen.text().replace(['│', '\n'], " ");
    screen.change(|state| {
        state.tunnels.clear();
        state.hosts[0].connection = Connection::NeedsLogin;
    });
    let text = words(&mut screen);
    assert!(text.contains("needs you to log in"), "{text}");
    assert!(text.contains("Connecting needs"), "{text}");
    assert!(
        !text.contains("dropped") && !text.contains("stopped"),
        "{text}"
    );

    let mut screen = Screen::of("state-needs-login");
    screen.change(|state| {
        let mut stopped = 0;
        state.tunnels.retain(|tunnel| {
            stopped += usize::from(tunnel.status == TunnelStatus::Stopped);
            tunnel.status != TunnelStatus::Stopped || stopped == 1
        });
    });
    screen.keys("enter");
    let text = words(&mut screen);
    assert!(text.contains("The connection dropped"), "{text}");
    assert!(text.contains("The tunnel is stopped"), "{text}");
}
