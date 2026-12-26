//! Saved tunnels, start at login and the settings. A start of the system is a made-up one: a
//! debug build of the daemon reads from a file which one it is.

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::{Action, OpenTo};
use app::proto::reply::{Error, Field, ValueProblem};
use app::proto::state::*;
use app::proto::{ClientKind, Outcome, State, TunnelId};
use serde_json::{Value, json};

use crate::client::{Raw, is_done, signal, wait_until};
use crate::crash::{assert_as_shown, is_connected, journal};
use crate::exposes::{
    PATIENCE, PUBLIC, Program, Tool, allow, client, expose, failure, get, look, named, open,
    open_ports, server_port, who, world,
};
use crate::rig::{HOST, StateDir, free_port, write_ssh_config};
use crate::tunnels::{World, ask, host, program};

const CHANGED: TunnelStatus = TunnelStatus::Closed {
    reason: ClosedReason::ProgramChanged,
};

fn file(world: &World, name: &str) -> PathBuf {
    world.home.paths().state_dir.join(name)
}

/// Before the first command.
fn boot(world: &World, name: &str) {
    world.home.paths().make_state_dir().unwrap();
    fs::write(file(world, "test-boot"), name).unwrap();
}

fn saved_file(world: &World) -> Value {
    serde_json::from_slice(&fs::read(world.home.paths().saved_file()).unwrap()).unwrap()
}

/// The system goes down and up again, and nobody has started the daemon yet.
fn restart(world: &World, name: &str) {
    let masters = world.home.masters();
    world.home.kill_daemon_and_parent();
    masters.iter().for_each(|pid| signal(*pid, "-KILL"));
    boot(world, name);
}

fn change(
    id: &TunnelId,
    saved: Option<bool>,
    auto_reconnect: Option<bool>,
    start_at_login: Option<bool>,
) -> Action {
    Action::ChangeTunnel {
        tunnel_id: id.clone(),
        saved,
        auto_reconnect,
        start_at_login,
    }
}

fn act(client: &mut Raw, action: Action) -> Outcome {
    client.act("act", action)
}

fn done(client: &mut Raw, action: Action) {
    let outcome = act(client, action);
    assert!(is_done(&outcome), "{outcome:?}");
}

fn save(client: &mut Raw, id: &TunnelId) {
    done(client, change(id, Some(true), None, None));
}

fn save_for_login(client: &mut Raw, id: &TunnelId) {
    done(client, change(id, Some(true), None, Some(true)));
}

fn stop(client: &mut Raw, id: &TunnelId) {
    let tunnel_id = id.clone();
    done(client, Action::Stop { tunnel_id });
}

fn start(id: &TunnelId) -> Action {
    Action::Start {
        tunnel_id: id.clone(),
    }
}

fn is(state: &State, id: &TunnelId, status: &TunnelStatus) -> bool {
    get(state, id).status == *status
}

fn status(client: &Raw, id: &TunnelId) -> TunnelStatus {
    get(client.state.as_ref().unwrap(), id).status.clone()
}

fn is_shown(state: &State, id: &TunnelId) -> bool {
    state.tunnels.iter().any(|tunnel| tunnel.id == *id)
}

fn connect() -> Action {
    Action::Connect {
        host_id: HOST.into(),
    }
}

#[test]
fn what_starts_at_login_does_so_once_for_each_start_of_the_system() {
    let world = World::new();
    boot(&world, "one");
    let at_login = world.forward(program("a"));
    let other = world.forward(program("b"));
    let unsaved = world.forward(program("c"));
    let mut before = client(&world);
    save(&mut before, &other.id);
    save_for_login(&mut before, &at_login.id);
    assert_eq!(saved_file(&world)["boot"], "one");

    // It is this start of the system still, so all go on, and none is started by the list.
    world.home.kill_daemon_and_parent();
    let mut same = client(&world);
    same.wait_for_state(|state| {
        state.tunnels.len() == 3
            && state
                .tunnels
                .iter()
                .all(|it| it.status == TunnelStatus::Open)
    });

    restart(&world, "two");
    let mut client = client(&world);
    let state = client.wait_for_state(|state| is(state, &at_login.id, &TunnelStatus::Open));
    assert_eq!(ask(at_login.local_port).as_deref(), Some("a"));
    assert!(is(&state, &other.id, &TunnelStatus::NotRunning));
    assert_eq!(ask(other.local_port), None);
    assert!(!is_shown(&state, &unsaved.id));
    let ids: Vec<_> = state.tunnels.iter().map(|tunnel| &tunnel.id).collect();
    assert_eq!(ids, [&at_login.id, &other.id]);
    assert!(get(&state, &at_login.id).start_at_login);
    assert_eq!(saved_file(&world)["boot"], "two");
    assert_as_shown(&world);

    // What the user has stopped stays stopped, whoever starts the daemon again.
    stop(&mut client, &at_login.id);
    assert_eq!(status(&client, &at_login.id), TunnelStatus::NotRunning);
    world.home.kill_daemon_and_parent();
    let state = world.state();
    assert!(is(&state, &at_login.id, &TunnelStatus::NotRunning));
    assert_eq!(state.tunnels.len(), 2);
    assert_as_shown(&world);

    // A new one never has the id of one from before.
    let new = world.forward(program("d"));
    assert!(new.id != at_login.id && new.id != other.id);
}

