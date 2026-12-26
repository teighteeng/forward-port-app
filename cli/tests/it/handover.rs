//! A newer build takes over while something is going on: a login, a port that opens, or another
//! newer build. Afterwards nothing is open that the next daemon does not show.

use std::fs;
use std::io::Write;
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::{Action, OpenTo};
use app::proto::frame::to_line;
use app::proto::prompt::Question;
use app::proto::reply::Error;
use app::proto::state::*;
use app::proto::{
    Answer, ClientKind, ClientMessage, ClosingReason, DaemonMessage, PROTOCOL, Verdict, Welcome,
};

use crate::client::{Raw, is_done, signal, wait_until};
use crate::crash::{assert_as_shown, is_connected, journal};
use crate::daemon::fake_daemon;
use crate::exposes::{self, PATIENCE, PUBLIC, expose, server_port, who, world_with_tool};
use crate::logins::{answer, ask, assert_killed_in_silence, password_world, screen};
use crate::rig::{HOST, StateDir, free_port};
use crate::tunnels::{World, ask as ask_port, program};

const NEWER: u64 = u64::MAX - 1;
const NEWEST: u64 = u64::MAX;

fn newer(world: &World, build: u64) -> Raw {
    let mut raw = Raw::connect(&world.home);
    raw.stream.set_read_timeout(Some(PATIENCE)).unwrap();
    raw.send(&ClientMessage::Hello(app::proto::Hello {
        protocol: PROTOCOL + 1,
        build,
        client: ClientKind::Tui,
        can_take_over: true,
    }));
    raw
}

fn verdict(raw: &mut Raw) -> Verdict {
    match raw.read() {
        Some(DaemonMessage::Welcome(welcome)) => welcome.verdict,
        other => panic!("not a welcome: {other:?}"),
    }
}

fn log(world: &World) -> String {
    fs::read_to_string(world.home.paths().daemon_log()).unwrap()
}

/// Two of them wait, and only the newest one gets it: the other one must not start a daemon too.
#[test]
fn a_login_that_is_open_is_finished_first() {
    let world = password_world();
    let mut client = screen(&world.home, ClientKind::Tui);
    let question = ask(&mut client, HOST);
    assert_eq!(question.question, Question::Password);
    let (mut first, mut second) = (newer(&world, NEWEST), newer(&world, NEWER));
    assert_eq!(verdict(&mut first), Verdict::HandoverWaiting);
    assert_eq!(verdict(&mut second), Verdict::HandoverWaiting);
    // Longer than anything else may take. The user is still asked, and others can still come.
    thread::sleep(Duration::from_secs(6));
    assert!(world.home.paths().socket().exists());
    assert!(is_done(
        &Raw::join(&world.home).act("x", Action::Scan { host_id: None })
    ));

    answer(&mut client, &question, Answer::Cancel);
    assert!(!is_done(&client.wait_for("a1")));
    assert_eq!(verdict(&mut first), Verdict::HandingOver);
    first.assert_end();
    second.assert_closed(ClosingReason::Handover);
    client.wait_closed(ClosingReason::Handover);
    assert!(!world.home.paths().socket().exists());
    wait_until("it has ended", || world.home.daemons().is_empty());
    assert_killed_in_silence(&world);
}

#[test]
fn a_newer_client_that_leaves_changes_nothing() {
    let world = password_world();
    let mut client = screen(&world.home, ClientKind::Tui);
    let question = ask(&mut client, HOST);
    let mut waiting = newer(&world, NEWER);
    assert_eq!(verdict(&mut waiting), Verdict::HandoverWaiting);
    drop(waiting);
    thread::sleep(Duration::from_millis(300));
    answer(&mut client, &question, Answer::Cancel);
    client.wait_for("a1");
    let daemon = world.home.daemons();
    thread::sleep(Duration::from_secs(1));
    assert!(is_done(&client.act("b", Action::Scan { host_id: None })));
    assert_eq!(world.home.daemons(), daemon);
}

/// The scan of the server takes so long, and with it the opening of an expose.
fn slow(seconds: f32) -> (World, Raw) {
    let (world, tool) = world_with_tool(PUBLIC);
    world.forward(program("forwarded"));
    let client = exposes::client(&world);
    tool.says(&format!("sleep {seconds}; real \"$@\""));
    (world, client)
}

#[test]
fn a_port_that_opens_is_open_before_the_handover() {
    // On a busy machine it can take longer than the handover waits. That is the next test.
    let is_in_time = (0..5).any(|_| opens_before_the_handover());
    assert!(is_in_time);
}

