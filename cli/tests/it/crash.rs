//! The daemon ends in the middle of something, and the next one goes on. After each end, what the
//! system really has open on both sides has to be what the state says.

use std::collections::BTreeSet;
use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::{Action, OpenTo};
use app::proto::reply::Error;
use app::proto::state::*;
use app::proto::{ClientKind, ClosingReason, DaemonMessage, Outcome, PROTOCOL, State};
use serde_json::{Value, json};

use crate::client::{Raw, is_done, signal, wait_until};
use crate::exposes::{
    PATIENCE, PUBLIC, Program, Tool, allow, assert_nothing_left, client, expose, get, look, named,
    open, open_ports, patient_program, server_port, stop, who, world, world_with_tool,
};
use crate::logins;
use crate::rig::{HOST, Relay, Rig, StateDir, free_port, write_private};
use crate::tunnels::{World, ask, config_port, is_port_taken, is_running, program};

/// Another test can take a free port before ssh does, then it is another one.
pub fn forward_from_any_port(client: &mut Raw, host: &str, server_port: u16) -> u16 {
    for _ in 0..5 {
        let local_port = free_port();
        let action = Action::Forward {
            host_id: host.into(),
            server_port,
            local_port,
        };
        let outcome = client.act("forward", action);
        if is_done(&outcome) {
            return local_port;
        }
        assert!(is_port_taken(&outcome), "{outcome:?}");
    }
    panic!("every free port was taken at once");
}

/// The ports of this machine that the connections of this world have open, with the process that
/// has them.
fn listening(home: &StateDir) -> BTreeSet<(u32, u16)> {
    let masters = home.masters();
    let ss = Command::new("ss").arg("-ltnp").output().unwrap();
    let text = String::from_utf8_lossy(&ss.stdout);
    let port = |line: &str| -> u16 {
        let address = line.split_whitespace().nth(3).unwrap();
        address.rsplit(':').next().unwrap().parse().unwrap()
    };
    let owned = |line: &str| {
        let mut masters = masters.iter();
        let pid = masters.find(|pid| line.contains(&format!("pid={pid},")))?;
        Some((*pid, port(line)))
    };
    text.lines().filter_map(owned).collect()
}

fn local_ports(home: &StateDir) -> BTreeSet<u16> {
    listening(home).into_iter().map(|(_, port)| port).collect()
}

/// The ports that the state shows: here, and on the server.
fn shown(state: &State) -> (BTreeSet<u16>, BTreeSet<u16>) {
    let (mut here, mut there) = (BTreeSet::new(), BTreeSet::new());
    for tunnel in &state.tunnels {
        match (&tunnel.status, &tunnel.direction) {
            (TunnelStatus::Open, Direction::Forward) => here.insert(tunnel.local_port),
            (TunnelStatus::Open | TunnelStatus::Checking, Direction::Expose { .. })
                if who(tunnel) != WhoCanConnect::Nobody =>
            {
                there.insert(tunnel.server_port)
            }
            _ => false,
        };
    }
    (here, there)
}

/// The server closes the ports of a connection a moment after its end.
pub fn assert_as_shown(world: &World) {
    let mut last = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let real = (
            local_ports(&world.home),
            open_ports(world).into_iter().collect(),
        );
        let state = shown(&world.state());
        if real == state {
            return;
        }
        last = Some((real, state));
        thread::sleep(Duration::from_millis(50));
    }
    panic!("really open, and shown: {last:?}");
}

#[derive(Debug, Clone, Copy)]
enum Killed {
    Daemon,
    /// Nobody starts another one until a client comes.
    ParentToo,
}

const BOTH: [Killed; 2] = [Killed::Daemon, Killed::ParentToo];

fn kill(world: &World, killed: Killed) {
    match killed {
        Killed::Daemon => {
            let daemon = world.home.daemons()[0];
            signal(daemon, "-KILL");
            wait_until("it is gone", || !is_running(daemon));
        }
        Killed::ParentToo => world.home.kill_daemon_and_parent(),
    }
}

/// Also checks that the first state after it already has every port of this machine.
fn crash(world: &World, killed: Killed) -> Raw {
    kill(world, killed);
    // What is only there before or only after the state can have closed or opened in between, and
    // a port that is opened again has another process.
    let before = listening(&world.home);
    let state = world.state();
    let after = listening(&world.home);
    let (here, _) = shown(&state);
    let real: BTreeSet<_> = before.intersection(&after).map(|(_, port)| *port).collect();
    assert!(real.is_subset(&here), "{killed:?}: {real:?} {state:?}");
    client(world)
}

pub fn is_connected(state: &State) -> bool {
    let host = state.hosts.iter().find(|host| host.id == HOST.into());
    host.is_some_and(|host| matches!(host.connection, Connection::Connected { .. }))
}

pub fn journal(world: &World) -> Value {
    let text = fs::read(world.home.paths().session_file()).unwrap();
    serde_json::from_slice(&text).unwrap()
}

fn daemon_log(world: &World) -> String {
    fs::read_to_string(world.home.paths().daemon_log()).unwrap()
}