/// The daemon crashes at each point after the list was read. The tunnel starts, and once.
#[test]
fn a_crash_while_it_starts_loses_nothing() {
    let world = World::new();
    boot(&world, "one");
    let tunnel = world.forward(program("a"));
    save_for_login(&mut client(&world), &tunnel.id);
    restart(&world, "two");
    // The first daemon ends as soon as the start of the system is written down.
    let hook = file(&world, "test-end-after-saving");
    fs::write(&hook, "").unwrap();
    let mut first = world.home.fwd(&["status"]).spawn().unwrap();
    wait_until("it is written down", || saved_file(&world)["boot"] == "two");
    fs::remove_file(&hook).unwrap();
    first.wait().unwrap();
    let mut client = client(&world);
    client.wait_for_state(|state| is(state, &tunnel.id, &TunnelStatus::Open));
    assert_eq!(client.state.as_ref().unwrap().tunnels.len(), 1);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("a"));
    assert_as_shown(&world);
}

#[test]
fn a_public_port_opens_at_login_only_for_its_own_program() {
    let world = world(PUBLIC);
    boot(&world, "0");
    let port = server_port();
    let first = Program::start(&world, "first", port);
    let mut before = client(&world);
    let tunnel = open(&mut before, port, OpenTo::Anyone);
    save_for_login(&mut before, &tunnel.id);
    let agreed = json!({"open_to": "anyone", "behind": {"program": "first"}});
    assert_eq!(saved_file(&world)["tunnels"][0]["expose"], agreed);

    restart(&world, "1");
    let mut again = client(&world);
    let state = again.wait_for_state(|state| is(state, &tunnel.id, &TunnelStatus::Open));
    assert_eq!(who(get(&state, &tunnel.id)), WhoCanConnect::Anyone);
    assert!(get(&state, &tunnel.id).needs_look);
    assert_as_shown(&world);

    // Another one has the port.
    restart(&world, "2");
    drop(first);
    let second = Program::start(&world, "second", port);
    let mut again = client(&world);
    let state = again.wait_for_state(|state| is(state, &tunnel.id, &CHANGED));
    let closed = get(&state, &tunnel.id);
    assert_eq!(closed.program, named("second"));
    assert_eq!(closed.program_before, named("first"));
    assert!(closed.needs_look);
    assert!(open_ports(&world).is_empty());
    // Nobody has agreed to that one.
    assert_eq!(saved_file(&world)["tunnels"][0]["expose"], agreed);

    // Nothing has it yet: the first one to come has to be the right one.
    restart(&world, "3");
    drop(second);
    let mut again = client(&world);
    let state = again.wait_for_state(|state| is(state, &tunnel.id, &TunnelStatus::Open));
    assert_eq!(get(&state, &tunnel.id).answering, Answering::No);
    assert_eq!(saved_file(&world)["tunnels"][0]["expose"], agreed);
    let _second = Program::start(&world, "second", port);
    look(&mut again, &tunnel.id);
    again.wait_for_state(|state| is(state, &tunnel.id, &CHANGED));
    assert!(open_ports(&world).is_empty());

    // The answer of the user counts from then on.
    let tunnel_id = tunnel.id.clone();
    done(&mut again, allow(tunnel_id));
    let agreed = &saved_file(&world)["tunnels"][0]["expose"]["behind"];
    assert_eq!(*agreed, json!({"program": "second"}));
    restart(&world, "4");
    client(&world).wait_for_state(|state| is(state, &tunnel.id, &TunnelStatus::Open));
}

#[test]
fn a_public_port_for_a_program_without_a_name_stays_closed_at_login() {
    let world = world(PUBLIC);
    boot(&world, "one");
    let here = Tool::new(world.home.dir.join("tool"));
    here.says("real \"$@\" | sed 's/users:.*//'");
    let begin = || begin_with(&world, &here);
    let mut before = begin();
    let public = open(&mut before, program("hello"), OpenTo::Anyone);
    save_for_login(&mut before, &public.id);
    let agreed = json!({"open_to": "anyone", "behind": {}});
    assert_eq!(saved_file(&world)["tunnels"][0]["expose"], agreed);
    restart(&world, "two");
    let state = begin().state.unwrap();
    assert!(is(&state, &public.id, &CHANGED));
    assert!(get(&state, &public.id).needs_look);
    // It has not even tried.
    assert_eq!(host(&state, HOST).connection, Connection::NotConnected);
    assert!(world.home.masters().is_empty());

    // The user allows it, now that it has a name. At the next login it has none again.
    let mut again = client(&world);
    here.says("real \"$@\"");
    let tunnel_id = public.id.clone();
    done(&mut again, allow(tunnel_id));
    let behind = || saved_file(&world)["tunnels"][0]["expose"]["behind"].clone();
    wait_until("the name is saved", || behind()["program"].is_string());
    restart(&world, "three");
    here.says("real \"$@\" | sed 's/users:.*//'");
    begin().wait_for_state(|state| is(state, &public.id, &CHANGED));
    assert!(open_ports(&world).is_empty());
    assert!(behind()["program"].is_string());

    // While no scan works, nobody can tell, so it waits.
    restart(&world, "four");
    here.says("exit 1");
    let mut client = begin();
    client.wait_for_state(is_connected);
    thread::sleep(Duration::from_secs(3));
    assert!(is(&world.state(), &public.id, &TunnelStatus::Reconnecting));
    assert!(open_ports(&world).is_empty());
    here.says("real \"$@\"");
    client.wait_for_state(|state| is(state, &public.id, &TunnelStatus::Open));
}

