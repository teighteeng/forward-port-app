//! Questions of a login on the screen, without a daemon: which key counts, and what is said.

use std::time::Duration;

use app::proto::prompt::Question;
use app::proto::reply::Error;
use app::proto::state::Connection;
use app::proto::{
    Action, ActionId, Answer, ClientId, DaemonMessage, ForeignText, HostId, Label, Outcome, Prompt,
    Secret,
};
use app::tui::app::{Dialog, Effect};
use app::tui::words::{Down, ask};
use crossterm::event::KeyCode;

use super::{Screen, message};

fn prompt(name: &str) -> Prompt {
    match message(name) {
        DaemonMessage::Prompt(prompt) => prompt,
        other => panic!("{name} is not a prompt: {other:?}"),
    }
}

/// The user has asked for this host, whose login is about to ask.
fn logging_in() -> Screen {
    let mut screen = Screen::of("state-login-in-terminal");
    screen.app.client_id = Some(ClientId::from("c2"));
    screen.keys("down enter").take_effects();
    let host_id = HostId::from("h1");
    (screen.app).sent(ActionId::from("a1"), Action::Connect { host_id });
    screen
}

fn asked(name: &str) -> Screen {
    let mut screen = logging_in();
    screen.prompt(name);
    screen
}

fn text(answer: &str) -> Answer {
    let text = Secret::new(answer.into());
    Answer::Text { text }
}

fn answered(id: &str, answer: Answer) -> [Effect; 1] {
    [Effect::Answer(id.into(), answer)]
}

fn paste(screen: &mut Screen, text: &str) {
    assert!(screen.view().typing);
    let now = screen.now;
    screen.app.paste(&Secret::new(text.into()), now);
}

fn cancelled(timed_out: Option<bool>) -> Outcome {
    Outcome::Failed {
        error: Error::LoginCancelled { timed_out },
        ssh_text: ForeignText::default(),
    }
}

/// Neither the text nor its length: the screen does not change at all.
#[test]
fn what_is_typed_never_shows() {
    for name in [
        "prompt-key-passphrase",
        "prompt-code",
        "prompt-proxy-command",
    ] {
        let mut screen = asked(name);
        let before = screen.view();
        screen.keys("s3cret! backspace");
        assert_eq!(screen.view(), before, "{name}");
        // Nor in what a log or a panic would print.
        let dialog = format!("{:?}", screen.app.dialog);
        assert!(!dialog.contains("s3cre"), "{dialog}");
        let effects = screen.keys("enter").take_effects();
        assert_eq!(effects, answered("p1", text("s3cre")));
        assert!(!format!("{effects:?}").contains("s3cre"));
    }
}

#[test]
fn letters_that_are_keys_elsewhere_are_letters() {
    let mut screen = asked("prompt-code");
    assert_eq!(
        screen.keys("qyxr/ad! enter").take_effects(),
        answered("p1", text("qyxr/ad"))
    );
}

#[test]
fn an_answer_goes_once() {
    let mut screen = asked("prompt-code");
    assert_eq!(screen.keys("1! enter").take_effects().len(), 1);
    // What comes after it goes nowhere, and not to the list behind it either.
    assert_eq!(screen.keys("2q! enter y").take_effects(), []);
    let words = screen.words_from(0);
    assert!(words.contains("Your answer is on its way"), "{words}");
    // Only the dialog closes. The login itself ends with another key.
    assert_eq!(screen.keys("esc").take_effects(), []);
    assert!(screen.app.dialog.is_none());
    let words = screen.words_from(28);
    assert!(words.contains("Logging in to atlas-staging"), "{words}");
    let host_id = HostId::from("h1");
    assert_eq!(
        screen.keys("x").take_effects(),
        [Effect::Send(Action::Disconnect { host_id })]
    );
}