#[test]
fn a_forward_stays_open() {
    for killed in BOTH {
        let world = World::new();
        let tunnel = world.forward(program("hello"));
        let master = world.master();
        let file = world.home.paths().session_file();
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let folder = world.home.paths().state_dir.join("log");
        let mut logs = fs::read_dir(folder).unwrap().map(|file| file.unwrap());
        let log = logs.find(|file| file.file_name().to_string_lossy().starts_with("ssh-"));
        let log = log.unwrap().path();
        write_private(&log, "from before\n");

        let mut client = crash(&world, killed);
        let state = client.wait_for_state(is_connected);
        let [now] = &state.tunnels[..] else {
            panic!("{state:?}")
        };
        assert_eq!(now.status, TunnelStatus::Open);
        let ports = |tunnel: &Tunnel| (tunnel.local_port, tunnel.server_port);
        assert_eq!((&now.id, ports(now)), (&tunnel.id, ports(&tunnel)));
        assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
        assert_eq!(world.master(), master);
        assert_as_shown(&world);
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.starts_with("from before\n"), "{text}");

        // The connection is as good as a new one, and a second crash changes nothing.
        world.ok(&["scan", HOST]);
        let second = world.forward(program("second"));
        let mut client = crash(&world, killed);
        client.wait_for_state(is_connected);
        assert_eq!(client.state.as_ref().unwrap().tunnels.len(), 2);
        stop(&mut client, &tunnel);
        wait_until("the port is closed", || ask(tunnel.local_port).is_none());
        assert_eq!(ask(second.local_port).as_deref(), Some("second"));
        assert_eq!(world.master(), master);
        assert_as_shown(&world);
        world.ok(&["stop", "--all"]);
        assert!(!is_running(master));
        assert_as_shown(&world);
    }
}

/// As on a machine that is very busy: the list of processes comes too late a few times. The next
/// daemon does not know the port from before, which is open to anyone.
#[test]
fn a_connection_that_cannot_be_found_at_first_ends_later() {
    comes_back_after_a_late_list(false);
}

/// Nor does its ssh answer, until the daemon has given up on that too.
#[test]
fn a_connection_that_does_not_answer_either_ends_later() {
    comes_back_after_a_late_list(true);
}

/// It never says that all is closed while that is not sure.
#[test]
fn stop_all_waits_for_the_end_of_a_connection_from_before() {
    let (world, _, master) = start_with_a_late_list(true);
    assert!(is_running(master));
    // After 10 seconds it says that it cannot be sure. On a busy machine that is not long.
    for number in 1.. {
        let output = world.home.fwd(&["stop", "--all"]).output().unwrap();
        if output.status.success() {
            break;
        }
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(text.contains("may still run") && number < 5, "{text}");
    }
    assert!(!is_running(master));
    wait_until("the port is closed", || open_ports(&world).is_empty());
    assert!(world.state().tunnels.is_empty());
}

/// Several connections that do not answer, and a list that comes too late: the first client after
/// the crash waits 5 seconds and still gets its answer.
/// The system has no thread left for ending it.
#[test]
fn stop_all_is_sure_of_nothing_without_a_thread_that_ends_the_old_connection() {
    let world = world(PUBLIC);
    let mut before = client(&world);
    open(&mut before, program("hello"), OpenTo::Anyone);
    let master = world.master();
    let hook = world.home.paths().state_dir.join("test-no-thread");
    fs::write(&hook, "1").unwrap();
    // The first list of processes comes too late.
    let count = world.home.dir.join("count").display().to_string();
    let path = with_ps(
        &world,
        &format!("[ -e {count} ] || {{ >{count}; sleep 3; }}"),
    );
    world.home.kill_daemon_and_parent();
    signal(master, "-STOP");
    let started = world.home.fwd(&["status"]).env("PATH", path).status();
    assert!(started.unwrap().success());

    let stop = world.home.fwd(&["stop", "--all"]).output().unwrap();
    let text = String::from_utf8(stop.stderr).unwrap();
    assert!(is_running(master));
    assert!(
        !stop.status.success() && text.contains("may still run"),
        "{text}"
    );
    fs::remove_file(hook).unwrap();
    wait_until("it has ended", || !is_running(master));
    world.ok(&["stop", "--all"]);
}

#[test]
fn old_connections_that_hang_do_not_hold_up_the_first_client() {
    let names = ["two", "three"];
    let world = World::with(Rig::start(), |config| {
        let more = names.map(|name| config.replace("Host rig", &format!("Host {name}")));
        format!("{config}\n{}", more.join("\n"))
    });
    world.forward(program("hello"));
    let mut before = client(&world);
    for name in names {
        let host_id = name.into();
        assert!(is_done(&before.act(name, Action::Connect { host_id })));
        forward_from_any_port(&mut before, name, program("hello"));
    }
    let masters = world.home.masters();
    assert_eq!(masters.len(), 3);
    let slow = world.home.dir.join("slow-list");
    fs::write(&slow, "").unwrap();
    let path = with_ps(&world, &format!("[ -e {} ] && sleep 3", slow.display()));
    world.home.kill_daemon_and_parent();
    masters.iter().for_each(|&master| signal(master, "-STOP"));
    let started = Instant::now();
    let output = world.home.fwd(&["status"]).env("PATH", path).output();
    let output = output.unwrap();
    assert!(
        output.status.success(),
        "{:?}: {output:?}",
        started.elapsed()
    );
    fs::remove_file(slow).unwrap();
    let mut client = client(&world);
    let state = client.wait_for_state(|state| {
        let mut tunnels = state.tunnels.iter();
        tunnels.all(|tunnel| tunnel.status == TunnelStatus::Open)
    });
    assert_eq!(state.tunnels.len(), 3);
    assert!(!masters.iter().any(|&master| is_running(master)));
    assert_as_shown(&world);
}