#[test]
fn only_the_tunnel_that_reconnects_comes_back() {
    let world = World::new();
    let (on, off) = (world.forward(program("on")), world.forward(program("off")));
    let mut client = client(&world);
    done(&mut client, change(&off.id, None, Some(false), None));
    signal(world.master(), "-KILL");
    client.wait_for_state(|state| !is_connected(state));
    let state = client.wait_for_state(|state| is(state, &on.id, &TunnelStatus::Open));
    assert!(is(&state, &off.id, &TunnelStatus::Stopped));
    assert_eq!(ask(on.local_port).as_deref(), Some("on"));
    assert_eq!(ask(off.local_port), None);
    // The next daemon knows it too.
    world.home.kill_daemon_and_parent();
    let mut client = crate::exposes::client(&world);
    let state = client.wait_for_state(is_connected);
    assert!(is(&state, &off.id, &TunnelStatus::Stopped));
    assert!(is(&state, &on.id, &TunnelStatus::Open));
    assert_as_shown(&world);
    // Until the user starts it.
    done(&mut client, start(&off.id));
    assert_eq!(ask(off.local_port).as_deref(), Some("off"));

    // With none that reconnects, the host stays away.
    done(&mut client, change(&on.id, None, Some(false), None));
    let master = world.master();
    signal(master, "-KILL");
    let dropped = |state: &State| host(state, HOST).connection == Connection::Dropped;
    let state = client.wait_for_state(dropped);
    for id in [&on.id, &off.id] {
        assert!(is(&state, id, &TunnelStatus::Stopped));
    }
    thread::sleep(Duration::from_secs(3));
    assert!(world.home.masters().is_empty());
    world.home.kill_daemon_and_parent();
    let mut client = crate::exposes::client(&world);
    client.wait_for_state(dropped);
    // One of them is started, and the other one still waits.
    done(&mut client, start(&on.id));
    assert_eq!(status(&client, &off.id), TunnelStatus::Stopped);
    // A command only wants the connection.
    signal(world.master(), "-KILL");
    client.wait_for_state(dropped);
    done(&mut client, connect());
    let state = client.wait_for_state(is_connected);
    for id in [&on.id, &off.id] {
        assert!(is(&state, id, &TunnelStatus::Stopped));
    }
    // To connect on a screen is meant for all.
    let mut screen = Raw::join_as(&world.home, ClientKind::Tui);
    done(&mut screen, connect());
    client.wait_for_state(|state| {
        is(state, &on.id, &TunnelStatus::Open) && is(state, &off.id, &TunnelStatus::Open)
    });
    drop(screen);
    // And the setting back on brings one back at once.
    signal(world.master(), "-KILL");
    client.wait_for_state(dropped);
    done(&mut client, change(&off.id, None, Some(true), None));
    let state = client.wait_for_state(|state| is(state, &off.id, &TunnelStatus::Open));
    assert!(is(&state, &on.id, &TunnelStatus::Stopped));
    // The last one that waited is gone, and so is the reason.
    stop(&mut client, &off.id);
    stop(&mut client, &on.id);
    assert_as_shown(&world);
}

#[test]
fn whoever_ends_a_saved_tunnel_it_stays_in_the_list_and_closed() {
    let world = World::new();
    let saved = world.forward(program("a"));
    let mut client = client(&world);
    let exposed = open(&mut client, program("b"), OpenTo::ServerOnly);
    let unsaved = world.forward(program("c"));
    save(&mut client, &saved.id);
    save(&mut client, &exposed.id);
    let disconnect = Action::Disconnect {
        host_id: HOST.into(),
    };
    for (number, end) in [disconnect, Action::StopAll].into_iter().enumerate() {
        done(&mut client, end);
        let state = client.state.as_ref().unwrap();
        assert!(!is_shown(state, &unsaved.id));
        for id in [&saved.id, &exposed.id] {
            assert!(is(state, id, &TunnelStatus::NotRunning), "{number}");
            assert!(!get(state, id).needs_look);
        }
        assert_eq!(who(get(state, &exposed.id)), WhoCanConnect::Nobody);
        assert_eq!(host(state, HOST).connection, Connection::NotConnected);
        world.home.kill_daemon_and_parent();
        client = crate::exposes::client(&world);
        let state = client.state.as_ref().unwrap();
        assert_eq!(state.tunnels.len(), 2);
        assert!(is(state, &saved.id, &TunnelStatus::NotRunning));
        assert!(world.home.masters().is_empty());
        for id in [&saved.id, &exposed.id] {
            done(&mut client, start(id));
            assert_eq!(status(&client, id), TunnelStatus::Open);
        }
        assert_as_shown(&world);
    }

    // Not saved any more: an open one goes on, and one that does not run leaves the list.
    done(&mut client, change(&saved.id, Some(false), None, None));
    let tunnel = get(client.state.as_ref().unwrap(), &saved.id).clone();
    assert_eq!((tunnel.saved, tunnel.status), (false, TunnelStatus::Open));
    stop(&mut client, &exposed.id);
    done(&mut client, change(&exposed.id, Some(false), None, None));
    assert!(!is_shown(client.state.as_ref().unwrap(), &exposed.id));
    assert_eq!(saved_file(&world)["tunnels"], json!([]));
}

#[test]
fn a_saved_tunnel_that_does_not_run_does_not_keep_the_daemon() {
    let world = World::new();
    boot(&world, "one");
    let tunnel = world.forward(program("a"));
    let mut before = client(&world);
    save_for_login(&mut before, &tunnel.id);
    done(&mut before, Action::StopAll);
    drop(before);
    world.home.kill_daemon_and_parent();
    fs::write(file(&world, "test-idle-daemon"), "1").unwrap();
    world.ok(&["status"]);
    wait_until("it has ended", || world.home.daemons().is_empty());
    // The next one opens nothing that was stopped.
    let state = world.state();
    assert!(is(&state, &tunnel.id, &TunnelStatus::NotRunning));
}