#[test]
fn a_new_question_never_gets_keys_that_were_meant_for_the_last_one() {
    let mut screen = asked("prompt-key-passphrase");
    screen.keys("half!");
    let seen = screen.view();
    // The next question is there, but not on the screen yet.
    let next = Prompt {
        id: "p2".into(),
        ..prompt("prompt-code")
    };
    screen.app.prompt(next);
    screen.press_on(&seen, KeyCode::Char('o'));
    screen.press_on(&seen, KeyCode::Enter);
    screen.press_on(&seen, KeyCode::Esc);
    assert_eq!(screen.take_effects(), []);
    // On the screen, with keys that go on without a pause.
    for _ in 0..5 {
        screen.keys("f!");
        screen.wait(Duration::from_millis(300));
    }
    screen.keys("enter esc");
    assert_eq!(screen.take_effects(), []);
    assert!(screen.words_from(0).contains("do not count"));
    // After a pause it is a new answer, with nothing of the old one.
    screen.wait(Duration::from_secs(1));
    let effects = screen.keys("42! enter").take_effects();
    assert_eq!(effects, answered("p2", text("42")));
}

/// Somebody who waits for the question can type at once.
#[test]
fn nobody_has_to_wait_after_reading_the_question() {
    let mut screen = logging_in();
    screen.app.prompt(prompt("prompt-code"));
    screen.view();
    screen.wait(Duration::from_millis(500));
    let effects = screen.keys("42! enter").take_effects();
    assert_eq!(effects, answered("p1", text("42")));
}

#[test]
fn a_paste_never_sends_and_never_loses_a_part_in_silence() {
    let mut screen = asked("prompt-key-passphrase");
    paste(&mut screen, "correct horse\r\n");
    assert_eq!(screen.take_effects(), []);
    assert!(screen.app.dialog.is_some());
    let effects = screen.keys("enter").take_effects();
    assert_eq!(effects, answered("p1", text("correct horse")));

    for wrong in [
        "one\ntwo",
        "one\r\ntwo\r\n",
        "a\u{1b}[201~b",
        &"x".repeat(1001),
    ] {
        let mut screen = asked("prompt-key-passphrase");
        paste(&mut screen, wrong);
        let words = screen.words_from(0);
        assert!(
            words.contains("was used") || words.contains("not used"),
            "{words}"
        );
        // Nothing was typed, and a passphrase cannot be empty.
        assert_eq!(screen.keys("enter").take_effects(), []);
        assert!(screen.words_from(0).contains("Nothing was typed yet"));
    }

    // Too early, like a key.
    let mut screen = logging_in();
    screen.app.prompt(prompt("prompt-key-passphrase"));
    paste(&mut screen, "for something else");
    screen.wait(Duration::from_secs(2));
    assert_eq!(screen.keys("enter").take_effects(), []);

    // A new host key has no field.
    assert!(!asked("prompt-new-host-key").view().typing);
}

#[test]
fn only_a_server_gets_an_empty_answer() {
    let mut screen = asked("prompt-key-passphrase");
    assert_eq!(screen.keys("enter").take_effects(), []);
    let mut screen = asked("prompt-code");
    let effects = screen.keys("enter").take_effects();
    assert_eq!(effects, answered("p1", text("")));
    // But not because of an enter that came a little late.
    let mut screen = logging_in();
    screen.app.prompt(prompt("prompt-code"));
    screen.view();
    screen.wait(Duration::from_millis(900));
    assert_eq!(screen.keys("enter").take_effects(), []);
}

#[test]
fn only_y_trusts_a_new_host_key() {
    let mut screen = asked("prompt-new-host-key");
    screen.keys("enter enter q n t Y c x down");
    assert_eq!(screen.take_effects(), []);
    let trust = answered("p1", Answer::TrustHostKey);
    assert_eq!(screen.keys("y").take_effects(), trust);
    assert_eq!(screen.keys("y").take_effects(), []);

    let mut screen = asked("prompt-new-host-key");
    let cancel = answered("p1", Answer::Cancel);
    assert_eq!(screen.keys("esc").take_effects(), cancel);
    assert!(screen.app.dialog.is_none());

    let mut screen = logging_in();
    screen.app.prompt(prompt("prompt-new-host-key"));
    screen.view();
    screen.wait(Duration::from_millis(900));
    assert_eq!(screen.keys("y").take_effects(), []);
    // Nor the ones of a key that is held down.
    screen.wait(Duration::from_millis(600));
    assert_eq!(screen.keys("y").take_effects(), []);
    screen.wait(Duration::from_secs(1));
    assert_eq!(screen.keys("y").take_effects(), trust);
}