/// The daemon ends during a login, and nobody can list the processes for a while. The ssh of that
/// login goes on and gets the socket before the one that the next daemon has started.
#[test]
fn an_ssh_from_before_that_gets_the_socket_first_is_not_taken_for_ours() {
    let rig = Rig::start();
    let relay = Relay::before(&rig);
    let world = World::with(rig, |config| relay.in_config(&config));
    let tunnel = world.forward(program("hello"));
    let first = world.master();
    let no_list = world.home.dir.join("no-list");
    fs::write(&no_list, "").unwrap();
    let path = with_ps(&world, &format!("[ -e {} ] && exit 1", no_list.display()));
    world.home.kill_daemon_and_parent();
    signal(first, "-KILL");
    wait_until("the first ssh is gone", || !is_running(first));

    // Both logins wait on their way to the server.
    relay.hold(true);
    let started = world.home.fwd(&["status"]).env("PATH", &path).status();
    assert!(started.unwrap().success());
    let connect = || Action::Connect {
        host_id: HOST.into(),
    };
    client(&world).start("a", connect());
    let old_login = relay.held();
    let old = world.master();
    // Its parent has to start the next one: only that one has no list either.
    let before = world.home.daemons();
    signal(before[0], "-KILL");
    wait_until("the next daemon is there", || {
        let now = world.home.daemons();
        !now.is_empty() && now != before && UnixStream::connect(world.home.paths().socket()).is_ok()
    });
    let mut user = client(&world);
    user.start("a", connect());
    let login = relay.held();
    assert_eq!(world.home.masters().len(), 2);
    relay.hold(false);

    relay.let_through(old_login);
    assert!(!is_done(&user.wait_for("a")));
    let state = user.state.clone().unwrap();
    assert_eq!(state.tunnels[0].status, TunnelStatus::Reconnecting);
    assert_as_shown(&world);
    drop(login);
    fs::remove_file(&no_list).unwrap();
    let state = user.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Open);
    assert_eq!(state.tunnels[0].id, tunnel.id);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
    assert_ne!(world.master(), old);
    assert_as_shown(&world);
}

/// A `PATH` with a `ps` that runs these shell lines first.
fn with_ps(world: &World, lines: &str) -> String {
    let bin = world.home.dir.join("slow");
    fs::create_dir(&bin).unwrap();
    let script = format!("#!/bin/sh\n{lines}\nexec /usr/bin/ps \"$@\"\n");
    write_private(&bin.join("ps"), &script);
    fs::set_permissions(bin.join("ps"), fs::Permissions::from_mode(0o700)).unwrap();
    format!("{}:/usr/bin:/bin", bin.display())
}

/// Right after the start, with an expose of the daemon before it and the ssh that has its port.
fn start_with_a_late_list(stopped: bool) -> (World, Tunnel, u32) {
    let world = world(PUBLIC);
    let mut before = client(&world);
    let tunnel = open(&mut before, program("hello"), OpenTo::Anyone);
    let master = world.master();
    let count = world.home.dir.join("count");
    let late = "echo >>COUNT\n[ $(wc -l <COUNT) -le 4 ] && sleep 3";
    let path = with_ps(&world, &late.replace("COUNT", &count.display().to_string()));
    world.home.kill_daemon_and_parent();
    if stopped {
        signal(master, "-STOP");
    }
    let started = world.home.fwd(&["status"]).env("PATH", path).status();
    assert!(started.unwrap().success());
    (world, tunnel, master)
}

fn comes_back_after_a_late_list(stopped: bool) {
    let (world, tunnel, master) = start_with_a_late_list(stopped);
    if stopped {
        assert!(is_running(master) && open_ports(&world).contains(&tunnel.server_port));
        signal(master, "-CONT");
    }
    let started = Instant::now();
    while !daemon_log(&world).contains("every ssh of an earlier daemon has ended\n") {
        assert!(started.elapsed() < PATIENCE, "it has given up");
        thread::sleep(Duration::from_millis(50));
    }
    assert!(!is_running(master));
    assert_as_shown(&world);
    // It comes back when the port is free again, with the same answer about who can connect.
    let mut client = client(&world);
    let state = client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Open);
    assert_eq!(state.tunnels[0].server_port, tunnel.server_port);
    assert_eq!(who(&state.tunnels[0]), WhoCanConnect::Anyone);
    assert_as_shown(&world);
}

/// Its end is noticed, although it is not a child of this daemon.
#[test]
fn an_adopted_connection_that_drops_comes_back() {
    let world = World::new();
    let tunnel = world.forward(program("hello"));
    let mut client = crash(&world, Killed::ParentToo);
    client.wait_for_state(is_connected);
    signal(world.master(), "-KILL");
    let state = client.wait_for_state(|state| !is_connected(state));
    assert_eq!(state.tunnels[0].status, TunnelStatus::Reconnecting);
    assert_eq!(state.tunnels[0].id, tunnel.id);
    client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Open);
    assert_as_shown(&world);
}

