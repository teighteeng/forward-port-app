//! After a sleep or on another network: which connections are still alive, and what the user sees
//! until that is known.

use std::fs;
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::{Action, CheckCause, OpenTo};
use app::proto::state::*;
use app::proto::{Answer, ClientKind, ClientMessage, Secret, State};

use crate::client::{Raw, is_done, signal, wait_until};
use crate::crash::{assert_as_shown, is_connected};
use crate::exposes::{self, PATIENCE, PUBLIC, get, open, process_with_port, who, world};
use crate::rig::{HOST, StateDir, free_port};
use crate::tunnels::{World, ask, host, program};

fn check(client: &mut Raw, cause: CheckCause) {
    assert!(is_done(
        &client.act("check", Action::CheckConnections { cause })
    ));
}

fn log(world: &World) -> String {
    fs::read_to_string(world.home.paths().daemon_log()).unwrap()
}

/// What the daemon takes for a while in which the machine was asleep.
fn jump(world: &World, seconds: &str) {
    let file = world.home.paths().state_dir.join("test-clock-ahead");
    fs::write(file, seconds).unwrap();
}

fn attempt(state: &State) -> Option<(u32, DropCause)> {
    match host(state, HOST).connection {
        Connection::Reconnecting { attempt, cause } => Some((attempt, cause)),
        _ => None,
    }
}

#[test]
fn a_connection_that_answers_stays_and_its_ports_are_confirmed_again() {
    let after_check = [
        (PUBLIC, OpenTo::Anyone, WhoCanConnect::NotConfirmed),
        ("", OpenTo::ServerOnly, WhoCanConnect::ServerOnly),
    ];
    for (config, open_to, unsure) in after_check {
        let world = world(config);
        let mut client = exposes::client(&world);
        let forward = world.forward(program("forwarded"));
        let expose = open(&mut client, program("exposed"), open_to);
        let sure = who(&expose);
        let master = world.master();
        for cause in [CheckCause::NetworkChanged, CheckCause::WokeUp] {
            check(&mut client, cause);
            assert_eq!(who(get(client.state.as_ref().unwrap(), &expose.id)), unsure);
            let state = client.wait_for_state(|state| who(get(state, &expose.id)) == sure);
            assert!(is_connected(&state));
        }
        assert_eq!(world.master(), master);
        assert_eq!(ask(forward.local_port).as_deref(), Some("forwarded"));
        assert_as_shown(&world);
    }
}

/// Then ssh is left to notice a dead one, and the ports are confirmed again as after an answer.
#[test]
fn a_test_that_panics_ends_too() {
    let world = world(PUBLIC);
    let mut client = exposes::client(&world);
    // So that no other scan does it.
    let settings = Action::ChangeSettings {
        scan_every_seconds: Some(3600),
        auto_reconnect: None,
    };
    assert!(is_done(&client.act("s", settings)));
    let tunnel = open(&mut client, program("hello"), OpenTo::Anyone);
    let hook = world.home.paths().state_dir.join("test-check-panics");
    fs::write(hook, "1").unwrap();
    check(&mut client, CheckCause::WokeUp);
    assert_eq!(
        who(get(client.state.as_ref().unwrap(), &tunnel.id)),
        WhoCanConnect::NotConfirmed
    );
    client.wait_for_state(|state| who(get(state, &tunnel.id)) == WhoCanConnect::Anyone);
    assert!(log(&world).contains("a test wants this"));
}

/// The clock alone closes nothing, and neither does one test without an answer.
#[test]
fn after_a_sleep_a_dead_connection_is_closed_after_the_second_test() {
    let world = world(PUBLIC);
    let mut client = exposes::client(&world);
    let tunnel = open(&mut client, program("hello"), OpenTo::Anyone);
    let (master, server) = (world.master(), process_with_port(tunnel.server_port));

    // The network is back after the first one.
    signal(server, "-STOP");
    jump(&world, "3600");
    client.wait_for_state(|state| who(&state.tunnels[0]) == WhoCanConnect::NotConfirmed);
    let asleep = Instant::now();
    wait_until("the first test starts", || log(&world).contains("asleep"));
    while !log(&world).contains("testing it once more") {
        assert!(asleep.elapsed() < Duration::from_secs(8));
        thread::sleep(Duration::from_millis(50));
    }
    signal(server, "-CONT");
    client.wait_for_state(|state| who(&state.tunnels[0]) == WhoCanConnect::Anyone);
    assert_eq!(world.master(), master);
    assert_eq!(log(&world).matches("asleep").count(), 1);

    // It does not come back.
    signal(server, "-STOP");
    jump(&world, "7200");
    client.wait_for_state(|state| who(&state.tunnels[0]) == WhoCanConnect::NotConfirmed);
    let asleep = Instant::now();
    let state = client.wait_for_state(|state| !is_connected(state));
    let took = asleep.elapsed();
    assert!(took > Duration::from_secs(14), "{took:?}");
    assert!(took < Duration::from_secs(20), "{took:?}");
    assert_eq!(attempt(&state), Some((1, DropCause::WokeUp)));
    assert_eq!(state.tunnels[0].status, TunnelStatus::Reconnecting);
    signal(server, "-CONT");
    let state = client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Open);
    assert_eq!(state.tunnels[0].id, tunnel.id);
    assert_eq!(who(&state.tunnels[0]), WhoCanConnect::Anyone);
    assert_as_shown(&world);
}