#[test]
fn only_a_saved_one_starts_at_login() {
    let world = World::new();
    let tunnel = world.forward(program("a"));
    let mut client = client(&world);
    for saved in [None, Some(false)] {
        let outcome = act(&mut client, change(&tunnel.id, saved, None, Some(true)));
        assert_eq!(failure(outcome), Error::NotPossible);
    }
    assert!(!world.home.paths().saved_file().exists());
    save_for_login(&mut client, &tunnel.id);
    done(&mut client, change(&tunnel.id, Some(false), None, None));
    save(&mut client, &tunnel.id);
    let now = get(client.state.as_ref().unwrap(), &tunnel.id).clone();
    assert!(now.saved && !now.start_at_login);
    let unknown = change(&TunnelId("x".into()), Some(true), None, None);
    assert_eq!(failure(act(&mut client, unknown)), Error::NotFound);
}

#[test]
fn two_saved_ones_can_have_the_same_port_but_not_at_once() {
    let world = World::new();
    boot(&world, "one");
    let port = world.forward(program("a"));
    let mut before = client(&world);
    save_for_login(&mut before, &port.id);
    stop(&mut before, &port.id);
    let second = Action::Forward {
        host_id: HOST.into(),
        server_port: program("b"),
        local_port: port.local_port,
    };
    let Outcome::Done { tunnel_id, .. } = act(&mut before, second) else {
        panic!("it did not open");
    };
    let second = tunnel_id.unwrap();
    save_for_login(&mut before, &second);
    let taken = |used_by: &TunnelId| PortUser::Tunnel {
        tunnel_id: used_by.clone(),
    };
    let refused = failure(act(&mut before, start(&port.id)));
    let Error::Refused {
        reason: Refusal::LocalPortTaken { used_by, .. },
        tunnel_id,
    } = refused
    else {
        panic!("{refused:?}");
    };
    assert_eq!(
        (used_by, tunnel_id),
        (taken(&second), Some(port.id.clone()))
    );

    // The list says it too, and also with a port that was picked for it.
    let is_refused = |client: &Raw, id| matches!(status(client, id), TunnelStatus::Refused { .. });
    assert!(is_refused(&before, &port.id));
    let third = world.forward(program("c"));
    let pick = |port_number| Action::ChangePort {
        tunnel_id: port.id.clone(),
        port: port_number,
    };
    assert!(!is_done(&act(&mut before, pick(third.local_port))));
    assert!(is_refused(&before, &port.id));
    let shown = get(before.state.as_ref().unwrap(), &port.id).local_port;
    assert_eq!(shown, third.local_port);
    assert_eq!(saved_file(&world)["tunnels"][0]["local_port"], shown);
    assert!(!is_done(&act(&mut before, pick(port.local_port))));

    // At login the first one of the list gets it.
    restart(&world, "two");
    let mut client = client(&world);
    let state = client.wait_for_state(|state| is(state, &port.id, &TunnelStatus::Open));
    let TunnelStatus::Refused {
        reason: Refusal::LocalPortTaken { used_by, .. },
        ..
    } = &get(&state, &second).status
    else {
        panic!("{state:?}");
    };
    assert_eq!(*used_by, taken(&port.id));
    assert_eq!(ask(port.local_port).as_deref(), Some("a"));

    // Another port helps, and is kept.
    let other = free_port();
    let change = Action::ChangePort {
        tunnel_id: second.clone(),
        port: other,
    };
    done(&mut client, change);
    assert_eq!(ask(other).as_deref(), Some("b"));
    assert_eq!(saved_file(&world)["tunnels"][1]["local_port"], other);
    let open_one = Action::ChangePort {
        tunnel_id: second,
        port: 1,
    };
    assert_eq!(failure(act(&mut client, open_one)), Error::NotPossible);
}

/// The normal pauses go on, also for a tunnel that would not come back later.
#[test]
fn without_a_network_at_login_it_is_tried_again() {
    let mut world = World::new();
    boot(&world, "one");
    let tunnel = world.forward(program("a"));
    let mut before = client(&world);
    let at_login = change(&tunnel.id, Some(true), Some(false), Some(true));
    done(&mut before, at_login);
    drop(before);
    world.rig.stop_server();
    restart(&world, "two");
    let mut client = client(&world);
    let state = client.wait_for_state(|state| {
        let connection = &host(state, HOST).connection;
        matches!(connection, Connection::Reconnecting { attempt, .. } if *attempt > 1)
    });
    assert!(is(&state, &tunnel.id, &TunnelStatus::Reconnecting));
    // The next daemon goes on with it.
    world.home.kill_daemon_and_parent();
    let mut client = crate::exposes::client(&world);
    client.wait_for_state(|state| is(state, &tunnel.id, &TunnelStatus::Reconnecting));
    world.rig.start_server_again("");
    client.wait_for_state(|state| is(state, &tunnel.id, &TunnelStatus::Open));
    // From now on its own setting counts.
    assert_eq!(journal(&world)["tunnels"][0].get("starting"), None);
    signal(world.master(), "-KILL");
    client.wait_for_state(|state| host(state, HOST).connection == Connection::Dropped);
}