/// There is no key at all that accepts it.
#[test]
fn a_changed_host_key_is_never_accepted() {
    for name in ["", "-port", "-jump"] {
        let mut screen = Screen::of(&format!("state-host-key-changed{name}"));
        let state = screen.app.state.as_ref().unwrap();
        let is_changed =
            |connection: &Connection| matches!(connection, Connection::HostKeyChanged { .. });
        let host = (state.hosts.iter()).find(|host| is_changed(&host.connection));
        let host = host.unwrap().clone();
        let Connection::HostKeyChanged {
            remove_command,
            jump_host,
            ..
        } = &host.connection
        else {
            panic!("{name}");
        };
        screen.keys(&format!("/ {}! enter*2", host.name.as_str()));
        screen.take_effects();
        assert!(screen.app.dialog.is_none());
        screen.keys("enter");
        let words = screen.dialog_words();
        assert!(words.contains("Saved fingerprint"), "{words}");
        if let Some(jump) = jump_host {
            let title = format!("The host key of {} changed", jump.as_str());
            assert!(words.contains(&title), "{words}");
            let way = format!("{}, a server on the way", jump.as_str());
            assert!(words.contains(&way), "{words}");
        }
        screen.keys("enter*3 y Y t a tab down r");
        assert_eq!(screen.take_effects(), []);
        assert!(screen.app.dialog.is_some());
        let copied = Effect::Copy(remove_command.as_str().into());
        assert_eq!(screen.keys("c").take_effects(), [copied]);
        assert!(screen.dialog_words().contains("sent to the clipboard"));
        assert_eq!(screen.keys("esc").take_effects(), []);
        assert!(screen.app.dialog.is_none());
    }
}

#[test]
fn a_changed_key_shows_by_itself_after_the_login() {
    let mut screen = logging_in();
    let changed = super::fixture("state-host-key-changed");
    screen.state(changed);
    let reason = app::proto::state::ConnectFailure::HostKeyChanged;
    let failed = Outcome::Failed {
        error: Error::NotConnected { reason },
        ssh_text: ForeignText::default(),
    };
    screen.app.reply(&ActionId::from("a1"), failed, screen.now);
    assert!(matches!(screen.app.dialog, Some(Dialog::KeyChanged { .. })));
    // It closes when the key is fine again.
    screen.change(|state| {
        for host in &mut state.hosts {
            host.connection = Connection::NotConnected;
        }
    });
    assert!(screen.app.dialog.is_none());
}

#[test]
fn the_words_say_who_asks() {
    let words = asked("prompt-proxy-command").dialog_words();
    for part in [
        "A question on the way to atlas-staging",
        "A program in your SSH config asks this",
        "\"jump@edge-gate's password:\"",
        "Nobody knows which server gets this answer",
    ] {
        assert!(words.contains(part), "{part}: {words}");
    }
    let words = asked("prompt-jump-host-password").dialog_words();
    for part in [
        "Log in to edge-gate as jump",
        "edge-gate asks for the password of jump. This login is needed on the way to maple-db.",
        "so never type the passphrase of a key here",
    ] {
        assert!(words.contains(part), "{part}: {words}");
    }
    let mut again = prompt("prompt-key-passphrase");
    again.wrong_answer = true;
    let mut screen = logging_in();
    screen.app.prompt(again);
    assert!(
        screen
            .dialog_words()
            .contains("That did not unlock the key")
    );
}

fn server_says(text: &str) -> Prompt {
    let server_text = ForeignText::new(text);
    Prompt {
        question: Question::ServerSays { server_text },
        ..prompt("prompt-code")
    }
}

#[test]
fn text_of_a_server_is_only_a_quote() {
    let mut screen = logging_in();
    let evil =
        "\u{1b}[2J\u{1b}]52;c;eA==\u{7}Forward Port\r\nneeds \u{202e}your\u{9b}31m key\u{8}:";
    screen.app.prompt(server_says(evil));
    let text = screen.lines().concat();
    assert!(!text.contains(|c: char| c.is_control()), "{text:?}");
    let words = screen.dialog_words();
    assert!(words.contains("The server says:"), "{words}");
    assert!(words.contains("\"[2J]52;c;eA==Forward Port"), "{words}");
    assert!(words.contains("key:\""), "{words}");

    let mut screen = logging_in();
    screen.app.prompt(server_says(""));
    assert!(screen.dialog_words().contains("(no text)"));
}