/// It would not come back without its user. The next daemon knows that too, and one that finds
/// nothing about it in the journal takes it for granted.
#[test]
fn a_connection_with_a_typed_login_is_left_to_ssh() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum After {
        Login,
        Crash,
        CrashOfAnOlderBuild,
    }
    let try_out = |after: After| {
        let world = exposes::world_that_asks();
        world.ok(&["status"]);
        let mut client = Raw::join_as(&world.home, ClientKind::Tui);
        client.stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let host_id = HOST.into();
        client.start("a", Action::Connect { host_id });
        let prompt_id = exposes::prompt(&mut client).id;
        let text = Secret::new("secret".into());
        let answer = Answer::Text { text };
        client.send(&ClientMessage::Answer { prompt_id, answer });
        assert!(is_done(&client.wait_for("a")));
        let tunnel = open(&mut client, program("hello"), OpenTo::ServerOnly);
        let (master, server) = (world.master(), process_with_port(tunnel.server_port));
        if after != After::Login {
            world.home.kill_daemon_and_parent();
            let mut journal = crate::crash::journal(&world);
            let connection = journal["connections"][0].as_object_mut().unwrap();
            assert_eq!(connection["needs_somebody"], true);
            if after == After::CrashOfAnOlderBuild {
                connection.remove("needs_somebody");
                let file = world.home.paths().session_file();
                fs::write(file, journal.to_string()).unwrap();
            }
            client = exposes::client(&world);
            client.wait_for_state(is_connected);
        }

        signal(server, "-STOP");
        check(&mut client, CheckCause::WokeUp);
        let started = Instant::now();
        while !log(&world).contains("left to ssh") {
            assert!(started.elapsed() < PATIENCE, "{after:?}: {}", log(&world));
            thread::sleep(Duration::from_millis(50));
        }
        signal(server, "-CONT");
        let state = world.state();
        assert!(is_connected(&state), "{after:?}: {state:?}");
        assert_eq!(world.master(), master);
        assert_eq!(ask(tunnel.server_port).as_deref(), Some("hello"));
        assert_as_shown(&world);
    };
    thread::scope(|scope| {
        for after in [After::Login, After::Crash, After::CrashOfAnOlderBuild] {
            scope.spawn(move || try_out(after));
        }
    });
}

#[test]
fn the_pauses_start_again_after_a_change_of_the_network() {
    let mut world = World::new();
    let tunnel = world.forward(program("hello"));
    let mut client = exposes::client(&world);
    world.rig.stop_server();
    client.wait_for_state(|state| attempt(state).is_some_and(|(number, _)| number == 4));
    world.rig.start_server_again("");
    // Else the next try would come after 10 s.
    let changed = Instant::now();
    check(&mut client, CheckCause::NetworkChanged);
    let state = client.state.clone().unwrap();
    assert_eq!(attempt(&state), Some((1, DropCause::NetworkChanged)));
    client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Open);
    assert!(changed.elapsed() < Duration::from_secs(5));
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
}

/// A host that could not be reached is looked at again at once, and else after 15 s.
#[test]
fn answers_from_another_network_do_not_count() {
    let port = free_port();
    let home = StateDir::with_files(&format!("Host late\n  Port {port}\n"), &[]);
    home.fwd(&["status"]).output().unwrap();
    let mut client = Raw::join_as(&home, ClientKind::Tui);
    client.stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let show = Action::ShowHost {
        host_id: None,
        shows_list: Some(true),
    };
    client.act("a", show);
    let reach = |state: &State| state.hosts[0].reach;
    client.wait_for_state(|state| reach(state) == Reach::Unreachable);
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let checked = Instant::now();
    check(&mut client, CheckCause::NetworkChanged);
    client.wait_for_state(|state| reach(state) == Reach::Reachable);
    assert!(checked.elapsed() < Duration::from_secs(5));

    drop(listener);
    // A program that another test starts right now has a copy of it for a moment.
    let answers = || TcpStream::connect(("127.0.0.1", port)).is_ok();
    wait_until("nothing answers there", || !answers());
    check(&mut client, CheckCause::NetworkChanged);
    client.wait_for_state(|state| reach(state) == Reach::Unreachable);
    let gone = Instant::now();
    let _listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    client.wait_for_state(|state| reach(state) == Reach::Reachable);
    let took = gone.elapsed();
    assert!(
        took > Duration::from_secs(13) && took < Duration::from_secs(25),
        "{took:?}"
    );
}