/// Whether it was open in time.
fn opens_before_the_handover() -> bool {
    // Takes about a second by itself, and the handover waits for 4.
    let (world, mut client) = slow(0.0);
    let master = world.master();
    client.start("a", expose(program("hello"), server_port(), OpenTo::Anyone));
    client.wait_for_state(|state| state.tunnels.len() == 2);
    let mut newer = newer(&world, NEWER);
    let asked = Instant::now();
    loop {
        match client.read() {
            Some(DaemonMessage::State(_)) => {}
            Some(DaemonMessage::Reply { outcome, .. }) => break assert!(is_done(&outcome)),
            Some(DaemonMessage::Closing { .. }) => {
                assert!(log(&world).contains("something still opens or closes"));
                return false;
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(verdict(&mut newer), Verdict::HandingOver);
    assert!(asked.elapsed() < Duration::from_secs(5));
    client.wait_closed(ClosingReason::Handover);
    let phases = || -> Vec<_> {
        let journal = journal(&world);
        let tunnels = journal["tunnels"].as_array().unwrap().clone();
        tunnels.into_iter().map(|it| it["phase"].clone()).collect()
    };
    assert_eq!(phases(), ["open", "open"]);

    let mut client = exposes::client(&world);
    let state = client.wait_for_state(|state| {
        is_connected(state) && who(&state.tunnels[1]) == WhoCanConnect::Anyone
    });
    assert_eq!(state.tunnels.len(), 2);
    assert_eq!(world.master(), master);
    assert_as_shown(&world);
    true
}

/// It cannot wait for ever: a client gives up after 5 seconds.
#[test]
fn a_port_that_takes_too_long_goes_with_its_connection() {
    // Longer than the handover waits.
    let (world, mut client) = slow(5.0);
    let master = world.master();
    client.start("a", expose(program("hello"), server_port(), OpenTo::Anyone));
    client.wait_for_state(|state| state.tunnels.len() == 2);
    // After the first scan. Before that ssh was asked for nothing, and its connection could stay.
    let deadline = Instant::now() + Duration::from_secs(30);
    while journal(&world)["connections"][0]["probe"].is_null() {
        assert!(Instant::now() < deadline, "there is no probe");
        thread::sleep(Duration::from_millis(20));
    }
    let mut newer = newer(&world, NEWER);
    let asked = Instant::now();
    assert_eq!(verdict(&mut newer), Verdict::HandingOver);
    let took = asked.elapsed();
    assert!(
        took > Duration::from_secs(3) && took < Duration::from_secs(5),
        "{took:?}"
    );
    let mut client = exposes::client(&world);
    // The one that was open before is wanted, and the other one never was open.
    let state = client.wait_for_state(|state| {
        is_connected(state) && state.tunnels[0].status == TunnelStatus::Open
    });
    assert_eq!(state.tunnels.len(), 1);
    assert_ne!(world.master(), master);
    assert_eq!(
        ask_port(state.tunnels[0].local_port).as_deref(),
        Some("forwarded")
    );
    assert_as_shown(&world);
}

/// What waited for the end of the daemon happens after all, and a stop does not wait.
#[test]
fn actions_go_on_when_the_newer_client_leaves() {
    let (world, mut client) = slow(1.0);
    let forwarded = world.state().tunnels[0].id.clone();
    client.start("a", expose(program("hello"), server_port(), OpenTo::Anyone));
    client.wait_for_state(|state| state.tunnels.len() == 2);
    let newer = newer(&world, NEWER);
    wait_until("it is noticed", || {
        log(&world).contains("wants to take over")
    });
    let (server_port, local_port) = (program("later"), free_port());
    let forward = Action::Forward {
        host_id: HOST.into(),
        server_port,
        local_port,
    };
    client.start("b", forward);
    let tunnel_id = forwarded.clone();
    client.start("c", Action::Stop { tunnel_id });
    thread::sleep(Duration::from_millis(300));
    let has_it = |state: &app::proto::State| {
        let mut tunnels = state.tunnels.iter();
        tunnels.any(|tunnel| tunnel.server_port == server_port)
    };
    assert!(!has_it(&world.state()));
    drop(newer);
    let state = exposes::client(&world).wait_for_state(|state| {
        let is_open = |tunnel: &Tunnel| tunnel.status == TunnelStatus::Open;
        has_it(state) && state.tunnels.len() == 2 && state.tunnels.iter().all(is_open)
    });
    assert!(state.tunnels.iter().all(|tunnel| tunnel.id != forwarded));
    assert_eq!(ask_port(local_port).as_deref(), Some("later"));
    assert_as_shown(&world);
}

/// The user is asked something, so also the daemon without a parent goes on for now.
#[test]
fn a_daemon_without_a_parent_waits_for_a_login_too() {
    let world = password_world();
    let mut client = screen(&world.home, ClientKind::Tui);
    let question = ask(&mut client, HOST);
    let daemon = world.home.daemons();
    signal(world.home.parents()[0], "-KILL");
    thread::sleep(Duration::from_secs(1));
    assert_eq!(world.home.daemons(), daemon);
    answer(&mut client, &question, Answer::Cancel);
    client.wait_for("a1");
    wait_until("there is a new one", || {
        let daemons = world.home.daemons();
        daemons.len() == 1 && daemons != daemon && world.home.parents().len() == 1
    });
}

/// A real client that is newer than the daemon.
#[test]
fn a_command_waits_as_long_as_the_login_takes_and_says_so() {
    let home = StateDir::new();
    let listener = fake_daemon(&home);
    let mut command = home.fwd(&["status"]);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let command = command.spawn().unwrap();
    let mut old = Raw::over(listener.accept().unwrap().0);
    let _: Option<ClientMessage> = old.reader.read().unwrap();
    let mut say = |verdict| {
        let welcome = DaemonMessage::Welcome(Welcome {
            protocol: PROTOCOL,
            build: 1,
            client_id: "c1".into(),
            verdict,
        });
        old.stream.write_all(&to_line(&welcome).unwrap()).unwrap();
    };
    say(Verdict::HandoverWaiting);
    // Longer than it waits for a daemon that starts.
    thread::sleep(Duration::from_secs(11));
    assert!(home.daemons().is_empty());
    fs::remove_file(home.paths().socket()).unwrap();
    say(Verdict::HandingOver);
    drop((old, listener));
    let output = command.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("a login is open in it"), "{stderr}");
    assert_eq!(home.daemons().len(), 1);
}

/// The newer client leaves, and the port that was to open before the stop stays closed. The stop
/// has ended the other one, so nothing opens at all.
#[test]
fn a_stop_ends_what_waited_before_it() {
    let (world, tool) = world_with_tool(PUBLIC);
    let mut client = exposes::client(&world);
    let saved = exposes::open(&mut client, program("saved"), OpenTo::Anyone);
    let save = Action::ChangeTunnel {
        tunnel_id: saved.id.clone(),
        saved: Some(true),
        auto_reconnect: None,
        start_at_login: None,
    };
    assert!(is_done(&client.act("save", save)));
    let stop = || Action::Stop {
        tunnel_id: saved.id.clone(),
    };
    let start = || Action::Start {
        tunnel_id: saved.id.clone(),
    };
    let disconnect = || Action::Disconnect {
        host_id: HOST.into(),
    };
    let later = program("later");
    let new = || expose(later, server_port(), OpenTo::Anyone);
    let cancelled = Error::LoginCancelled { timed_out: None };
    assert!(is_done(&client.act("stop", stop())));
    let cases = [
        (start(), stop()),
        (start(), disconnect()),
        (new(), disconnect()),
        (start(), Action::StopAll),
        (new(), Action::StopAll),
    ];
    // Each has its own connection, because their replies come in any order.
    let mut busy = exposes::client(&world);
    let mut opener = exposes::client(&world);
    for (number, (opens, ends)) in cases.into_iter().enumerate() {
        let about = format!("{opens:?}, {ends:?}");
        tool.says("sleep 1; real \"$@\"");
        let id = |name: &str| format!("{name}{number}");
        let connect = Action::Connect {
            host_id: HOST.into(),
        };
        assert!(is_done(&client.act(&id("connect"), connect)));
        // Something that opens, so that the handover waits.
        let opening = expose(program("busy"), server_port(), OpenTo::Anyone);
        busy.start(&id("busy"), opening);
        client.wait_for_state(|state| state.tunnels.len() == 2);
        let newer = newer(&world, NEWER);
        wait_until("it is noticed", || {
            log(&world).matches("wants to take over").count() > number
        });
        opener.start(&id("opens"), opens);
        // It waits, and an action that changes nothing goes through at once.
        opener.start(&id("seen"), show_nothing());
        opener.wait_for(&id("seen"));
        if !matches!(ends, Action::Stop { .. }) {
            // Its end takes 2 seconds then. Without anything that ends, the newer one takes over.
            signal(world.home.masters()[0], "-STOP");
        }
        client.start(&id("ends"), ends);
        let opened = opener.wait_for(&id("opens"));
        assert_eq!(exposes::failure(opened), cancelled, "{about}");
        drop(newer);
        client.wait_for(&id("ends"));
        busy.wait_for(&id("busy"));
        let state = client.wait_for_state(|state| {
            let is_changing =
                |it: &Tunnel| matches!(it.status, TunnelStatus::Checking | TunnelStatus::Opening);
            !state.tunnels.iter().any(is_changing)
        });
        let now = state.tunnels.iter().find(|it| it.id == saved.id).unwrap();
        assert_eq!(now.status, TunnelStatus::NotRunning, "{about}");
        let has_new = state.tunnels.iter().any(|it| it.local_port == later);
        assert!(!has_new, "{about}");
        assert_eq!(ask_port(saved.server_port), None, "{about}");
        assert!(is_done(&client.act(&id("all"), Action::StopAll)));
        client.wait_for_state(|state| state.tunnels.len() == 1);
    }
}

fn show_nothing() -> Action {
    Action::ShowHost {
        host_id: None,
        shows_list: None,
    }
}