#[test]
fn a_login_that_needs_somebody_ends_the_start_and_asks_nobody() {
    let mut world = World::new();
    boot(&world, "one");
    let tunnel = world.forward(program("a"));
    save_for_login(&mut client(&world), &tunnel.id);
    world.rig.stop_server();
    world
        .rig
        .start_server_again("PubkeyAuthentication no\nPasswordAuthentication yes");
    restart(&world, "two");
    world.ok(&["status"]);
    let mut screen = Raw::join_as(&world.home, ClientKind::Tui);
    screen.stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let state = screen.wait_for_state(|state| {
        !matches!(
            host(state, HOST).connection,
            Connection::Reconnecting { .. } | Connection::Connecting
        )
    });
    assert_eq!(host(&state, HOST).connection, Connection::NeedsLogin);
    assert!(is(&state, &tunnel.id, &TunnelStatus::Stopped));
    thread::sleep(Duration::from_secs(3));
    assert!(world.home.masters().is_empty());
}

/// The daemon ends after the file is there, and before it has answered.
#[test]
fn a_crash_right_after_saving_keeps_what_was_saved() {
    let world = World::new();
    let tunnel = world.forward(program("a"));
    let mut before = client(&world);
    let hook = file(&world, "test-end-after-saving");
    fs::write(&hook, "").unwrap();
    before.start("save", change(&tunnel.id, Some(true), None, None));
    wait_until("it is saved", || world.home.paths().saved_file().exists());
    fs::remove_file(&hook).unwrap();
    let state = client(&world)
        .wait_for_state(|state| is_connected(state) && is(state, &tunnel.id, &TunnelStatus::Open));
    assert!(get(&state, &tunnel.id).saved);
    assert_eq!(state.tunnels.len(), 1);
    assert_as_shown(&world);
}

/// Neither says "saved" when it is not.
#[test]
fn what_cannot_be_written_is_not_done() {
    let world = World::new();
    let tunnel = world.forward(program("a"));
    let mut client = client(&world);
    let paths = world.home.paths();
    for file in [paths.saved_file(), paths.settings_file()] {
        fs::create_dir(&file).unwrap();
    }
    let saved = act(&mut client, change(&tunnel.id, Some(true), None, None));
    assert_eq!(failure(saved), Error::CannotSave);
    let settings = Action::ChangeSettings {
        scan_every_seconds: Some(30),
        auto_reconnect: None,
    };
    assert_eq!(failure(act(&mut client, settings)), Error::CannotSave);
    let state = world.state();
    assert!(!get(&state, &tunnel.id).saved);
    assert_eq!(state.settings.scan_every_seconds, 10);
    let output = world.home.fwd(&["save", &tunnel.id.0]).output().unwrap();
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("could not be saved"), "{text}");
}

#[test]
fn a_damaged_list_is_kept_and_the_state_says_so() {
    let world = World::new();
    let tunnel = world.forward(program("a"));
    world.home.kill_daemon_and_parent();
    let paths = world.home.paths();
    fs::write(paths.saved_file(), "{ half").unwrap();
    fs::write(paths.settings_file(), r#"{"version":1,"scan_every"#).unwrap();
    let mut client = client(&world);
    // What was open goes on. Only what was saved is not known.
    let state = client.wait_for_state(|state| is(state, &tunnel.id, &TunnelStatus::Open));
    assert_eq!(state.saved_file_problem, Some(FileProblem::Damaged));
    assert_eq!(state.settings_file_problem, Some(FileProblem::Damaged));
    assert_eq!(state.warnings, []);
    assert_eq!(state.settings.scan_every_seconds, 10);
    let text = world.ok(&["saved"]);
    assert!(text.contains("could not be read"), "{text}");
    assert_eq!(fs::read_to_string(paths.saved_file()).unwrap(), "{ half");

    save(&mut client, &tunnel.id);
    let copies = fs::read_dir(&paths.state_dir).unwrap();
    let copies = copies.map(|file| file.unwrap().path());
    let mut copies = copies.filter(|path| path.to_string_lossy().contains("saved.damaged-"));
    assert_eq!(
        fs::read_to_string(copies.next().unwrap()).unwrap(),
        "{ half"
    );
    assert_eq!(copies.next(), None);
    // Each problem ends with its own file.
    let state = client.state.as_ref().unwrap();
    assert_eq!(state.saved_file_problem, None);
    assert_eq!(state.settings_file_problem, Some(FileProblem::Damaged));
    let settings = Action::ChangeSettings {
        scan_every_seconds: Some(30),
        auto_reconnect: None,
    };
    done(&mut client, settings);
    let state = client.state.as_ref().unwrap();
    assert_eq!(state.settings_file_problem, None);
    world.home.kill_daemon_and_parent();
    let state = world.state();
    assert_eq!(state.saved_file_problem, None);
    assert!(get(&state, &tunnel.id).saved);
}

#[test]
fn a_newer_list_is_never_written_and_closes_what_was_open() {
    let world = World::new();
    let tunnel = world.forward(program("a"));
    let master = world.master();
    world.home.kill_daemon_and_parent();
    let paths = world.home.paths();
    let newer = r#"{"version":2,"tunnels":"others"}"#;
    fs::write(paths.saved_file(), newer).unwrap();
    fs::write(paths.settings_file(), newer).unwrap();
    let state = world.state();
    assert_eq!(state.warnings, [Warning::SavedTunnelsNeedNewerBuild]);
    assert_eq!(state.saved_file_problem, None);
    let settings = state.settings_file_problem;
    assert_eq!(settings, Some(FileProblem::NeedsNewerBuild));
    assert_eq!(state.tunnels, []);
    assert!(!world.home.masters().contains(&master));
    assert_eq!(ask(tunnel.local_port), None);
    let new = world.forward(program("b"));
    let mut client = client(&world);
    let outcome = act(&mut client, change(&new.id, Some(true), None, None));
    assert_eq!(failure(outcome), Error::CannotSave);
    let settings = Action::ChangeSettings {
        scan_every_seconds: Some(30),
        auto_reconnect: None,
    };
    assert_eq!(failure(act(&mut client, settings)), Error::CannotSave);
    for file in [paths.saved_file(), paths.settings_file()] {
        assert_eq!(fs::read_to_string(file).unwrap(), newer);
    }
    let shown: Value = serde_json::from_str(&world.ok(&["saved", "--json"])).unwrap();
    let expected = json!({"tunnels": [], "problem": "needs_newer_build"});
    assert_eq!(shown, expected);
}

#[test]
fn a_saved_tunnel_never_connects_to_a_host_that_has_left_the_config() {
    let world = World::new();
    boot(&world, "one");
    let tunnel = world.forward(program("a"));
    save_for_login(&mut client(&world), &tunnel.id);
    restart(&world, "two");
    // Every connection would leave a mark, whatever address it goes to.
    let mark = world.rig.dir.join("connected");
    let config = format!(
        "Host other\n HostName 127.0.0.1\n Port 1\nMatch all\n ProxyCommand touch {}\n",
        mark.display()
    );
    write_ssh_config(world.home.paths().ssh_config.as_ref().unwrap(), &config);
    let mut client = client(&world);
    let failed = |state: &State| {
        let connection = &host(state, HOST).connection;
        matches!(connection, Connection::Failed { reason, .. }
            if *reason == ConnectFailure::NameNotFound)
    };
    let state = client.wait_for_state(failed);
    let left = get(&state, &tunnel.id);
    assert!(left.saved);
    assert_eq!(left.status, TunnelStatus::Stopped);
    stop(&mut client, &tunnel.id);
    let outcome = act(&mut client, start(&tunnel.id));
    let expected = Error::NotConnected {
        reason: ConnectFailure::NameNotFound,
    };
    assert_eq!(failure(outcome), expected);
    assert!(is_shown(client.state.as_ref().unwrap(), &tunnel.id));
    assert!(world.home.masters().is_empty());
    assert!(!mark.exists());

    // It is back as soon as the host is.
    let config = world.rig.client_config();
    write_ssh_config(world.home.paths().ssh_config.as_ref().unwrap(), &config);
    done(&mut client, start(&tunnel.id));
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("a"));
}