#[test]
fn an_expose_stays_open_and_is_checked_again() {
    for killed in BOTH {
        for (open_to, expected) in [
            (OpenTo::ServerOnly, WhoCanConnect::ServerOnly),
            (OpenTo::Anyone, WhoCanConnect::Anyone),
        ] {
            let (world, tool) = world_with_tool("GatewayPorts clientspecified");
            let mut client = client(&world);
            let tunnel = open(&mut client, program("hello"), open_to);
            assert_eq!(who(&tunnel), expected);
            let master = world.master();
            let go = world.rig.dir.join("go");
            let wait = format!(
                "until [ -e {} ] || [ ! -e \"$HOME\" ]; do sleep 0.1; done",
                go.display()
            );
            tool.says(&format!("{wait}; real \"$@\""));

            let mut client = crash(&world, killed);
            let state = client.wait_for_state(is_connected);
            let now = get(&state, &tunnel.id);
            assert_eq!(now.status, TunnelStatus::Open);
            assert_eq!(who(now), WhoCanConnect::NotConfirmed);
            assert!(now.needs_look);
            assert_eq!(now.program, tunnel.program);
            assert_as_shown(&world);
            fs::write(&go, "").unwrap();
            client.wait_for_state(|state| who(get(state, &tunnel.id)) == expected);
            assert_eq!(world.master(), master);
            assert_eq!(ask(tunnel.server_port).as_deref(), Some("hello"));
            assert_as_shown(&world);
            stop(&mut client, &tunnel);
            assert_eq!(world.master(), master);
            assert_nothing_left(&world);
        }
    }
}

/// A scan that shows the port somewhere else than before says nothing about ours.
#[test]
fn an_adopted_expose_is_only_confirmed_at_its_own_address() {
    let (world, tool) = world_with_tool("GatewayPorts clientspecified");
    let mut before = client(&world);
    let tunnel = open(&mut before, program("hello"), OpenTo::ServerOnly);
    let port = tunnel.server_port;
    tool.says(&format!(
        "real \"$@\" | sed 's/127.0.0.1:{port} /127.0.0.9:{port} /'"
    ));
    let mut client = crash(&world, Killed::ParentToo);
    client.wait_for_state(is_connected);
    let now = look_at_server(&mut client, &tunnel);
    assert_eq!(who(&now), WhoCanConnect::NotConfirmed);
    tool.says("real \"$@\"");
    let now = look_at_server(&mut client, &tunnel);
    assert_eq!(who(&now), WhoCanConnect::ServerOnly);
}

fn look_at_server(client: &mut Raw, tunnel: &Tunnel) -> Tunnel {
    let host_id = Some(HOST.into());
    assert!(is_done(&client.act("server", Action::Scan { host_id })));
    get(client.state.as_ref().unwrap(), &tunnel.id).clone()
}

const CHANGED: TunnelStatus = TunnelStatus::Closed {
    reason: ClosedReason::ProgramChanged,
};

/// The program changes while no daemon looks.
#[test]
fn another_program_after_a_crash_closes_a_public_port() {
    let world = world(PUBLIC);
    let mut before = client(&world);
    let port = server_port();
    let first = Program::start(&world, "first", port);
    let tunnel = open(&mut before, port, OpenTo::Anyone);
    world.home.kill_daemon_and_parent();
    drop(first);
    let second = Program::start(&world, "second", port);
    let mut client = client(&world);
    let state = client.wait_for_state(|state| state.tunnels[0].status == CHANGED);
    let closed = get(&state, &tunnel.id);
    assert_eq!(closed.program, named("second"));
    assert_eq!(closed.program_before, named("first"));
    assert!(open_ports(&world).is_empty());
    assert_as_shown(&world);

    // The same when its connection is gone too.
    let tunnel_id = tunnel.id.clone();
    assert!(is_done(&client.act("a", allow(tunnel_id))));
    let master = world.master();
    world.home.kill_daemon_and_parent();
    signal(master, "-KILL");
    drop(second);
    let _third = Program::start(&world, "third", port);
    let mut client = crate::exposes::client(&world);
    let state = client.wait_for_state(|state| state.tunnels[0].status == CHANGED);
    assert_eq!(state.tunnels[0].program, named("third"));
    assert_eq!(state.tunnels[0].program_before, named("second"));
    assert_as_shown(&world);
}

/// Nobody can tell whether it is still the same one, so the user is asked again.
#[test]
fn a_program_without_a_name_is_asked_about_after_a_crash() {
    for with_connection in [true, false] {
        let world = world(PUBLIC);
        let here = Tool::new(world.home.dir.join("tool"));
        here.says("real \"$@\" | sed 's/users:.*//'");
        let path = format!("{}:/usr/bin:/bin", here.folder.join("bin").display());
        let start = || {
            let started = world.home.fwd(&["status"]).env("PATH", &path).output();
            assert!(started.unwrap().status.success());
            let client = Raw::join(&world.home);
            client.stream.set_read_timeout(Some(PATIENCE)).unwrap();
            client
        };
        let mut before = start();
        let tunnel = open(&mut before, program("hello"), OpenTo::Anyone);
        assert_eq!((tunnel.program, tunnel.answering), (None, Answering::Yes));
        let master = world.master();
        world.home.kill_daemon_and_parent();
        if !with_connection {
            signal(master, "-KILL");
        }
        let mut client = start();
        client.wait_for_state(|state| state.tunnels[0].status == CHANGED);
        let text = world.ok(&["status"]);
        let expected = "closed, cannot tell which program has the local port";
        assert!(text.contains(expected), "{text}");
        assert!(open_ports(&world).is_empty());
        assert_as_shown(&world);
    }
}

