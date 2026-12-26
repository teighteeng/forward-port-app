//! A port that is open to anyone is for the one program that the user has agreed to, whatever
//! else happens on this machine or with the connection.

use std::thread;
use std::time::{Duration, Instant};

use app::proto::ClientKind;
use app::proto::action::{Action, OpenTo};
use app::proto::state::*;

use crate::client::{Raw, is_done};
use crate::exposes::{PATIENCE, PUBLIC, Program, client, open, server_port, world};
use crate::rig::HOST;
use crate::tunnels::{ask, host};

/// It needs a connection, and one that comes from it is not the user who starts what has waited.
#[test]
fn a_scan_command_does_not_open_the_ports_that_wait_for_the_user() {
    let mut world = world(PUBLIC);
    let mut client = client(&world);
    let port = server_port();
    let _first = Program::start(&world, "first", port);
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    let off = Action::ChangeTunnel {
        tunnel_id: tunnel.id.clone(),
        saved: None,
        auto_reconnect: Some(false),
        start_at_login: None,
    };
    assert!(is_done(&client.act("off", off)));
    world.rig.stop_server();
    client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Stopped);
    world.rig.start_server_again(PUBLIC);
    world.ok(&["scan", HOST]);
    let state = world.state();
    let connection = &host(&state, HOST).connection;
    assert!(matches!(connection, Connection::Connected { .. }));
    assert_eq!(state.tunnels[0].status, TunnelStatus::Stopped);
    thread::sleep(Duration::from_secs(3));
    assert_eq!(world.state().tunnels[0].status, TunnelStatus::Stopped);
    assert_eq!(ask(tunnel.server_port), None);
    // A screen says what it opens.
    let mut screen = Raw::join_as(&world.home, ClientKind::Tui);
    screen.stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let connect = Action::Connect {
        host_id: HOST.into(),
    };
    assert!(is_done(&screen.act("connect", connect)));
    let deadline = Instant::now() + PATIENCE;
    while ask(tunnel.server_port).as_deref() != Some("first") {
        assert!(Instant::now() < deadline, "{:?}", world.state().tunnels);
        thread::sleep(Duration::from_millis(100));
    }
}