#[test]
fn a_host_that_is_removed_takes_its_saved_tunnels_along() {
    let home = StateDir::with_config("Host one\n  HostName 127.0.0.1\n  Port 1\n");
    let paths = home.paths();
    let begin = || {
        let started = home.fwd(&["status"]).output().unwrap();
        assert!(started.status.success());
        Raw::join(&home)
    };
    let add = Action::AddHost {
        name: "added".into(),
        address: "127.0.0.1".into(),
        port: 1,
        user: "somebody".into(),
        key_file: None,
        jump_host: None,
    };
    done(&mut begin(), add);
    home.kill_daemon_and_parent();
    let entry = |id: &str, host: &str| {
        json!({"id": id, "host_id": host, "local_port": 3000, "server_port": 3000,
            "auto_reconnect": true, "start_at_login": false})
    };
    let list = json!({"version": 1, "tunnels": [entry("a", "one"), entry("b", "added")]});
    fs::write(paths.saved_file(), list.to_string()).unwrap();
    let mut client = begin();
    let state = client.state.as_ref().unwrap();
    let ids: Vec<_> = state.tunnels.iter().map(|it| it.id.0.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    let host_id = "added".into();
    done(&mut client, Action::RemoveHost { host_id });
    let state = client.state.as_ref().unwrap();
    assert_eq!(state.tunnels.len(), 1);
    assert_eq!(state.tunnels[0].id.0, "a");
    let text = fs::read(paths.saved_file()).unwrap();
    let list: Value = serde_json::from_slice(&text).unwrap();
    assert_eq!(list["tunnels"], json!([entry("a", "one")]));
}

#[test]
fn settings_count_at_once_and_after_a_restart() {
    let world = World::new();
    let mut client = client(&world);
    let change = |seconds, auto_reconnect| Action::ChangeSettings {
        scan_every_seconds: seconds,
        auto_reconnect,
    };
    for seconds in [0, 4, 3601, u32::MAX] {
        let outcome = act(&mut client, change(Some(seconds), None));
        let expected = Error::InvalidValue {
            field: Field::ScanEverySeconds,
            problem: ValueProblem::NotAllowed,
        };
        assert_eq!(failure(outcome), expected, "{seconds}");
    }
    assert!(!world.home.paths().settings_file().exists());

    // So rarely that no scan comes for the rest of this test, and then often.
    let mut screen = Raw::join_as(&world.home, ClientKind::Tui);
    screen.stream.set_read_timeout(Some(PATIENCE)).unwrap();
    done(&mut screen, connect());
    let show = Action::ShowHost {
        host_id: Some(HOST.into()),
        shows_list: None,
    };
    done(&mut screen, show);
    done(&mut client, change(Some(3600), None));
    let scanned = |state: &State| match host(state, HOST).scan {
        Scan::Done { scanned_at, .. } => scanned_at,
        _ => 0,
    };
    let first = scanned(&screen.wait_for_state(|state| scanned(state) > 0));
    thread::sleep(Duration::from_secs(12));
    let last = scanned(&world.state());
    assert!(last <= first + 1, "{first} {last}");
    done(&mut client, change(Some(5), Some(false)));
    // It is long due.
    wait_until("a new scan", || scanned(&world.state()) > last);
    let next = scanned(&world.state());
    screen.wait_for_state(|state| scanned(state) > next);

    let tunnel = world.forward(program("a"));
    assert!(!tunnel.auto_reconnect);
    world.home.kill_daemon_and_parent();
    let state = world.state();
    let expected = Settings {
        scan_every_seconds: 5,
        auto_reconnect: false,
    };
    assert_eq!(state.settings, expected);
}

#[test]
fn the_commands_save_start_and_forget() {
    let world = World::new();
    let tunnel = world.forward(program("a"));
    let port = tunnel.local_port.to_string();
    assert_eq!(world.ok(&["saved"]), "no saved tunnels\n");
    let saved: Tunnel = serde_json::from_str(&world.ok(&["save", &port, "--json"])).unwrap();
    assert!(saved.saved && saved.id == tunnel.id);
    assert_eq!(world.ok(&["stop", &port]), "stopped\n");
    let text = world.ok(&["saved"]);
    assert!(text.starts_with(&tunnel.id.0), "{text}");
    assert!(text.contains("not running"), "{text}");
    let text = world.ok(&["start", &port]);
    assert!(text.contains("open"), "{text}");
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("a"));
    let text = world.ok(&["forget", &port]);
    assert!(text.starts_with("not saved any more"), "{text}");
    let output = world.home.fwd(&["forget", &port]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    world.ok(&["save", &port]);
    world.ok(&["stop", &port]);
    assert_eq!(world.ok(&["forget", &port]), "removed\n");
    let shown = world.ok(&["saved", "--json"]);
    assert_eq!(shown, "{\"tunnels\":[]}\n");

    let settings = |args: &[&str]| -> Value {
        let args = [&["settings", "--json"], args].concat();
        serde_json::from_str(&world.ok(&args)).unwrap()
    };
    let expected = json!({"scan_every_seconds": 10, "auto_reconnect": true});
    assert_eq!(settings(&[]), expected);
    assert_eq!(settings(&["scan-every", "60"])["scan_every_seconds"], 60);
    let expected = json!({"scan_every_seconds": 60, "auto_reconnect": false});
    assert_eq!(settings(&["auto-reconnect", "off"]), expected);
    let output = world.home.fwd(&["settings", "scan-every", "4"]).output();
    let output = output.unwrap();
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("5 to 3600 seconds"), "{text}");
    for wrong in [
        &["scan-every"][..],
        &["scan-every", "x"],
        &["auto-reconnect", "yes"],
    ] {
        let args = [&["settings"], wrong].concat();
        let output = world.home.fwd(&args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{wrong:?}");
    }
}

/// A port of the server that is in use at login is tried again, as after a drop.
#[test]
fn a_server_port_of_somebody_else_is_waited_for_at_login() {
    let world = World::new();
    boot(&world, "one");
    let mut before = client(&world);
    let exposed = open(&mut before, program("a"), OpenTo::ServerOnly);
    save_for_login(&mut before, &exposed.id);
    restart(&world, "two");
    wait_until("the port is free", || {
        std::net::TcpListener::bind(("127.0.0.1", exposed.server_port)).is_ok()
    });
    let other = std::net::TcpListener::bind(("127.0.0.1", exposed.server_port)).unwrap();
    let mut client = client(&world);
    client.wait_for_state(|state| {
        is_connected(state) && is(state, &exposed.id, &TunnelStatus::Reconnecting)
    });
    drop(other);
    client.wait_for_state(|state| is(state, &exposed.id, &TunnelStatus::Open));
    let twice = expose(program("b"), exposed.server_port, OpenTo::ServerOnly);
    assert!(!is_done(&act(&mut client, twice)));
}

/// A daemon whose own `ss` does what the tool says.
fn begin_with(world: &World, tool: &Tool) -> Raw {
    let path = format!("{}:/usr/bin:/bin", tool.folder.join("bin").display());
    let started = world.home.fwd(&["status"]).env("PATH", path).output();
    assert!(started.unwrap().status.success());
    client(world)
}

/// Saving it is no yes to the program that has the port now.
#[test]
fn a_tunnel_saved_after_another_program_came_does_not_open_for_that_one() {
    for has_name in [true, false] {
        let world = world(PUBLIC);
        boot(&world, "one");
        let here = Tool::new(world.home.dir.join("tool"));
        if !has_name {
            here.says("real \"$@\" | sed 's/users:.*//'");
        }
        let mut before = begin_with(&world, &here);
        let port = server_port();
        let first = Program::start(&world, "first", port);
        let tunnel = open(&mut before, port, OpenTo::Anyone);
        drop(first);
        here.says("real \"$@\"");
        let _second = Program::start(&world, "second", port);
        look(&mut before, &tunnel.id);
        let state = before.wait_for_state(|state| is(state, &tunnel.id, &CHANGED));
        assert_eq!(get(&state, &tunnel.id).program, named("second"));
        save_for_login(&mut before, &tunnel.id);
        let agreed = match has_name {
            true => json!({"program": "first"}),
            false => json!({}),
        };
        let behind = || saved_file(&world)["tunnels"][0]["expose"]["behind"].clone();
        assert_eq!(behind(), agreed);
        // Keep Closed.
        stop(&mut before, &tunnel.id);
        assert_eq!(behind(), agreed);

        restart(&world, "two");
        let mut client = begin_with(&world, &here);
        client.wait_for_state(|state| is(state, &tunnel.id, &CHANGED));
        assert!(open_ports(&world).is_empty(), "{has_name}");
    }
}

#[test]
fn a_public_port_that_never_had_a_program_stays_closed_at_login() {
    let world = world(PUBLIC);
    boot(&world, "one");
    let port = server_port();
    let mut before = client(&world);
    let tunnel = open(&mut before, port, OpenTo::Anyone);
    save_for_login(&mut before, &tunnel.id);
    let nobody = json!({"open_to": "anyone"});
    let agreed = || saved_file(&world)["tunnels"][0]["expose"].clone();
    assert_eq!(agreed(), nobody);
    restart(&world, "two");
    let whoever = Program::start(&world, "whoever", port);
    let mut client = client(&world);
    let state = client.state.as_ref().unwrap();
    assert!(is(state, &tunnel.id, &CHANGED));
    assert_eq!(host(state, HOST).connection, Connection::NotConnected);
    assert!(world.home.masters().is_empty());
    drop(whoever);

    // A setting of one that does not run says nothing about its program.
    stop(&mut client, &tunnel.id);
    for reconnects in [false, true] {
        let setting = change(&tunnel.id, None, Some(reconnects), None);
        done(&mut client, setting);
        assert_eq!(agreed(), nobody);
    }
    // So the first one still counts for the user who starts it, and from then on at login.
    done(&mut client, start(&tunnel.id));
    let first = Program::start(&world, "first", port);
    look(&mut client, &tunnel.id);
    assert_eq!(status(&client, &tunnel.id), TunnelStatus::Open);
    wait_until("its name is saved", || {
        agreed()["behind"] == json!({"program": "first"})
    });
    drop(first);
    restart(&world, "three");
    let mut client = crate::exposes::client(&world);
    client.wait_for_state(|state| is(state, &tunnel.id, &TunnelStatus::Open));
}

/// The scan time of the lists is not the one for what is behind a public port.
#[test]
fn a_long_scan_time_does_not_leave_a_public_port_to_another_program() {
    let world = world(PUBLIC);
    let port = server_port();
    let first = Program::start(&world, "first", port);
    let mut client = client(&world);
    let settings = Action::ChangeSettings {
        scan_every_seconds: Some(3600),
        auto_reconnect: None,
    };
    done(&mut client, settings);
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    client.wait_for_state(|state| get(state, &tunnel.id).program == named("first"));
    // The scans that belong to the opening are over.
    thread::sleep(Duration::from_secs(5));
    drop(first);
    let _second = Program::start(&world, "second", port);
    let came = Instant::now();
    client.wait_for_state(|state| is(state, &tunnel.id, &CHANGED));
    assert!(came.elapsed() < Duration::from_secs(15));
    assert!(open_ports(&world).is_empty());
}

/// The daemon ends before the tunnel is open on its new port.
#[test]
fn a_crash_does_not_bring_the_old_port_back() {
    for (is_saved, ends_at_once) in [(true, true), (true, false), (false, false)] {
        let mut world = World::new();
        let tunnel = world.forward(program("a"));
        let mut before = client(&world);
        let settings = change(&tunnel.id, Some(is_saved), Some(false), None);
        done(&mut before, settings);
        world.rig.stop_server();
        before.wait_for_state(|state| is(state, &tunnel.id, &TunnelStatus::Stopped));
        // It takes the connection and never says a word.
        let silent = std::net::TcpListener::bind(("127.0.0.1", world.rig.port)).unwrap();
        let hook = file(&world, "test-end-after-saving");
        if ends_at_once {
            fs::write(&hook, "").unwrap();
        }
        let port = free_port();
        let pick = Action::ChangePort {
            tunnel_id: tunnel.id.clone(),
            port,
        };
        before.start("pick", pick);
        if ends_at_once {
            wait_until("it is saved", || {
                saved_file(&world)["tunnels"][0]["local_port"] == port
            });
            fs::remove_file(&hook).unwrap();
        } else {
            wait_until("it is in the journal", || {
                journal(&world)["tunnels"][0]["local_port"] == port
            });
            world.home.kill_daemon_and_parent();
        }
        drop(silent);
        world.rig.start_server_again("");
        let mut client = client(&world);
        let state = client.state.as_ref().unwrap();
        assert_eq!(get(state, &tunnel.id).local_port, port);
        done(&mut client, start(&tunnel.id));
        assert_eq!(ask(port).as_deref(), Some("a"));
        assert_eq!(ask(tunnel.local_port), None);
        assert_as_shown(&world);
    }
}

#[test]
fn a_scan_opens_no_tunnel_that_waits_for_the_user() {
    let world = World::new();
    let (on, off) = (world.forward(program("on")), world.forward(program("off")));
    let mut client = client(&world);
    done(&mut client, change(&off.id, None, Some(false), None));
    signal(world.master(), "-KILL");
    client.wait_for_state(|state| {
        is(state, &off.id, &TunnelStatus::Stopped) && is(state, &on.id, &TunnelStatus::Open)
    });
    let text = world.ok(&["scan", HOST]);
    assert!(text.contains("PORT"), "{text}");
    thread::sleep(Duration::from_secs(2));
    assert!(is(&world.state(), &off.id, &TunnelStatus::Stopped));
    assert_eq!(ask(off.local_port), None);
}