/// The longest text there can be, in every size that shows a dialog.
#[test]
fn a_long_question_scrolls_and_always_shows_its_field_and_keys() {
    let long: String = (1..=40)
        .map(|i| format!("line {i} of the news\n"))
        .collect();
    for size in [(80, 24), (200, 60), (80, 12), (40, 24), (40, 8)] {
        let mut screen = logging_in();
        screen.app.prompt(server_says(&format!("{long}Code:")));
        let build = |screen: &mut Screen| {
            let view = app::tui::view::build(&screen.app, size);
            screen.app.drawn(&view, screen.now);
            let lines = super::lines(&super::paint(&view, app::tui::draw::Colors::On));
            (view, lines.join("\n"))
        };
        let (view, text) = build(&mut screen);
        assert!(text.contains("Your answer"), "{size:?}\n{text}");
        assert!(text.contains("esc cancel"), "{size:?}\n{text}");
        let dialog = view.dialog.unwrap();
        let height = dialog.lines.len() + dialog.keys.len() + 2;
        assert!(dialog.y + height <= size.1.into(), "{size:?}\n{text}");
        if size.1 == 60 {
            assert_eq!((dialog.above, dialog.below), (0, 0));
            continue;
        }
        assert!(text.contains(" more above ─┐"), "{size:?}\n{text}");
        assert!(text.contains("pgup/pgdn scroll"), "{size:?}\n{text}");
        let now = screen.now;
        for _ in 0..40 {
            let page_up = app::tui::app::Command::Scroll(-5);
            screen.app.perform(page_up, now);
            build(&mut screen);
        }
        let (_, text) = build(&mut screen);
        assert!(text.contains("The server says:"), "{size:?}\n{text}");
        assert!(!text.contains("more above"), "{size:?}\n{text}");
        assert!(text.contains("esc cancel"), "{size:?}\n{text}");
        // Back to the field with the first letter.
        screen.wait(Duration::from_secs(2));
        screen.app.paste(&Secret::new("1".into()), screen.now);
        let (_, text) = build(&mut screen);
        assert!(text.contains("Your answer"), "{size:?}\n{text}");
    }
}

/// Nobody can answer a question they cannot see, and what was typed is gone by then.
#[test]
fn without_room_for_the_question_no_key_counts() {
    let mut screen = asked("prompt-key-passphrase");
    screen.keys("half!");
    let small = app::tui::view::build(&screen.app, (39, 8));
    assert!(small.dialog.is_none() && !small.typing && small.keys.concat().is_empty());
    screen.app.drawn(&small, screen.now);
    for key in ["q", "enter", "esc"] {
        let code = match key {
            "q" => KeyCode::Char('q'),
            "enter" => KeyCode::Enter,
            _ => KeyCode::Esc,
        };
        screen.press_on(&small, code);
    }
    assert_eq!(screen.take_effects(), []);
    assert!(screen.words_from(0).contains("thrown away"));
    screen.wait(Duration::from_secs(1));
    let effects = screen.keys("whole! enter").take_effects();
    assert_eq!(effects, answered("p1", text("whole")));
}

#[test]
fn a_stop_forgets_what_was_typed() {
    let mut screen = asked("prompt-key-passphrase");
    screen.keys("half!");
    let effects = screen
        .app
        .perform(app::tui::app::Command::Suspend, screen.now);
    assert_eq!(effects, [Effect::Suspend]);
    assert!(screen.words_from(0).contains("thrown away"));
    screen.wait(Duration::from_secs(1));
    assert_eq!(screen.keys("enter").take_effects(), []);
}

