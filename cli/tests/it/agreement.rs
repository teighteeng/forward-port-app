//! A port that is open to anyone is for the one program that the user has agreed to, whatever
//! else happens on this machine or with the connection.

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::{Action, OpenTo, ShownProgram};
use app::proto::reply::{Error, cannot_look};
use app::proto::state::*;
use app::proto::{ClientKind, Outcome, State};

use crate::client::{Raw, is_done, signal};
use crate::exposes::{
    PATIENCE, PUBLIC, Program, Tool, client, failure, look, open, server_port, world,
};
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
const A_SCAN: &str = "real \"$@\"";

fn wait_until_answers(world: &World, port: u16, program: &str) {
    let deadline = Instant::now() + PATIENCE;
    while ask(port).as_deref() != Some(program) {
        assert!(Instant::now() < deadline, "{:?}", world.state().tunnels);
        thread::sleep(Duration::from_millis(100));
    }
}

/// While the connection is away, nothing had the port for a moment. What has it now can be another
/// program, and without a name nobody could tell.
#[test]
fn a_program_without_a_name_that_was_gone_during_a_drop_is_another_one() {
    let (mut world, here, mut client) = with_local_tool();
    here.says("real \"$@\" | sed 's/users:.*//'");
    let port = server_port();
    let first = Program::start(&world, "first", port);
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    assert_eq!(tunnel.program, None);
    world.rig.stop_server();
    client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Reconnecting);
    drop(first);
    assert!(is_done(&client.act("a", Action::Scan { host_id: None })));
    let _second = Program::start(&world, "second", port);
    assert!(is_done(&client.act("b", Action::Scan { host_id: None })));
    world.rig.start_server_again(PUBLIC);
    let started = Instant::now();
    let reason = ClosedReason::ProgramChanged;
    while world.state().tunnels[0].status
        != (TunnelStatus::Closed {
            reason: reason.clone(),
        })
    {
        assert_eq!(ask(tunnel.server_port), None);
        assert!(started.elapsed() < PATIENCE, "{:?}", world.state().tunnels);
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(ask(tunnel.server_port), None);
}

/// Else nothing would be scanned any more, and nobody would see another program.
#[test]
fn a_scan_that_panics_is_not_the_last_one() {
    let world = world(PUBLIC);
    let mut client = client(&world);
    let port = server_port();
    let first = Program::start(&world, "first", port);
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    let hook = world.home.paths().state_dir.join("test-scan-panics");
    fs::write(&hook, "1").unwrap();
    for (id, host_id) in [("a", None), ("b", Some(HOST.into()))] {
        assert!(is_done(&client.act(id, Action::Scan { host_id })));
    }
    let is_failed = |scan: &Scan| matches!(scan, Scan::Failed { .. });
    client
        .wait_for_state(|state| is_failed(&state.local_scan) && is_failed(&host(state, HOST).scan));
    fs::remove_file(hook).unwrap();
    for (id, host_id) in [("c", None), ("d", Some(HOST.into()))] {
        assert!(is_done(&client.act(id, Action::Scan { host_id })));
    }
    let is_done = |scan: &Scan| matches!(scan, Scan::Done { .. });
    client.wait_for_state(|state| is_done(&state.local_scan) && is_done(&host(state, HOST).scan));
    drop(first);
    let _second = Program::start(&world, "second", port);
    client.wait_for_state(|state| matches!(state.tunnels[0].status, TunnelStatus::Closed { .. }));
    assert_eq!(ask(tunnel.server_port), None);
}

