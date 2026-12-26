//! A port that is open to anyone is for the one program that the user has agreed to, whatever
//! else happens on this machine or with the connection.

use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::{Action, OpenTo, ShownProgram};
use app::proto::reply::{Error, cannot_look};
use app::proto::state::*;
use app::proto::{ClientKind, Outcome};

use crate::client::{Raw, is_done};
use crate::exposes::{PATIENCE, PUBLIC, Program, Tool, client, open, server_port, world};
use crate::rig::HOST;
use crate::tunnels::{World, ask, host};

/// The scans of this machine are what the tool says.
fn with_local_tool() -> (World, Tool, Raw) {
    let world = world(PUBLIC);
    let here = Tool::new(world.home.dir.join("tool"));
    let path = format!("{}:/usr/bin:/bin", here.folder.join("bin").display());
    let started = world.home.fwd(&["status"]).env("PATH", path).output();
    assert!(started.unwrap().status.success());
    let client = Raw::join(&world.home);
    client.stream.set_read_timeout(Some(PATIENCE)).unwrap();
    (world, here, client)
}

const NO_SCAN: &str = "exit 1";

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

/// The user has seen the first one and says yes. Right before the port opens the scan fails.
#[test]
fn a_yes_for_a_program_that_no_scan_can_see_opens_nothing() {
    let (world, here, mut client) = with_local_tool();
    let port = server_port();
    let first = Program::start(&world, "first", port);
    assert!(is_done(&client.act("look", Action::Scan { host_id: None })));
    here.says(NO_SCAN);
    drop(first);
    let _second = Program::start(&world, "second", port);
    let server = server_port();
    let yes = || Action::Expose {
        host_id: HOST.into(),
        local_port: port,
        server_port: server,
        open_to: OpenTo::Anyone,
        program: Some(ShownProgram {
            name: Some("first".into()),
        }),
    };
    let blind = Outcome::Failed {
        error: Error::Refused {
            reason: Refusal::Other,
            tunnel_id: None,
        },
        ssh_text: cannot_look(port),
    };
    assert_eq!(client.act("yes", yes()), blind);
    assert_eq!(world.state().tunnels, []);
    assert_eq!(ask(server), None);
    // One scan that fails is not enough for that.
    let failed_once = world.home.dir.join("failed-once");
    here.says(&format!(
        "[ -e {0} ] || {{ touch {0}; exit 1; }}\nreal \"$@\"",
        failed_once.display()
    ));
    let changed = Outcome::Failed {
        error: Error::Closed {
            reason: ClosedReason::ProgramChanged,
            tunnel_id: None,
        },
        ssh_text: Default::default(),
    };
    assert_eq!(client.act("again", yes()), changed);
    assert_eq!(ask(server), None);
}