/// Nobody knows whether it is open, so its connection has to go.
#[test]
fn a_probe_does_not_survive() {
    for killed in BOTH {
        let (world, tool) = world_with_tool("");
        let mut before = client(&world);
        let other = world.forward(program("other"));
        let probed = world.rig.dir.join("probed");
        // The journal has the probe before it opens, so the scan that comes after it hangs.
        let journal = world.home.paths().session_file();
        tool.says(&format!(
            "grep -q '\"probe\"' {} && {{ touch {}; exec sleep 9; }}\nreal \"$@\"",
            journal.display(),
            probed.display()
        ));
        before.start("a", expose(program("hello"), server_port(), OpenTo::Anyone));
        let started = Instant::now();
        while !probed.exists() {
            assert!(started.elapsed() < PATIENCE, "no probe");
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(open_ports(&world).len(), 1);
        let master = world.master();
        kill(&world, killed);
        tool.says("real \"$@\"");
        let mut client = client(&world);
        assert!(!is_running(master));
        // The one that was open comes back. The new one has never been.
        let state = client.wait_for_state(|state| {
            is_connected(state) && state.tunnels[0].status == TunnelStatus::Open
        });
        assert_eq!(state.tunnels.len(), 1);
        assert_eq!(state.tunnels[0].id, other.id);
        assert_eq!(ask(other.local_port).as_deref(), Some("other"));
        thread::sleep(Duration::from_millis(300));
        assert!(open_ports(&world).is_empty());
        assert_as_shown(&world);
    }
}

/// The port is open and no scan has said yet who can connect.
#[test]
fn a_port_that_was_opening_is_opened_again_from_the_start() {
    let (world, tool) = world_with_tool("");
    let mut before = client(&world);
    let server = server_port();
    tool.says(&format!(
        "real -ltn | grep -q ':{server} ' && exec sleep 60; real \"$@\""
    ));
    before.start("a", expose(program("hello"), server, OpenTo::ServerOnly));
    before.wait_for_state(|state| {
        let tunnel = state.tunnels.first();
        tunnel.is_some_and(|tunnel| who(tunnel) == WhoCanConnect::NotConfirmed)
    });
    // At once: the daemon closes a port that no scan can tell about after a while.
    world.home.kill_daemon_and_parent();
    assert_eq!(open_ports(&world), [server]);
    let master = world.master();
    assert_eq!(journal(&world)["tunnels"][0]["phase"], "opening");
    tool.says("real \"$@\"");
    let mut client = client(&world);
    assert!(!is_running(master));
    let state = client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Open);
    assert_eq!(who(&state.tunnels[0]), WhoCanConnect::ServerOnly);
    assert_as_shown(&world);
}

/// Somebody has asked for the end of this port, so it does not come back.
#[test]
fn a_port_that_was_closing_is_closed_after_the_crash() {
    let (world, _) = world_with_tool("");
    let mut before = client(&world);
    let tunnel = open(&mut before, patient_program(), OpenTo::Anyone);
    let other = world.forward(program("other"));
    let master = world.master();
    // It does not answer, so the stop hangs.
    signal(master, "-STOP");
    let tunnel_id = tunnel.id.clone();
    before.start("b", Action::Stop { tunnel_id });
    wait_until("the journal knows", || {
        journal(&world)["tunnels"][0]["phase"] == "closing"
    });
    let mut client = crash(&world, Killed::ParentToo);
    assert!(!is_running(master));
    let state = client.wait_for_state(|state| {
        let tunnel = state.tunnels.first();
        tunnel.is_some_and(|tunnel| tunnel.status == TunnelStatus::Open)
    });
    assert_eq!(state.tunnels.len(), 1);
    assert_eq!(state.tunnels[0].id, other.id);
    assert_as_shown(&world);
}

/// Every ssh that logs in somewhere, and none that only uses a connection.
fn connections_of(world: &World) -> Vec<String> {
    let mut found = logins::login_processes(world);
    found.retain(|line| !line.contains(" -F /dev/null "));
    found
}

/// One connection goes through a jump host, whose ssh names our folder too, and stays. Another
/// one is still logging in, and goes.
#[test]
fn a_jump_host_stays_with_its_connection_and_a_login_ends() {
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let silent_port = silent.local_addr().unwrap().port();
    let world = World::with(Rig::start(), |config| {
        let behind = config.replace("Host rig", "Host behind\n  ProxyJump rig");
        let own = format!("Port {}", config_port(&config));
        let slow = config.replace("Host rig", "Host slow");
        let slow = slow.replace(&own, &format!("Port {silent_port}"));
        // In a login that needs a jump host, two ssh are ours.
        let far = slow.replace("Host slow", "Host far\n  ProxyJump slow");
        format!("{config}\n{behind}\n{slow}\n{far}")
    });
    let mut before = client(&world);
    let host_id = || "behind".into();
    let local_port = forward_from_any_port(&mut before, "behind", program("hello"));
    let ours = connections_of(&world);
    assert_eq!(ours.len(), 2, "{ours:?}");
    let master = world.master();
    for (id, host) in [("b", "slow"), ("c", "far")] {
        let host_id = host.into();
        before.start(id, Action::Connect { host_id });
    }
    wait_until("the logins run", || connections_of(&world).len() == 5);

    let mut client = crash(&world, Killed::ParentToo);
    assert_eq!(connections_of(&world), ours);
    assert_eq!(world.master(), master);
    client.wait_for_state(|state| {
        let host = state.hosts.iter().find(|host| host.id == host_id());
        matches!(host.unwrap().connection, Connection::Connected { .. })
    });
    assert_eq!(ask(local_port).as_deref(), Some("hello"));
    assert_as_shown(&world);
    // Its jump host goes together with it.
    world.ok(&["stop", "--all"]);
    wait_until("every ssh is gone", || connections_of(&world).is_empty());
}