/// There is no question on the command line, so it names the program and agrees to no other one.
#[test]
fn a_command_opens_a_port_to_anyone_for_the_program_that_it_names() {
    let (world, here, mut client) = with_local_tool();
    let (port, server) = (server_port(), server_port());
    let run = |words: &[&str]| {
        let args = [words, &["--anyone", "--yes", "--json"]].concat();
        let output = world.home.fwd(&args).output().unwrap();
        let text = String::from_utf8(output.stderr).unwrap();
        let outcome = serde_json::from_slice(&output.stdout);
        (output.status.success(), text, outcome.map(failure).ok())
    };
    let (local, remote) = (port.to_string(), server.to_string());
    let expose = ["expose", HOST, &local, &remote];
    let named_first = |name: &str| {
        format!(
            "fwd: opening port {server} on rig to anyone who can reach it, for {name} on port \
             {port} of this machine\n"
        )
    };

    let settings = Action::ChangeSettings {
        scan_every_seconds: Some(3600),
        auto_reconnect: None,
    };
    assert!(is_done(&client.act("t", settings)));

    let nobody = "the first program that comes there, because none is there now,";
    let (is_ok, text, _) = run(&expose);
    assert!(is_ok, "{text}");
    assert_eq!(text, named_first(nobody));
    world.ok(&["stop", &local]);

    let first = Program::start(&world, "first", port);
    here.says(NO_SCAN);
    let (is_ok, text, error) = run(&expose);
    assert!(
        !is_ok && matches!(error, Some(Error::Refused { .. })),
        "{text}"
    );
    assert!(
        text.contains("could not be scanned") && text.contains("open fwd"),
        "{text}"
    );
    assert_eq!(world.state().tunnels, []);

    here.says(A_SCAN);
    let (is_ok, text, _) = run(&expose);
    assert!(is_ok, "{text}");
    assert_eq!(text, named_first("first"));
    wait_until_answers(&world, server, "first");

    drop(first);
    let second = Program::start(&world, "second", port);
    assert!(is_done(&client.act("s", Action::Scan { host_id: None })));
    let is_closed = |state: &State| matches!(state.tunnels[0].status, TunnelStatus::Closed { .. });
    let id = client.wait_for_state(is_closed).tunnels[0].id.0.clone();
    // Yet another one, while the tunnel still shows the second: that one is meant.
    drop(second);
    let third = Program::start(&world, "third", port);
    let (is_ok, text, _) = run(&["start", &id]);
    assert!(!is_ok && text.starts_with(&named_first("second")), "{text}");
    assert_eq!(ask(server), None);
    let (is_ok, text, _) = run(&["start", &id]);
    assert!(is_ok, "{text}");
    assert_eq!(text, named_first("third"));
    wait_until_answers(&world, server, "third");
    drop(third);

    // The program changes after it was named: the second scan of the three is the daemon's last
    // look before it opens the port.
    world.ok(&["stop", &id]);
    let fourth = Program::start(&world, "fourth", port);
    assert!(is_done(&client.act("u", Action::Scan { host_id: None })));
    let count = here.folder.join("count");
    here.says(&format!(
        "echo x >>{0}; if [ $(wc -l <{0}) = 1 ]; then real \"$@\"; else real \"$@\" | sed \
         's/\"fourth\"/\"fifth\"/'; fi",
        count.display()
    ));
    let (is_ok, text, error) = run(&expose);
    assert_eq!(
        text.lines().next().unwrap(),
        named_first("fourth").trim_end()
    );
    let changed = Error::Closed {
        reason: ClosedReason::ProgramChanged,
        tunnel_id: None,
    };
    assert!(!is_ok && error == Some(changed), "{text}");
    assert_eq!(ask(server), None);
    drop(fourth);
}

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
    wait_until_answers(&world, tunnel.server_port, "first");
}