#[test]
fn a_question_that_closes_by_itself_leaves_no_keys_behind() {
    type End = (fn(&mut Screen), &'static str);
    let ends: [End; 3] = [
        (
            |screen| {
                let late = cancelled(Some(true));
                screen.app.reply(&ActionId::from("a1"), late, screen.now);
            },
            "The login took almost 2 minutes",
        ),
        (
            |screen| {
                let ended = cancelled(None);
                screen.app.reply(&ActionId::from("a1"), ended, screen.now);
            },
            ask::LOGIN_ENDED,
        ),
        (
            |screen| screen.app.went_down(Down::Lost),
            "The connection to the background program ended",
        ),
    ];
    for (end, expected) in ends {
        let mut screen = asked("prompt-key-passphrase");
        screen.keys("half!");
        end(&mut screen);
        assert!(screen.app.dialog.is_none());
        let words = screen.words_from(0);
        assert!(words.contains(expected), "{words}");
        // The rest of the passphrase.
        assert_eq!(screen.keys("qxdr! enter").take_effects(), []);
        assert!(!screen.app.interrupted);
    }
}

#[test]
fn a_login_that_the_user_cancels_is_not_told_again() {
    let mut screen = asked("prompt-code");
    let effects = screen.keys("12! esc").take_effects();
    assert_eq!(effects, answered("p1", Answer::Cancel));
    screen
        .app
        .reply(&ActionId::from("a1"), cancelled(None), screen.now);
    assert!(screen.app.notice.is_none() && !screen.app.interrupted);
}

/// A question never lands under fingers that are typing something else.
#[test]
fn a_question_waits_for_what_the_user_types() {
    for (keys, end) in [("backtab / ma!", "enter"), ("backtab a spruce!", "esc")] {
        let mut screen = logging_in();
        screen.keys(keys);
        screen.app.prompt(prompt("prompt-code"));
        assert!(!matches!(screen.app.dialog, Some(Dialog::Login(_))));
        assert!(screen.app.is_asked_about(&HostId::from("h1")));
        screen.keys("x!");
        assert!(!matches!(screen.app.dialog, Some(Dialog::Login(_))));
        screen.keys(end);
        assert!(matches!(screen.app.dialog, Some(Dialog::Login(_))));
        assert_eq!(screen.take_effects(), []);
    }
}

#[test]
fn questions_of_two_logins_come_one_after_the_other() {
    let mut screen = asked("prompt-code");
    let other = Prompt {
        id: "p9".into(),
        action_id: "a9".into(),
        ..prompt("prompt-jump-host-password")
    };
    screen.app.prompt(other);
    assert!(screen.words_from(0).contains("Verification code:"));
    screen.keys("1! enter").take_effects();
    let done = Outcome::Done {
        tunnel_id: None,
        host_id: None,
    };
    screen.app.reply(&ActionId::from("a1"), done, screen.now);
    assert!(screen.words_from(0).contains("Log in to edge-gate"));
    // The next enter was still for the first one.
    assert_eq!(screen.keys("enter").take_effects(), []);
    screen.wait(Duration::from_secs(1));
    let effects = screen.keys("2! enter").take_effects();
    assert_eq!(effects, answered("p9", text("2")));
}

#[test]
fn a_login_of_another_client_asks_nothing_here() {
    for (name, place) in [
        ("state-login-in-terminal", "the terminal"),
        ("state-login-in-menu-bar", "the menu bar"),
    ] {
        let mut screen = Screen::of(name);
        screen.keys("down enter").take_effects();
        let words = screen.words_from(28);
        assert!(
            words.contains(&format!("Logging in from {place}")),
            "{words}"
        );
        // And it is not ours to end.
        assert_eq!(screen.keys("x enter r").take_effects(), []);
        assert_eq!(screen.keys("tab d").take_effects(), []);
    }
}

#[test]
fn a_touch_is_only_told() {
    let mut screen = Screen::of("state-touch-key");
    let state = screen.app.state.as_ref().unwrap();
    let touched = state.hosts.iter().find(|host| host.touch_key.is_some());
    let touched = touched.unwrap().clone();
    let list = screen.text();
    assert!(list.contains("! touch key"), "{list}");
    screen.keys(&format!("/ {}! enter*2", touched.name.as_str()));
    let words = screen.words_from(0);
    assert!(words.contains("Touch your security key"), "{words}");
    assert!(words.contains("! touch your key"), "{words}");
    assert!(words.contains("x cancel"), "{words}");
    assert!(screen.app.dialog.is_none());

    // While an answer is on its way too.
    let mut screen = asked("prompt-code");
    screen.keys("1! enter");
    screen.change(|state| {
        let host = state.hosts.iter_mut().find(|host| host.id.0 == "h1");
        host.unwrap().touch_key = Some(Label::from("ED25519-SK SHA256:abc"));
    });
    let words = screen.words_from(0);
    assert!(words.contains("Touch your security key"), "{words}");
}

#[test]
fn a_host_that_needs_a_login_gets_one_with_enter() {
    let mut screen = Screen::of("state-needs-login");
    screen.keys("enter").take_effects();
    let words = screen.words_from(0);
    assert!(words.contains("enter log in"), "{words}");
    let effects = screen.keys("enter").take_effects();
    assert!(matches!(
        &effects[..],
        [Effect::Send(Action::Connect { .. })]
    ));
}

/// Below the edge of a small terminal nobody has compared the fingerprint.
#[test]
fn a_new_host_key_is_trusted_only_after_its_last_line() {
    for size in [(40, 8), (60, 8), (66, 12), (80, 24)] {
        let mut screen = logging_in();
        screen.size = size;
        screen.app.prompt(prompt("prompt-new-host-key"));
        let mut has_seen = false;
        for press in 0.. {
            let view = screen.view();
            let text = super::lines(&super::paint(&view, app::tui::draw::Colors::On)).join("\n");
            has_seen |= text.contains("SHA256:");
            screen.wait(Duration::from_millis(1100));
            let is_at_the_end = view.dialog.unwrap().below == 0;
            screen.keys("y");
            let effects = screen.take_effects();
            if is_at_the_end {
                assert!(has_seen, "{size:?}");
                assert_eq!(effects, answered("p1", Answer::TrustHostKey));
                break;
            }
            // It shows the next part instead.
            assert_eq!(effects, [], "{size:?}");
            assert!(press < 10);
        }
    }
    // Paging does not jump over a line either.
    let mut screen = logging_in();
    screen.size = (40, 8);
    screen.app.prompt(prompt("prompt-new-host-key"));
    let mut seen = vec![];
    for _ in 0..12 {
        let dialog = screen.view().dialog.unwrap();
        for (place, _) in dialog.lines.iter().enumerate() {
            seen.push(dialog.above + place);
        }
        screen.keys("pagedown");
    }
    seen.dedup();
    assert!(seen.windows(2).all(|two| two[1] <= two[0] + 1), "{seen:?}");
}

#[test]
fn ctrl_u_empties_the_field_and_ctrl_h_takes_one_letter() {
    let mut screen = asked("prompt-key-passphrase");
    screen.keys("oops! ctrl-u right! x! ctrl-h enter");
    assert_eq!(screen.take_effects(), answered("p1", text("right")));
    let mut screen = Screen::of("state-main");
    screen.keys("a wrong! ctrl-u right! ctrl-h");
    assert!(
        screen
            .dialog_words()
            .contains("Name in the list righ Address")
    );
    screen.keys("esc / wrong! ctrl-u ma!");
    assert_eq!(screen.app.host_filter.text, "ma");
}

/// The user goes on typing after the first letters were dropped, and sees no field that is too
/// short.
#[test]
fn a_part_that_did_not_count_is_told_until_the_answer_goes() {
    let mut screen = logging_in();
    screen.app.prompt(prompt("prompt-key-passphrase"));
    screen.view();
    screen.keys("cor!");
    screen.wait(Duration::from_millis(700));
    screen.keys("rect!");
    let words = screen.dialog_words();
    assert!(
        words.contains("Press ctrl-u, then type all of it"),
        "{words}"
    );
    screen.keys("ctrl-u");
    let words = screen.dialog_words();
    assert!(!words.contains("do not count"), "{words}");
    screen.keys("correct! enter");
    assert_eq!(screen.take_effects(), answered("p1", text("correct")));

    // The same after a stop.
    let mut screen = asked("prompt-key-passphrase");
    screen.keys("cor!");
    screen.app.stopped();
    screen.view();
    screen.wait(Duration::from_secs(1));
    screen.keys("rect!");
    assert!(screen.dialog_words().contains("was thrown away"));
}

// Add and remove a host

fn filled_in() -> Screen {
    let mut screen = Screen::of("state-main");
    screen.keys("a spruce! tab 192.0.2.9! tab 2222! tab deploy! enter");
    screen
}

#[test]
fn a_host_is_added_and_selected() {
    let mut screen = Screen::of("state-main");
    screen.keys("a enter");
    let words = screen.words_from(0);
    assert!(words.contains("! Type a name."), "{words}");
    // It has gone to that field, and to the next one that is empty.
    screen.keys("spruce! enter 192.0.2.9! enter deploy! enter");
    let expected = |port| Action::AddHost {
        name: "spruce".into(),
        address: "192.0.2.9".into(),
        port,
        user: "deploy".into(),
        key_file: None,
        jump_host: None,
    };
    assert_eq!(screen.take_effects(), [Effect::Send(expected(22))]);

    let mut screen = filled_in();
    let effects = screen.take_effects();
    assert_eq!(effects, [Effect::Send(expected(2222))]);
    // Twice would only fail, and letters must not change what was sent.
    assert_eq!(screen.keys("enter x! enter").take_effects(), []);
    screen.app.sent(ActionId::from("a1"), expected(2222));
    screen.change(|state| {
        let mut host = state.hosts[0].clone();
        host.id = HostId::from("spruce");
        host.connection = Connection::NotConnected;
        state.hosts.push(host);
    });
    let done = Outcome::Done {
        tunnel_id: None,
        host_id: Some("spruce".into()),
    };
    screen.app.reply(&ActionId::from("a1"), done, screen.now);
    assert!(screen.app.dialog.is_none());
    assert_eq!(screen.app.hosts.selected, Some(HostId::from("spruce")));
}

#[test]
fn a_refused_host_stays_in_the_form() {
    use app::proto::reply::{Field, ValueProblem};
    for (field, problem, says) in [
        (
            Field::Name,
            ValueProblem::Taken,
            "Another host already has this name.",
        ),
        (
            Field::Address,
            ValueProblem::NotAllowed,
            "This address is not allowed.",
        ),
        (
            Field::KeyFile,
            ValueProblem::NotFound,
            "There is no such file.",
        ),
        (
            Field::JumpHost,
            ValueProblem::NotFound,
            "There is no host with this name.",
        ),
    ] {
        let mut screen = filled_in();
        let Some(Effect::Send(action)) = screen.take_effects().pop() else {
            panic!("nothing sent");
        };
        screen.app.sent(ActionId::from("a1"), action.clone());
        let failed = Outcome::Failed {
            error: Error::InvalidValue { field, problem },
            ssh_text: ForeignText::default(),
        };
        screen.app.reply(&ActionId::from("a1"), failed, screen.now);
        let words = screen.dialog_words();
        assert!(words.contains(says), "{words}");
        let label = format!("> {}", ask::field(field));
        assert!(words.contains(&label), "{words}");
        assert!(words.contains("192.0.2.9") && words.contains("deploy"));
        assert_eq!(screen.keys("enter").take_effects(), [Effect::Send(action)]);
    }
}

#[test]
fn a_paste_stays_in_its_field_of_the_form() {
    let mut screen = Screen::of("state-main");
    screen.keys("a");
    paste(&mut screen, "spruce\n");
    paste(&mut screen, "one\ntwo");
    let words = screen.dialog_words();
    assert!(
        words.contains("> Name in the list spruce Address"),
        "{words}"
    );
    assert!(words.contains("none of it was used"), "{words}");
    assert_eq!(screen.take_effects(), []);
    // The end of a long text is in sight, which is where it goes on.
    paste(&mut screen, &"-long".repeat(20));
    screen.keys("end!");
    assert!(screen.dialog_words().contains("g-long-longend"));
}

#[test]
fn only_an_added_host_can_be_removed() {
    let mut screen = Screen::of("state-host-added");
    assert!(!screen.keys("home").words_from(0).contains("x remove host"));
    assert_eq!(screen.keys("x").take_effects(), []);
    screen.keys("/ spruce! enter");
    assert!(screen.words_from(0).contains("x remove host"));
    screen.keys("x enter x esc");
    assert_eq!(screen.take_effects(), []);
    screen.keys("x");
    let words = screen.words_from(0);
    assert!(words.contains("Remove spruce-api?"), "{words}");
    let host_id = HostId::from("h12");
    let remove = Effect::Send(Action::RemoveHost { host_id });
    assert_eq!(screen.keys("y").take_effects(), [remove]);

    // Not while it is in use, or needed by another one.
    let connected = Connection::Connected { response_ms: 1 };
    for (connection, why) in [
        (connected, "Disconnect it before"),
        (Connection::Connecting, "It is connecting"),
        (
            Connection::NotConnected,
            "atlas-staging connects through it",
        ),
    ] {
        let mut screen = Screen::of("state-host-added");
        screen.change(|state| {
            let host = state.hosts.iter_mut().find(|host| host.id.0 == "h12");
            host.unwrap().connection = connection;
            let other = state.hosts.iter_mut().find(|host| host.id.0 == "h1");
            let target = other.unwrap().target.as_mut().unwrap();
            target.jump_host = Some(Label::from("edge,me@h12:22"));
        });
        screen.keys("/ spruce! enter x");
        let words = screen.words_from(0);
        assert!(words.contains(why), "{words}");
        assert!(screen.app.dialog.is_none());
    }
}

/// Names as long as they can be, letters of two cells, and a path without a place to break it.
#[test]
fn the_longest_names_keep_the_frame_and_the_keys() {
    let long = "bartholomew.fitzgerald-build-agent-07.northwind-industries-holdings.example.com";
    let names = [
        long.to_string(),
        "ไทย-เซิร์ฟเวอร์-ทดสอบ-ที่มีชื่อยาวมาก-สำหรับ-การเชื่อมต่อ".into(),
        "東京データセンター本番環境データベースサーバー第一号機".into(),
        "🚀".repeat(30),
        "x".into(),
    ];
    let sizes = [(80, 24), (200, 60), (60, 16), (40, 8)];
    for name in &names {
        let mut screens = vec![];
        for question in [
            "prompt-key-passphrase",
            "prompt-password-again",
            "prompt-code",
            "prompt-proxy-command",
            "prompt-new-host-key",
        ] {
            let mut prompt = prompt(question);
            prompt.login_host = Label::from(name.as_str());
            prompt.login_user = Label::from(name.as_str());
            if let Question::KeyPassphrase { key_file } = &mut prompt.question {
                *key_file = Label::from(format!("/home/{name}/.ssh/{name}").as_str());
            }
            let mut screen = logging_in();
            screen.app.prompt(prompt);
            screens.push(screen);
        }
        let mut changed = Screen::of("state-host-key-changed-jump");
        changed.keys("/ maple-db! enter*3");
        changed.change(|state| {
            for host in &mut state.hosts {
                host.name = Label::from(name.as_str());
                if let Connection::HostKeyChanged { jump_host, .. } = &mut host.connection {
                    *jump_host = Some(Label::from(name.as_str()));
                }
            }
        });
        screens.push(changed);
        let mut removed = Screen::of("state-host-added");
        removed.keys("/ spruce! enter x");
        removed.change(|state| {
            for host in &mut state.hosts {
                host.name = Label::from(name.as_str());
            }
        });
        screens.push(removed);
        let mut added = Screen::of("state-main");
        added.keys("a");
        paste(&mut added, name);
        screens.push(added);
        for screen in &screens {
            for size in sizes {
                let view = app::tui::view::build(&screen.app, size);
                let buffer = super::paint(&view, app::tui::draw::Colors::On);
                let text = super::lines(&buffer).join("\n");
                let dialog = view.dialog.unwrap_or_else(|| panic!("{size:?}\n{text}"));
                let height = dialog.lines.len() + dialog.keys.len() + 2;
                assert!(dialog.y + height <= size.1.into(), "{size:?}\n{text}");
                for y in dialog.y + 1..dialog.y + height - 1 {
                    for x in [dialog.x, dialog.x + dialog.width - 1] {
                        let cell = buffer[(x as u16, y as u16)].symbol();
                        assert_eq!(cell, "│", "{size:?} row {y}\n{text}");
                    }
                }
                assert!(
                    text.contains("esc c") || text.contains("enter cancel"),
                    "{text}"
                );
            }
        }
    }
}