/// The ssh of a jump host asks for a password. The one that loses its question must not send an
/// empty one, and neither may the next.
#[test]
fn a_question_of_a_jump_host_dies_with_the_daemon() {
    for killed in BOTH {
        let world = logins::password_world();
        let mut before = logins::screen(&world.home, ClientKind::Tui);
        let question = logins::ask(&mut before, "behind");
        assert_eq!(question.login_host.as_str(), HOST);
        kill(&world, killed);
        world.ok(&["status"]);
        logins::assert_killed_in_silence(&world);
        assert_as_shown(&world);
    }
}

/// As `logins::a_question_after_the_login_gets_a_no`, with a crash in between: only the number of
/// the process tells the new daemon that the ssh which asks is one of its own.
#[test]
fn a_late_question_does_not_end_an_adopted_connection() {
    let rig = Rig::start();
    let folder = rig.dir.clone();
    let proxy = folder.join("proxy");
    let script = format!(
        "(until [ -e {0}/go ] || [ ! -e {0} ]; do sleep 0.1; done; \"$SSH_ASKPASS\" late; echo $? >{0}/said) \\\n\
         >/dev/null & exec /usr/sbin/sshd -i -f {0}/sshd_config\n",
        folder.display()
    );
    write_private(&proxy, &script);
    let world = World::with(rig, |config| {
        let command = format!("ProxyCommand /bin/sh {}", proxy.display());
        config.replace("Host rig", &format!("Host rig\n  {command}"))
    });
    let mut before = logins::screen(&world.home, ClientKind::Tui);
    assert!(is_done(&before.act("a1", logins::connect(HOST))));
    let master = world.master();
    let mut client = crash(&world, Killed::ParentToo);
    client.wait_for_state(is_connected);
    fs::write(folder.join("go"), "").unwrap();
    wait_until("the helper has its answer", || {
        fs::read_to_string(folder.join("said")).is_ok_and(|said| said == "1\n")
    });
    assert_eq!(world.master(), master);
    world.ok(&["scan", HOST]);
}

#[test]
fn nothing_opens_again_after_a_planned_stop() {
    let world = world(PUBLIC);
    for through_parent in [false, true] {
        let mut before = client(&world);
        let forward = world.forward(program("hello"));
        open(&mut before, program("hello"), OpenTo::Anyone);
        let master = world.master();
        let ended = match through_parent {
            false => world.home.daemons()[0],
            true => world.home.parents()[0],
        };
        signal(ended, "-TERM");
        before.wait_closed(ClosingReason::Stopping);
        wait_until("both are gone", || {
            world.home.daemons().is_empty() && world.home.parents().is_empty()
        });
        assert!(!is_running(master));
        assert_eq!(journal(&world)["tunnels"], json!([]));
        assert_eq!(journal(&world)["connections"], json!([]));

        assert_eq!(world.state().tunnels, []);
        thread::sleep(Duration::from_millis(300));
        assert!(world.home.masters().is_empty());
        wait_until("the port is closed", || ask(forward.local_port).is_none());
        assert_nothing_left(&world);
    }
}

/// Without a journal that this build understands, nobody knows what is open.
#[test]
fn without_a_good_journal_every_connection_is_closed() {
    let newer = r#"{"version": 99, "whatever": 1}"#;
    for text in [None, Some("{\"version\": 1, \"conn"), Some(newer)] {
        let world = World::new();
        let tunnel = world.forward(program("hello"));
        let master = world.master();
        world.home.kill_daemon_and_parent();
        let file = world.home.paths().session_file();
        match text {
            Some(text) => write_private(&file, text),
            None => fs::remove_file(&file).unwrap(),
        }
        assert_eq!(world.state().tunnels, []);
        assert!(!is_running(master));
        wait_until("the port is closed", || ask(tunnel.local_port).is_none());
        assert_as_shown(&world);
        world.forward(program("hello"));
        assert_as_shown(&world);
        assert_eq!(journal(&world)["version"], 1);
        assert_eq!(
            daemon_log(&world).contains("from a newer build"),
            text == Some(newer)
        );
    }
}

/// The user has closed everything in the older build, so the newer one must not open what its own
/// file from before says.
#[test]
fn a_journal_from_a_newer_build_is_replaced() {
    let world = World::new();
    world.forward(program("hello"));
    world.home.kill_daemon_and_parent();
    let file = world.home.paths().session_file();
    let mut newer = journal(&world);
    newer["version"] = 99.into();
    write_private(&file, &newer.to_string());
    // Also when nothing opens here.
    assert_eq!(world.state().tunnels, []);
    let now = journal(&world);
    assert_eq!(now["version"], 1);
    assert_eq!(
        (&now["tunnels"], &now["connections"]),
        (&json!([]), &json!([]))
    );
    assert_nothing_left(&world);
}

/// The daemon can be killed between the two steps of writing one.
#[test]
fn unfinished_files_go_at_the_next_start() {
    let world = World::new();
    let folder = world.home.paths().state_dir;
    world.home.paths().make_state_dir().unwrap();
    let ours = ["session.12.0", "hosts.12.3", "ssh_config.4.5"];
    for name in ours.iter().chain(&["library.1.2"]) {
        write_private(&folder.join(name), "x");
    }
    world.state();
    assert!(ours.iter().all(|name| !folder.join(name).exists()));
    assert!(folder.join("library.1.2").exists());
}