/// The setting says what happens after the next drop. It is not the user who starts the port.
#[test]
fn a_changed_setting_opens_nothing_to_anyone() {
    for (open_to, is_scanned) in [
        (OpenTo::Anyone, false),
        (OpenTo::Anyone, true),
        (OpenTo::ServerOnly, false),
        (OpenTo::ServerOnly, true),
    ] {
        // This server gives a port to anyone who asks for one, or to nobody.
        let config = match open_to {
            OpenTo::Anyone => PUBLIC,
            OpenTo::ServerOnly => "",
        };
        let mut world = world(config);
        let mut client = client(&world);
        let port = server_port();
        let _first = Program::start(&world, "first", port);
        let tunnel = open(&mut client, port, open_to);
        let reconnects = |on| Action::ChangeTunnel {
            tunnel_id: tunnel.id.clone(),
            saved: None,
            auto_reconnect: Some(on),
            start_at_login: None,
        };
        assert!(is_done(&client.act("off", reconnects(false))));
        world.rig.stop_server();
        client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Stopped);
        world.rig.start_server_again(config);
        if is_scanned {
            world.ok(&["scan", HOST]);
        }
        assert!(is_done(&client.act("on", reconnects(true))));
        if open_to == OpenTo::ServerOnly {
            wait_until_answers(&world, tunnel.server_port, "first");
            continue;
        }
        let changed = Instant::now();
        while changed.elapsed() < Duration::from_secs(4) {
            let now = &world.state().tunnels[0];
            assert!(now.auto_reconnect);
            assert_eq!(now.status, TunnelStatus::Stopped, "scanned: {is_scanned}");
            assert_eq!(ask(tunnel.server_port), None);
            thread::sleep(Duration::from_millis(100));
        }
        let start = Action::Start {
            tunnel_id: tunnel.id.clone(),
        };
        assert!(is_done(&client.act("start", start)));
        wait_until_answers(&world, tunnel.server_port, "first");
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

/// The connection comes back while no scan can tell which program has the port. Nobody is there
/// to be asked, so it waits until one can.
#[test]
fn a_port_that_comes_back_waits_for_a_scan() {
    for is_other in [false, true] {
        let (world, here, mut client) = with_local_tool();
        let port = server_port();
        let first = Program::start(&world, "first", port);
        let tunnel = open(&mut client, port, OpenTo::Anyone);
        here.says(NO_SCAN);
        let mut first = Some(first);
        let _second = is_other.then(|| {
            first = None;
            Program::start(&world, "second", port)
        });
        signal(world.home.masters()[0], "-KILL");
        let waits = |state: &State| state.tunnels[0].waits_for_a_scan();
        client.wait_for_state(waits);
        // It does not try again and again, and says so.
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(12) {
            let state = world.state();
            assert!(waits(&state), "{:?}", state.tunnels);
            assert_eq!(ask(tunnel.server_port), None);
            thread::sleep(Duration::from_millis(500));
        }
        let text = world.ok(&["status"]);
        assert!(text.contains("closed until a scan can tell"), "{text}");
        here.says(A_SCAN);
        if is_other {
            let changed = TunnelStatus::Closed {
                reason: ClosedReason::ProgramChanged,
            };
            let state = client.wait_for_state(|state| state.tunnels[0].status == changed);
            assert_eq!(state.tunnels[0].program, Some("second".into()));
            assert_eq!(state.tunnels[0].program_before, Some("first".into()));
            assert_eq!(ask(tunnel.server_port), None);
        } else {
            client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Open);
            wait_until_answers(&world, tunnel.server_port, "first");
        }
    }
}

/// The user has agreed to whatever has the port, so nobody has to see it.
#[test]
fn a_port_without_an_agreed_name_comes_back_without_a_scan() {
    let (world, here, mut client) = with_local_tool();
    let port = server_port();
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    here.says(NO_SCAN);
    signal(world.home.masters()[0], "-KILL");
    client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Reconnecting);
    client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Open);
    let _first = Program::start(&world, "first", port);
    wait_until_answers(&world, tunnel.server_port, "first");
}

/// Another user of this machine can listen on so many low ports that the list for the screens
/// ends before the port. The daemon still sees who has it.
#[test]
fn a_list_that_is_cut_hides_no_other_program() {
    const FLOOD: &str = "real \"$@\"; seq 2000 5999 | sed \
        's/.*/LISTEN 0 5 127.0.0.77:& 0.0.0.0:* users:((\"x\",pid=1,fd=3))/'";
    let (world, here, mut client) = with_local_tool();
    let port = server_port();
    let first = Program::start(&world, "first", port);
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    here.says(FLOOD);
    assert_eq!(look(&mut client, &tunnel.id).status, TunnelStatus::Open);
    let Scan::Done {
        ports,
        ports_left_out,
        ..
    } = world.state().local_scan
    else {
        panic!("no list");
    };
    assert!(ports_left_out > 0 && ports.last().unwrap().port < port);
    drop(first);
    let _second = Program::start(&world, "second", port);
    let changed = TunnelStatus::Closed {
        reason: ClosedReason::ProgramChanged,
    };
    let state = client.wait_for_state(|state| state.tunnels[0].status == changed);
    assert_eq!(state.tunnels[0].program, Some("second".into()));
    assert_eq!(ask(tunnel.server_port), None);
}

