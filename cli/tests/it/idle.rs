//! What ends by itself when nobody needs it. The daemon reads shorter limits from files, which only
//! a debug build does.

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::Action;
use app::proto::state::*;
use app::proto::{ClientKind, HostId, State};

use crate::client::{Raw, is_done, signal, wait_until};
use crate::crash::is_connected;
use crate::exposes::PATIENCE;
use crate::rig::HOST;
use crate::tunnels::{World, ask, host, program};

const LIMIT: Duration = Duration::from_secs(4);

fn world(names: &[&str]) -> World {
    let world = World::new();
    world.home.paths().make_state_dir().unwrap();
    for name in names {
        let file = world.home.paths().state_dir.join(format!("test-{name}"));
        fs::write(file, LIMIT.as_secs().to_string()).unwrap();
    }
    world
}

fn screen(world: &World) -> Raw {
    world.ok(&["status"]);
    let client = Raw::join_as(&world.home, ClientKind::Tui);
    client.stream.set_read_timeout(Some(PATIENCE)).unwrap();
    client
}

fn connect(client: &mut Raw) {
    let host_id = HOST.into();
    assert!(is_done(&client.act("connect", Action::Connect { host_id })));
}

fn show(client: &mut Raw, host_id: Option<HostId>) {
    let show = Action::ShowHost {
        host_id,
        shows_list: None,
    };
    assert!(is_done(&client.act("show", show)));
}

fn is_gone(state: &State) -> bool {
    host(state, HOST).connection == Connection::NotConnected
}

#[test]
fn a_connection_without_a_tunnel_ends_when_nobody_shows_its_host() {
    let world = world(&["idle-host"]);
    let mut client = screen(&world);
    show(&mut client, Some(HOST.into()));
    connect(&mut client);
    let master = world.master();
    thread::sleep(LIMIT + Duration::from_secs(3));
    assert!(is_connected(&world.state()));
    // From now on.
    let left = Instant::now();
    show(&mut client, None);
    client.wait_for_state(is_gone);
    let took = left.elapsed();
    assert!(
        took > LIMIT - Duration::from_secs(2) && took < LIMIT * 2,
        "{took:?}"
    );
    wait_until("its ssh has ended", || {
        !world.home.masters().contains(&master)
    });

    // With a tunnel it stays, and the time starts with the end of that.
    let tunnel = world.forward(program("hello"));
    thread::sleep(LIMIT + Duration::from_secs(3));
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
    let tunnel_id = tunnel.id.clone();
    assert!(is_done(&client.act("stop", Action::Stop { tunnel_id })));
    let stopped = Instant::now();
    client.wait_for_state(is_gone);
    assert!(stopped.elapsed() > LIMIT - Duration::from_secs(2));
}

#[test]
fn an_adopted_connection_has_the_whole_time_again() {
    let world = world(&["idle-host"]);
    let mut client = screen(&world);
    connect(&mut client);
    let master = world.master();
    thread::sleep(Duration::from_secs(2));
    signal(world.home.daemons()[0], "-KILL");
    drop(client);
    let mut client = screen(&world);
    let adopted = Instant::now();
    client.wait_for_state(is_connected);
    assert_eq!(world.master(), master);
    client.wait_for_state(is_gone);
    assert!(adopted.elapsed() > LIMIT - Duration::from_secs(1));
}

#[test]
fn the_daemon_ends_when_there_is_nothing_to_do() {
    let world = world(&["idle-host", "idle-daemon"]);
    let mut client = screen(&world);
    connect(&mut client);
    let daemon = world.home.daemons();
    drop(client);
    // First the connection, then the daemon.
    let left = Instant::now();
    while !world.home.daemons().is_empty() {
        assert!(left.elapsed() < LIMIT * 5);
        thread::sleep(Duration::from_millis(100));
    }
    assert!(left.elapsed() > LIMIT * 2 - Duration::from_secs(2));
    wait_until("the parent too", || world.home.parents().is_empty());
    assert!(world.home.masters().is_empty());
    let screen = screen(&world);
    assert_ne!(world.home.daemons(), daemon);
    drop(screen);
}

/// Nobody has stopped it, so the daemon must not forget it.
#[test]
fn a_tunnel_that_waits_for_a_login_or_a_server_keeps_the_daemon() {
    let mut waiting = world(&["idle-host", "idle-daemon"]);
    let mut needing = world(&["idle-host", "idle-daemon"]);
    for world in [&waiting, &needing] {
        world.forward(program("hello"));
    }
    waiting.rig.stop_server();
    needing.rig.stop_server();
    needing.rig.start_server_again("PubkeyAuthentication no");
    let mut client = screen(&needing);
    client.wait_for_state(|state| host(state, HOST).connection == Connection::NeedsLogin);
    drop(client);
    let before = (waiting.home.daemons(), needing.home.daemons());
    thread::sleep(LIMIT * 2);
    assert_eq!((waiting.home.daemons(), needing.home.daemons()), before);
    assert_eq!(needing.state().tunnels.len(), 1);
    assert_eq!(needing.state().tunnels[0].status, TunnelStatus::Stopped);
    let reconnects = |state: &State| {
        matches!(
            host(state, HOST).connection,
            Connection::Reconnecting { .. }
        )
    };
    assert!(reconnects(&waiting.state()));
}