/// The number in the journal belongs to another program by now.
#[test]
fn a_process_that_is_not_ours_is_left_alone() {
    let world = World::new();
    let tunnel = world.forward(program("hello"));
    let master = world.master();
    world.home.kill_daemon_and_parent();
    let mut other = Command::new("sleep")
        .arg("60")
        .process_group(0)
        .spawn()
        .unwrap();
    let mut changed = journal(&world);
    changed["connections"][0]["pid"] = other.id().into();
    let file = world.home.paths().session_file();
    write_private(&file, &changed.to_string());
    let mut client = client(&world);
    assert!(is_running(other.id()));
    assert!(!is_running(master));
    // The tunnel is still wanted.
    let state = client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Open);
    assert_eq!(state.tunnels[0].id, tunnel.id);
    assert_ne!(world.master(), master);
    assert_as_shown(&world);
    assert!(is_running(other.id()));
    other.kill().unwrap();
    other.wait().unwrap();
}

#[test]
fn tunnels_come_back_when_their_connection_is_gone() {
    let world = world("");
    let mut before = client(&world);
    let forward = world.forward(program("hello"));
    let exposed = open(&mut before, program("exposed"), OpenTo::ServerOnly);
    let master = world.master();
    world.home.kill_daemon_and_parent();
    signal(master, "-KILL");
    let mut client = client(&world);
    let state = client.wait_for_state(|state| {
        let mut tunnels = state.tunnels.iter();
        tunnels.all(|tunnel| tunnel.status == TunnelStatus::Open)
    });
    let ids: Vec<_> = state.tunnels.iter().map(|tunnel| &tunnel.id).collect();
    assert_eq!(ids, [&forward.id, &exposed.id]);
    assert_eq!(who(&state.tunnels[1]), WhoCanConnect::ServerOnly);
    assert_eq!(ask(forward.local_port).as_deref(), Some("hello"));
    assert_eq!(ask(exposed.server_port).as_deref(), Some("exposed"));
    assert_as_shown(&world);

    // Another start of the system: then nobody has asked for them.
    let master = world.master();
    world.home.kill_daemon_and_parent();
    signal(master, "-KILL");
    let mut changed = journal(&world);
    changed["boot"] = "another".into();
    write_private(&world.home.paths().session_file(), &changed.to_string());
    assert_eq!(world.state().tunnels, []);
    assert_nothing_left(&world);
}

#[test]
fn a_daemon_that_crashes_again_and_again_takes_everything_along() {
    let world = World::new();
    let tunnel = world.forward(program("hello"));
    let master = world.master();
    let mut killed = Vec::new();
    while killed.len() < 3 {
        assert!(is_running(master));
        // With its socket there, it has read the journal.
        world.ok(&["status"]);
        let daemon = world.home.daemons()[0];
        assert!(!killed.contains(&daemon));
        signal(daemon, "-KILL");
        wait_until("it is gone", || !is_running(daemon));
        killed.push(daemon);
    }
    wait_until("the parent gives up", || world.home.parents().is_empty());
    assert!(world.home.daemons().is_empty());
    assert!(!is_running(master));
    wait_until("the port is closed", || ask(tunnel.local_port).is_none());
    assert!(!world.home.paths().session_file().exists());
    assert!(daemon_log(&world).contains("the daemon cannot go on"));
    assert_eq!(world.state().tunnels, []);
    assert_as_shown(&world);
}

#[test]
fn a_daemon_without_a_parent_hands_over_to_a_new_one() {
    let world = World::new();
    let tunnel = world.forward(program("hello"));
    let (master, daemon) = (world.master(), world.home.daemons()[0]);
    let mut before = client(&world);
    let parent = world.home.parents()[0];
    signal(parent, "-KILL");
    // Not a word about a handover: should the new one fail, this client starts one itself.
    while let Some(message) = before.read() {
        assert!(matches!(message, DaemonMessage::State(_)), "{message:?}");
    }
    world.ok(&["status"]);
    wait_until("there is a new one", || {
        let (daemons, parents) = (world.home.daemons(), world.home.parents());
        daemons.len() == 1 && daemons[0] != daemon && parents.len() == 1 && parents[0] != parent
    });
    let state = client(&world).wait_for_state(is_connected);
    assert_eq!(state.tunnels[0].id, tunnel.id);
    assert_eq!(world.master(), master);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
    assert_as_shown(&world);
}

#[test]
fn an_update_keeps_what_is_open() {
    let world = world(PUBLIC);
    let mut before = client(&world);
    let forward = world.forward(program("hello"));
    let port = server_port();
    let _first = Program::start(&world, "first", port);
    let exposed = open(&mut before, port, OpenTo::Anyone);
    let master = world.master();
    let started = Instant::now();
    Raw::connect(&world.home).hello(PROTOCOL, u64::MAX, true);
    before.wait_closed(ClosingReason::Handover);
    let mut client = client(&world);
    assert!(started.elapsed() < Duration::from_secs(5));
    let state = client.wait_for_state(|state| {
        is_connected(state) && who(&state.tunnels[1]) == WhoCanConnect::Anyone
    });
    let ids: Vec<_> = state.tunnels.iter().map(|tunnel| &tunnel.id).collect();
    assert_eq!(ids, [&forward.id, &exposed.id]);
    assert_eq!(look(&mut client, &exposed.id).status, TunnelStatus::Open);
    assert_eq!(world.master(), master);
    assert_as_shown(&world);
}