/// Of a port that is open while the scans stop to work: closed after three of them, open again
/// by itself for the same program, and for no other one.
fn closes_when_no_scan_can_tell(no_scan: &str, is_other: bool) {
    let (world, here, mut client) = with_local_tool();
    let port = server_port();
    let mut first = Some(Program::start(&world, "first", port));
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    here.says(no_scan);
    let _second = is_other.then(|| {
        first = None;
        Program::start(&world, "second", port)
    });
    let started = Instant::now();
    // More of them, because somebody asks for a list, are no reason to be faster.
    for _ in 0..4 {
        assert_eq!(look(&mut client, &tunnel.id).status, TunnelStatus::Open);
    }
    let state = client.wait_for_state(|state| state.tunnels[0].waits_for_a_scan());
    let took = started.elapsed();
    assert!(took >= Duration::from_secs(20), "{took:?}");
    assert_eq!(state.tunnels[0].program, Some("first".into()));
    assert_eq!(ask(tunnel.server_port), None);
    // The journal has it too, so it is not gone after a crash.
    world.home.kill_daemon_and_parent();
    let path = format!("{}:/usr/bin:/bin", here.folder.join("bin").display());
    let started = world.home.fwd(&["status"]).env("PATH", path).output();
    assert!(started.unwrap().status.success());
    let mut client = Raw::join(&world.home);
    client.stream.set_read_timeout(Some(PATIENCE)).unwrap();
    client.wait_for_state(|state| state.tunnels[0].waits_for_a_scan());
    assert_eq!(ask(tunnel.server_port), None);

    here.says(A_SCAN);
    if is_other {
        let changed = TunnelStatus::Closed {
            reason: ClosedReason::ProgramChanged,
        };
        client.wait_for_state(|state| state.tunnels[0].status == changed);
        assert_eq!(ask(tunnel.server_port), None);
    } else {
        client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Open);
        wait_until_answers(&world, tunnel.server_port, "first");
    }
}

#[test]
fn a_public_port_closes_when_no_scan_can_tell_and_comes_back() {
    closes_when_no_scan_can_tell(NO_SCAN, false);
}

#[test]
fn a_public_port_that_closed_comes_back_for_no_other_program() {
    closes_when_no_scan_can_tell(NO_SCAN, true);
}

/// The tool is gone, for example during an update of the system.
#[test]
fn a_public_port_closes_when_there_is_no_tool_and_comes_back() {
    closes_when_no_scan_can_tell("echo fwd-scan-no-tool; exit 1", false);
}

#[test]
fn a_public_port_stays_open_when_one_scan_in_between_can_tell() {
    let (world, here, mut client) = with_local_tool();
    let port = server_port();
    let _first = Program::start(&world, "first", port);
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    // Nobody has agreed to a name here, so there is nothing to tell.
    let free = open(&mut client, server_port(), OpenTo::Anyone);
    for _ in 0..2 {
        here.says(NO_SCAN);
        thread::sleep(Duration::from_secs(16));
        here.says(A_SCAN);
        assert_eq!(look(&mut client, &tunnel.id).status, TunnelStatus::Open);
    }
    here.says(NO_SCAN);
    client.wait_for_state(|state| state.tunnels[0].waits_for_a_scan());
    assert_eq!(look(&mut client, &free.id).status, TunnelStatus::Open);
}

/// The program had no name when the user agreed to it, and the server refused the port once.
/// Another program with a name is not the one they meant.
#[test]
fn a_refused_port_without_an_agreed_name_opens_for_no_other_program() {
    let (mut world, here, mut client) = with_local_tool();
    here.says("real \"$@\" | sed 's/users:.*//'");
    let port = server_port();
    let first = Program::start(&world, "first", port);
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    assert_eq!(tunnel.program, None);
    world.rig.stop_server();
    client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Reconnecting);
    world.rig.start_server_again("AllowTcpForwarding no");
    let is_refused = |state: &State| {
        let status = &state.tunnels[0].status;
        matches!(status, TunnelStatus::Refused { .. })
    };
    client.wait_for_state(is_refused);
    world.rig.stop_server();
    world.rig.start_server_again(PUBLIC);
    drop(first);
    let _second = Program::start(&world, "second", port);
    here.says(A_SCAN);
    look(&mut client, &tunnel.id);
    let start = Action::Start {
        tunnel_id: tunnel.id.clone(),
    };
    let changed = Error::Closed {
        reason: ClosedReason::ProgramChanged,
        tunnel_id: Some(tunnel.id.clone()),
    };
    assert_eq!(failure(client.act("start", start)), changed);
    assert_eq!(world.state().tunnels[0].program, Some("second".into()));
    assert_eq!(ask(tunnel.server_port), None);
}