/// At any moment of opening and closing, also between two steps that no other test stops at.
#[test]
fn a_crash_at_any_moment_leaves_nothing_that_is_not_shown() {
    let at = |after: Duration, killed| {
        let world = world(PUBLIC);
        let mut client = client(&world);
        let stopping = open(&mut client, program("stopping"), OpenTo::Anyone);
        client.start("a", expose(program("a"), server_port(), OpenTo::Anyone));
        let tunnel_id = stopping.id;
        client.start("b", Action::Stop { tunnel_id });
        let local_port = free_port();
        let forward = Action::Forward {
            host_id: HOST.into(),
            server_port: program("c"),
            local_port,
        };
        client.start("c", forward);
        thread::sleep(after);
        crash(&world, killed);
        assert_as_shown(&world);
        // And later too, when all that was waiting has had its turn.
        thread::sleep(Duration::from_secs(1));
        assert_as_shown(&world);
    };
    thread::scope(|scope| {
        for part in 0..4 {
            scope.spawn(move || {
                for step in 0..4 {
                    let after = Duration::from_millis(60 * (step * 4 + part));
                    at(after, BOTH[part as usize % 2]);
                }
            });
        }
    });
}

fn mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn has_tunnels(world: &World) -> bool {
    !journal(world)["tunnels"].as_array().unwrap().is_empty()
}

/// Somebody has changed the rights of the folder. The daemon and its connection die after a stop.
#[test]
fn a_stop_counts_in_a_folder_that_cannot_be_written() {
    let world = world(PUBLIC);
    let mut client = client(&world);
    let tunnel = open(&mut client, program("hello"), OpenTo::Anyone);
    let folder = world.home.paths().state_dir;
    mode(&folder, 0o500);
    stop(&mut client, &tunnel);
    assert_eq!(ask(tunnel.server_port), None);
    let master = world.home.masters()[0];
    world.home.kill_daemon_and_parent();
    signal(master, "-KILL");
    wait_until("the connection is gone", || !is_running(master));
    mode(&folder, 0o700);
    // It would be on its way in the first state.
    assert_eq!(world.state().tunnels, []);
}

/// Not even the file in it.
#[test]
fn a_stop_that_is_not_remembered_says_so() {
    let world = world(PUBLIC);
    let mut client = client(&world);
    let tunnel = open(&mut client, program("hello"), OpenTo::Anyone);
    let folder = world.home.paths().state_dir;
    mode(&world.home.paths().session_file(), 0o400);
    mode(&folder, 0o500);
    let port = tunnel.local_port.to_string();
    let stop = world.home.fwd(&["stop", &port]).output().unwrap();
    let text = String::from_utf8(stop.stderr).unwrap();
    assert_eq!(stop.status.code(), Some(1), "{text}");
    let says = "fwd: Closed. But Forward Port cannot write to its state folder, so after a crash,";
    assert!(text.starts_with(says) && text.contains("Check"), "{text}");
    assert_eq!(ask(tunnel.server_port), None);
    client.wait_for_state(|state| state.tunnels.is_empty());
    assert!(has_tunnels(&world));
    // As soon as that works.
    mode(&folder, 0o700);
    wait_until("it is written", || !has_tunnels(&world));
}

/// The list from before must not stay.
#[test]
fn a_stop_counts_on_a_full_disk() {
    let world = world(PUBLIC);
    let mut client = client(&world);
    let tunnel = open(&mut client, program("hello"), OpenTo::Anyone);
    let daemon = world.home.daemons()[0].cast_signed();
    let limit = |size: libc::rlim_t| {
        let limit = libc::rlimit {
            rlim_cur: size,
            rlim_max: libc::RLIM_INFINITY,
        };
        let kind = libc::RLIMIT_FSIZE;
        // SAFETY: reads one valid limit and writes nothing.
        let result = unsafe { libc::prlimit(daemon, kind, &limit, std::ptr::null_mut()) };
        assert_eq!(result, 0);
    };
    let file = world.home.paths().session_file();
    assert!(file.exists());
    limit(0);
    stop(&mut client, &tunnel);
    assert!(!file.exists());
    limit(libc::RLIM_INFINITY);
    wait_until("it is written again", || file.exists());
    assert!(!has_tunnels(&world));
}

#[test]
fn nothing_opens_when_the_journal_cannot_be_written() {
    let world = World::new();
    let paths = world.home.paths();
    paths.make_state_dir().unwrap();
    // A folder with something in it can neither be replaced nor deleted.
    let file = paths.session_file();
    fs::create_dir_all(file.join("x")).unwrap();
    let mut client = client(&world);
    let forward = Action::Forward {
        host_id: HOST.into(),
        server_port: program("hello"),
        local_port: free_port(),
    };
    for action in [
        forward,
        expose(program("hello"), server_port(), OpenTo::Anyone),
    ] {
        let Outcome::Failed { error, ssh_text } = client.act("a", action) else {
            panic!("it is open")
        };
        let reason = Refusal::Other;
        let tunnel_id = None;
        assert_eq!(error, Error::Refused { reason, tunnel_id });
        assert!(format!("{ssh_text:?}").contains("session.json"));
        assert!(client.state.as_ref().unwrap().tunnels.is_empty());
        assert_as_shown(&world);
    }
    fs::remove_dir_all(&file).unwrap();
    forward_from_any_port(&mut client, HOST, program("hello"));
    assert_eq!(journal(&world)["tunnels"][0]["phase"], "open");
}
