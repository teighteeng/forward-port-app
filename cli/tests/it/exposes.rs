//! Ports of this machine on a server, through the real daemon and a throwaway sshd. Only on Linux,
//! for the `ss` that some tests change. The other scan tools are in `scan_tools`.
//!
//! With `GatewayPorts yes` a port really listens on every address of this machine, so whatever a
//! test exposes leads to a small server of its own, and only for as long as the test runs.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::{Action, OpenTo, ShownProgram};
use app::proto::reply::Error;
use app::proto::state::*;
use app::proto::{
    ActionId, Answer, ClientKind, ClientMessage, DaemonMessage, Label, Outcome, Prompt, Secret,
    State, TunnelId,
};
use app::ssh::master::Master;
use app::ssh::way::Way;

use crate::client::{Raw, is_done, signal, wait_until};
use crate::rig::{HOST, Rig, free_port, locked_key, write_private};
use crate::tunnels::{World, ask, host, is_running, program, start_with_ssh};

/// An expose needs up to five scans, one after the other.
pub const PATIENCE: Duration = Duration::from_secs(30);

pub const PUBLIC: &str = "GatewayPorts yes";

pub fn world(sshd_config: &str) -> World {
    World::with(Rig::start_with(sshd_config), |config| config)
}

/// A server whose `ss` does what the test says, see [`Tool::says`]. Until then it is the real one.
pub fn world_with_tool(sshd_config: &str) -> (World, Tool) {
    let world = world(&format!(
        "{sshd_config}\nForceCommand /usr/bin/env PATH=$HOME/bin:/usr/bin:/bin /bin/sh"
    ));
    let tool = Tool::new(world.rig.dir.join("home"));
    (world, tool)
}

pub struct Tool {
    pub folder: PathBuf,
}

impl Tool {
    pub fn new(folder: PathBuf) -> Tool {
        let tool = Tool { folder };
        let bin = tool.folder.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let script = format!(
            "#!/bin/sh\nreal() {{ PATH=/usr/sbin:/usr/bin:/sbin:/bin command ss \"$@\"; }}\n. {}\n",
            tool.folder.join("says").display()
        );
        write_private(&bin.join("ss"), &script);
        fs::set_permissions(bin.join("ss"), fs::Permissions::from_mode(0o700)).unwrap();
        tool.says("real \"$@\"");
        tool
    }

    /// Shell lines. `real` is the real tool.
    pub fn says(&self, script: &str) {
        let new = self.folder.join("says.new");
        write_private(&new, &format!("{script}\n"));
        fs::rename(new, self.folder.join("says")).unwrap();
    }
}

pub fn expose(local_port: u16, server_port: u16, open_to: OpenTo) -> Action {
    Action::Expose {
        host_id: HOST.into(),
        local_port,
        server_port,
        open_to,
        program: None,
    }
}

/// As `fwd` sends it, without the program that the user saw.
pub fn allow(tunnel_id: TunnelId) -> Action {
    Action::AllowAnyone {
        tunnel_id,
        program: None,
    }
}

/// A free one, and not among those that the system gives out by itself: there another test can get
/// it at the moment it is closed.
pub fn server_port() -> u16 {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    loop {
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let port = 20_000 + (std::process::id() * 97 + count) % 12_000;
        if TcpListener::bind(("0.0.0.0", port as u16)).is_ok() {
            return port as u16;
        }
    }
}

pub fn who(tunnel: &Tunnel) -> WhoCanConnect {
    match tunnel.direction {
        Direction::Expose {
            who_can_connect, ..
        } => who_can_connect,
        Direction::Forward => panic!("not an expose"),
    }
}

pub fn get<'a>(state: &'a State, id: &TunnelId) -> &'a Tunnel {
    state
        .tunnels
        .iter()
        .find(|tunnel| tunnel.id == *id)
        .unwrap()
}

pub fn failure(outcome: Outcome) -> Error {
    match outcome {
        Outcome::Failed { error, .. } => error,
        done => panic!("{done:?}"),
    }
}

fn is_server_port_taken(outcome: &Outcome) -> bool {
    matches!(
        outcome,
        Outcome::Failed {
            error: Error::Refused {
                reason: Refusal::ServerPortTaken { .. },
                ..
            },
            ..
        }
    )
}

/// The servers of all tests are this one machine. When another one gets the port of a probe right
/// after it is closed, it looks as if the probe was still open, and its connection ends.
pub fn is_port_of_probe_taken(outcome: &Outcome) -> bool {
    let error = Error::Refused {
        reason: Refusal::Other,
        tunnel_id: None,
    };
    matches!(outcome, Outcome::Failed { error: it, ssh_text } if *it == error && ssh_text.is_empty())
}

pub fn client(world: &World) -> Raw {
    world.ok(&["status"]);
    let client = Raw::join(&world.home);
    client.stream.set_read_timeout(Some(PATIENCE)).unwrap();
    client
}

/// At any free port of the server. Another test can take one meanwhile, then it is another one.
pub fn open(client: &mut Raw, local_port: u16, open_to: OpenTo) -> Tunnel {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    for _ in 0..5 {
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let action = expose(local_port, server_port(), open_to);
        match client.act(&format!("open{number}"), action) {
            Outcome::Done { tunnel_id, .. } => {
                return get(client.state.as_ref().unwrap(), &tunnel_id.unwrap()).clone();
            }
            outcome => {
                let is_free_again =
                    is_server_port_taken(&outcome) || is_port_of_probe_taken(&outcome);
                assert!(is_free_again, "{outcome:?}");
            }
        }
    }
    panic!("every free port was taken at once");
}

pub fn stop(client: &mut Raw, tunnel: &Tunnel) {
    let tunnel_id = tunnel.id.clone();
    let id = format!("stop-{}", tunnel_id.0);
    assert!(is_done(&client.act(&id, Action::Stop { tunnel_id })));
    let state = client.state.as_ref().unwrap();
    assert!(state.tunnels.iter().all(|other| other.id != tunnel.id));
}

/// The process that has this port open.
pub fn process_with_port(port: u16) -> u32 {
    let filter = format!("sport = :{port}");
    let ss = Command::new("ss")
        .args(["-ltnpH", &filter])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&ss.stdout).into_owned();
    let pid = text.split("pid=").nth(1).expect("the port is open");
    pid.split(',').next().unwrap().parse().unwrap()
}

/// The ports that the sshd of this world has open for tunnels.
pub fn open_ports(world: &World) -> Vec<u16> {
    let ps = Command::new("ps")
        .args(["-A", "-o", "pid=", "-o", "ppid=", "-o", "args="])
        .output()
        .unwrap();
    let config = format!("-f {}/sshd_config", world.rig.dir.display());
    let (mut parents, mut ours) = (BTreeMap::new(), vec![]);
    for line in String::from_utf8_lossy(&ps.stdout).lines() {
        let mut words = line.split_whitespace().map(|word| word.parse::<u32>());
        let (Some(Ok(pid)), Some(Ok(parent))) = (words.next(), words.next()) else {
            continue;
        };
        parents.insert(pid, parent);
        if line.contains("sshd ") && line.contains(&config) {
            ours.push(pid);
        }
    }
    assert!(!ours.is_empty(), "sshd is gone");
    let is_ours = |mut pid: u32| {
        while !ours.contains(&pid) {
            match parents.get(&pid) {
                Some(&parent) => pid = parent,
                None => return false,
            }
        }
        true
    };
    let ss = Command::new("ss").arg("-ltnp").output().unwrap();
    let ss = String::from_utf8_lossy(&ss.stdout).into_owned();
    let mut ports: Vec<u16> = (ss.lines())
        .filter(|line| {
            let mut pids = line.split("pid=").skip(1);
            pids.any(|text| is_ours(text.split(',').next().unwrap().parse().unwrap()))
        })
        .map(|line| {
            let address = line.split_whitespace().nth(3).unwrap();
            address.rsplit(':').next().unwrap().parse().unwrap()
        })
        .filter(|&port| port != world.rig.port)
        .collect();
    ports.dedup();
    ports
}

/// No probe, no port and no tunnel.
pub fn assert_nothing_left(world: &World) {
    // The server ends an ended connection by itself.
    wait_until("no port is left", || open_ports(world).is_empty());
    assert_eq!(world.state().tunnels, []);
}

pub const WOULD_OPEN: Error = Error::Closed {
    reason: ClosedReason::WouldOpenToAnyone,
    tunnel_id: None,
};

pub fn cannot_tell(cause: CannotTell) -> ClosedReason {
    ClosedReason::CannotTell { cause }
}

/// Every form of the server's own setting. What counts is what the server does.
#[test]
fn the_server_decides_who_can_connect() {
    for (setting, for_server_only, for_anyone) in [
        (
            "no",
            Some(WhoCanConnect::ServerOnly),
            WhoCanConnect::ServerOnly,
        ),
        (
            "clientspecified",
            Some(WhoCanConnect::ServerOnly),
            WhoCanConnect::Anyone,
        ),
        ("yes", None, WhoCanConnect::Anyone),
    ] {
        let world = world(&format!("GatewayPorts {setting}"));
        let mut client = client(&world);
        let port = program("hello");
        match for_server_only {
            Some(expected) => {
                let tunnel = open(&mut client, port, OpenTo::ServerOnly);
                assert_eq!(tunnel.status, TunnelStatus::Open);
                assert_eq!(who(&tunnel), expected, "{setting}");
                assert!(!tunnel.needs_look);
                assert_eq!(tunnel.answering, Answering::Yes);
                assert!(tunnel.program.is_some());
                assert_eq!(ask(tunnel.server_port).as_deref(), Some("hello"));
                assert_eq!(open_ports(&world), [tunnel.server_port]);
                let master = world.home.masters();
                stop(&mut client, &tunnel);
                // A stop that works leaves the connection alone.
                assert_eq!(world.home.masters(), master);
            }
            None => {
                let action = expose(port, server_port(), OpenTo::ServerOnly);
                assert_eq!(failure(client.act("no", action)), WOULD_OPEN);
            }
        }
        assert_nothing_left(&world);

        let tunnel = open(&mut client, port, OpenTo::Anyone);
        assert_eq!(who(&tunnel), for_anyone, "{setting}");
        assert_eq!(tunnel.needs_look, for_anyone == WhoCanConnect::Anyone);
        assert_eq!(ask(tunnel.server_port).as_deref(), Some("hello"));
        stop(&mut client, &tunnel);
        assert_nothing_left(&world);
    }
}

#[test]
fn a_command_opens_nothing_that_needs_a_warning() {
    let world = world(PUBLIC);
    let local = program("hello").to_string();
    let run = |args: &[&str]| {
        for _ in 0..5 {
            let server = server_port().to_string();
            let args = [&["expose", HOST, &local, &server][..], args].concat();
            let output = world.home.fwd(&args).output().unwrap();
            let text = String::from_utf8(output.stderr).unwrap();
            if !text.contains("in use") {
                let stdout = String::from_utf8(output.stdout).unwrap();
                return (output.status.code(), stdout, text, server);
            }
        }
        panic!("every free port was taken at once");
    };
    let (code, stdout, text, _) = run(&["--json"]);
    assert_eq!(code, Some(1));
    assert_eq!(failure(serde_json::from_str(&stdout).unwrap()), WOULD_OPEN);
    assert!(text.contains("--anyone --yes"), "{text}");
    assert_nothing_left(&world);

    let (code, stdout, text, server) = run(&["--anyone", "--yes"]);
    assert_eq!(code, Some(0), "{text}");
    let first = format!("fwd: opening port {server} on rig to anyone who can reach it, for ");
    let last = format!(" on port {local} of this machine\n");
    assert!(text.starts_with(&first) && text.ends_with(&last), "{text}");
    let line = format!("127.0.0.1:{local} <- rig:{server}  ");
    assert!(stdout.starts_with(&line), "{stdout}");
    assert!(stdout.ends_with("  open, to anyone\n"), "{stdout}");
    assert!(world.ok(&["status"]).contains(&stdout));
    assert_eq!(world.ok(&["stop", &local]), "stopped\n");
    assert_nothing_left(&world);
}

#[test]
fn a_server_that_forwards_nothing_says_no() {
    let world = world("AllowTcpForwarding no");
    let mut client = client(&world);
    for open_to in [OpenTo::ServerOnly, OpenTo::Anyone] {
        let outcome = client.act("a", expose(program("hello"), server_port(), open_to));
        let Outcome::Failed { error, ssh_text } = outcome else {
            panic!("{outcome:?}");
        };
        let expected = Error::Refused {
            reason: Refusal::ServerSaidNo,
            tunnel_id: None,
        };
        assert_eq!(error, expected);
        assert!(!ssh_text.is_empty());
    }
    assert_nothing_left(&world);
}

#[test]
fn without_a_scan_tool_nothing_is_ever_confirmed() {
    // Where nothing is, before the folders that the scan adds.
    let world = world("ForceCommand /usr/bin/env PATH=/nowhere /bin/sh");
    let mut client = client(&world);
    let port = program("hello");
    let action = expose(port, server_port(), OpenTo::ServerOnly);
    let reason = cannot_tell(CannotTell::NoScan);
    let closed = Error::Closed {
        reason,
        tunnel_id: None,
    };
    assert_eq!(failure(client.act("a", action)), closed);
    assert_nothing_left(&world);

    let tunnel = open(&mut client, port, OpenTo::Anyone);
    assert_eq!(tunnel.status, TunnelStatus::Open);
    assert_eq!(who(&tunnel), WhoCanConnect::NotConfirmed);
    assert!(tunnel.needs_look);
    assert_eq!(ask(tunnel.server_port).as_deref(), Some("hello"));
    // Nobody can tell whether the port is closed, so the whole connection has to go.
    let master = world.home.masters()[0];
    stop(&mut client, &tunnel);
    assert!(!is_running(master));
    assert_nothing_left(&world);
}

/// The probe is fine and the real port is not. Only a tool that lies makes a server do that.
#[test]
fn a_port_that_is_public_after_all_is_closed_at_once() {
    let (world, tool) = world_with_tool("GatewayPorts clientspecified");
    let mut client = client(&world);
    let (local, server) = (program("hello"), server_port());
    tool.says(&format!(
        "real \"$@\" | sed 's/127.0.0.1:{server} /0.0.0.0:{server} /'"
    ));
    // What the screens show meanwhile.
    let is = |state: &State, wanted| {
        let tunnel = state.tunnels.first();
        tunnel.is_some_and(|t| t.status == TunnelStatus::Checking && who(t) == wanted)
    };
    // Its probe can get a port that another test had a moment ago. Then the scan cannot tell, and
    // it ends before the real port opens.
    let mut tries = 0..3;
    let mut opens = || {
        client.start("a", expose(local, server, OpenTo::ServerOnly));
        client.wait_for_state(|state| is(state, WhoCanConnect::Nobody));
        loop {
            match client.read() {
                Some(DaemonMessage::State(state)) => {
                    let is_open = is(&state, WhoCanConnect::NotConfirmed);
                    client.state = Some(state);
                    if is_open {
                        return true;
                    }
                }
                Some(DaemonMessage::Reply { outcome, .. }) => {
                    let reason = ClosedReason::CannotTell {
                        cause: CannotTell::UnclearScan,
                    };
                    let tunnel_id = None;
                    assert_eq!(failure(outcome), Error::Closed { reason, tunnel_id });
                    return false;
                }
                other => panic!("{other:?}"),
            }
        }
    };
    assert!(tries.any(|_| opens()), "it never opened");
    let error = failure(client.wait_for("a"));
    let state = client.state.clone().unwrap();
    // It was open for a moment, so it stays in the list.
    let [tunnel] = &state.tunnels[..] else {
        panic!("{state:?}");
    };
    let reason = ClosedReason::OpenedToAnyone;
    let expected = Error::Closed {
        reason: reason.clone(),
        tunnel_id: Some(tunnel.id.clone()),
    };
    assert_eq!(error, expected);
    assert_eq!(tunnel.status, TunnelStatus::Closed { reason });
    assert_eq!(who(tunnel), WhoCanConnect::Nobody);
    assert!(tunnel.needs_look);
    assert!(open_ports(&world).is_empty());

    // Starting is no answer to the question. "Open to Anyone" is.
    let tunnel_id = tunnel.id.clone();
    let start = client.act("b", Action::Start { tunnel_id });
    assert_eq!(failure(start), Error::NotPossible);
    let tunnel_id = tunnel.id.clone();
    let allowed = client.act("c", allow(tunnel_id));
    assert!(is_done(&allowed), "{allowed:?}");
    let state = client.state.clone().unwrap();
    let Direction::Expose { asked_for, .. } = state.tunnels[0].direction else {
        panic!("{state:?}");
    };
    assert_eq!(asked_for, OpenTo::Anyone);
    assert_eq!(state.tunnels[0].status, TunnelStatus::Open);
    assert_eq!(who(&state.tunnels[0]), WhoCanConnect::Anyone);
    // Only for a closed one.
    let tunnel_id = tunnel.id.clone();
    let again = client.act("d", allow(tunnel_id));
    assert_eq!(failure(again), Error::NotPossible);

    // Asked again after a "no", the closed one makes room.
    let tunnel = state.tunnels[0].clone();
    stop(&mut client, &tunnel);
    for id in ["e", "f"] {
        let outcome = client.act(id, expose(local, server, OpenTo::ServerOnly));
        assert!(matches!(failure(outcome), Error::Closed { .. }));
        assert_eq!(client.state.as_ref().unwrap().tunnels.len(), 1);
    }
}

/// The scan of who can connect hangs. Waits until the port is open, for the action "a".
fn open_unconfirmed(world: &World, tool: &Tool, open_to: OpenTo) -> (Raw, Tunnel) {
    let mut client = client(world);
    let server = server_port();
    tool.says(&format!(
        "real -ltn | grep -q ':{server} ' && exec sleep 60; real \"$@\""
    ));
    client.start("a", expose(program("hello"), server, open_to));
    let state = client.wait_for_state(|state| {
        let tunnel = state.tunnels.first();
        tunnel.is_some_and(|tunnel| who(tunnel) == WhoCanConnect::NotConfirmed)
    });
    let tunnel = state.tunnels[0].clone();
    (client, tunnel)
}

#[test]
fn a_port_that_nobody_confirms_is_closed_after_ten_seconds() {
    let (world, tool) = world_with_tool("");
    let (mut client, _) = open_unconfirmed(&world, &tool, OpenTo::ServerOnly);
    let started = Instant::now();
    let error = failure(client.wait_for("a"));
    let took = started.elapsed().as_secs();
    assert!((9..20).contains(&took), "{took}");
    let tunnel = client.state.as_ref().unwrap().tunnels[0].clone();
    let reason = cannot_tell(CannotTell::UnclearScan);
    assert_eq!(
        tunnel.status,
        TunnelStatus::Closed {
            reason: reason.clone()
        }
    );
    let tunnel_id = Some(tunnel.id.clone());
    assert_eq!(error, Error::Closed { reason, tunnel_id });
    assert!(open_ports(&world).is_empty());
    stop(&mut client, &tunnel);
    assert_nothing_left(&world);
}

/// It does not run to its end. The scan does.
#[test]
fn a_port_that_nobody_has_confirmed_yet_can_be_stopped() {
    let (world, tool) = world_with_tool("");
    let (mut client, tunnel) = open_unconfirmed(&world, &tool, OpenTo::Anyone);
    let tunnel_id = tunnel.id;
    client.start("b", Action::Stop { tunnel_id });
    let cancelled = Error::LoginCancelled { timed_out: None };
    assert_eq!(failure(client.wait_for("a")), cancelled);
    assert!(is_done(&client.wait_for("b")));
    assert_nothing_left(&world);
}

/// Only the newest scan of an open port counts, and only what it really shows.
#[test]
fn a_scan_that_cannot_tell_is_never_server_only() {
    let (world, tool) = world_with_tool("");
    let mut client = client(&world);
    let tunnel = open(&mut client, program("hello"), OpenTo::ServerOnly);
    let mut look = |script: &str| {
        tool.says(script);
        let host_id = Some(HOST.into());
        assert!(is_done(&client.act("scan", Action::Scan { host_id })));
        let state = client.state.clone().unwrap();
        let shown = match &host(&state, HOST).scan {
            Scan::Done { ports, .. } => ports.iter().any(|row| row.port == tunnel.server_port),
            _ => false,
        };
        // It is a tunnel and not a program of the server.
        assert!(!shown);
        who(get(&state, &tunnel.id))
    };
    let port = tunnel.server_port;
    let real = "real \"$@\"";
    assert_eq!(look(real), WhoCanConnect::ServerOnly);
    for unclear in ["exit 1", "exit 0", &format!("{real} | grep -v ':{port} '")] {
        assert_eq!(look(unclear), WhoCanConnect::NotConfirmed, "{unclear}");
        assert_eq!(look(real), WhoCanConnect::ServerOnly);
    }
}

/// The server never changes where our port listens, so a new address is another program. Here it
/// has one of the machine itself, which the tool shows as a public one.
#[test]
fn another_program_with_the_same_port_is_not_our_port() {
    let (world, tool) = world_with_tool("");
    let mut client = client(&world);
    let tunnel = open(&mut client, program("hello"), OpenTo::ServerOnly);
    let port = tunnel.server_port;
    let other = TcpListener::bind(("127.0.0.2", port)).unwrap();
    let _connection = TcpStream::connect(("127.0.0.2", port)).unwrap();
    let real = format!("real \"$@\" | sed 's/127.0.0.2:{port} /192.0.2.7:{port} /'");
    let look = |client: &mut Raw, script: &str| {
        tool.says(script);
        let host_id = Some(HOST.into());
        assert!(is_done(&client.act("scan", Action::Scan { host_id })));
        let state = client.state.clone().unwrap();
        let Scan::Done { ports, .. } = &host(&state, HOST).scan else {
            panic!("{state:?}");
        };
        let mut rows = ports.iter().filter(|row| row.port == port);
        let row = rows.next().expect("the other program is in the list");
        assert_eq!(row.addresses, ["192.0.2.7".into()]);
        assert!(row.program.is_some() && rows.next().is_none());
        who(get(&state, &tunnel.id))
    };
    assert_eq!(look(&mut client, &real), WhoCanConnect::ServerOnly);
    // Only the other one is left, or one of our two addresses is not.
    for ours in ["\\(127.0.0.1\\|\\[::1\\]\\)", "\\[::1\\]"] {
        let gone = format!("{real} | grep -v ' {ours}:{port} '");
        assert_eq!(look(&mut client, &gone), WhoCanConnect::NotConfirmed);
        assert_eq!(look(&mut client, &real), WhoCanConnect::ServerOnly);
    }
    // And a stop looks only at ours.
    let master = world.home.masters();
    stop(&mut client, &tunnel);
    assert_eq!(world.home.masters(), master);
    assert_eq!(ask(port), None);
    drop(other);
}

/// It saw the server before the port was open, and arrives later.
#[test]
fn a_scan_from_before_says_nothing_about_the_port() {
    let (world, tool) = world_with_tool("");
    let mut client = client(&world);
    let host_id = HOST.into();
    assert!(is_done(&client.act("a", Action::Connect { host_id })));
    let scan = |client: &mut Raw, id: &str| {
        let host_id = Some(HOST.into());
        client.start(id, Action::Scan { host_id });
    };
    // The one that comes with the connection.
    scan(&mut client, "b");
    assert!(is_done(&client.wait_for("b")));
    // A scan ends after 10 seconds, whatever the tool does. On a busy machine that can be before
    // the port is open, and then it is no scan from before that arrives later.
    for attempt in 0..5 {
        let folder = world.rig.dir.join(format!("old{attempt}"));
        let (old, wait) = (folder.display(), folder.with_extension("done"));
        let wait_file = wait.display();
        tool.says(&format!(
            "mkdir {old} 2>/dev/null || {{ real \"$@\"; exit; }}
real \"$@\" >{old}/rows
until [ -e {wait_file} ] || [ ! -e \"$HOME\" ]; do sleep 0.1; done
cat {old}/rows"
        ));
        let old = format!("old{attempt}");
        scan(&mut client, &old);
        let started = Instant::now();
        while !folder.join("rows").exists() {
            assert!(started.elapsed() < PATIENCE, "no scan");
            thread::sleep(Duration::from_millis(20));
        }
        let action = expose(program("hello"), server_port(), OpenTo::ServerOnly);
        client.start(&format!("open{attempt}"), action);
        let mut was_late = true;
        let outcome = loop {
            match client.read() {
                Some(DaemonMessage::State(state)) => client.state = Some(state),
                Some(DaemonMessage::Reply { id, .. }) if id == old.as_str().into() => {
                    was_late = false;
                }
                Some(DaemonMessage::Reply { outcome, .. }) => break outcome,
                other => panic!("no reply: {other:?}"),
            }
        };
        fs::write(&wait, "").unwrap();
        if was_late {
            // It answers the action, and the state came first.
            assert!(is_done(&client.wait_for(&old)));
        }
        let Outcome::Done { tunnel_id, .. } = outcome else {
            let is_free_again = is_server_port_taken(&outcome) || is_port_of_probe_taken(&outcome);
            assert!(is_free_again, "{outcome:?}");
            continue;
        };
        let tunnel = get(client.state.as_ref().unwrap(), &tunnel_id.unwrap()).clone();
        if was_late {
            assert_eq!(who(&tunnel), WhoCanConnect::ServerOnly);
            return;
        }
        stop(&mut client, &tunnel);
    }
    panic!("the port was never open within the 10 seconds of a scan");
}

#[test]
fn a_port_of_the_server_that_is_taken_is_never_shared() {
    let world = world("");
    let mut client = client(&world);
    let local = program("hello");
    // sshd would open the free one of the two and say that all is well.
    for address in ["127.0.0.1:0", "[::1]:0"] {
        let Ok(listener) = TcpListener::bind(address) else {
            continue;
        };
        let server = listener.local_addr().unwrap().port();
        let outcome = client.act(address, expose(local, server, OpenTo::ServerOnly));
        let Error::Refused {
            reason: Refusal::ServerPortTaken { used_by },
            tunnel_id: None,
        } = failure(outcome)
        else {
            panic!("{address}");
        };
        assert!(matches!(used_by, PortUser::Program { name: Some(_) }));
        assert_nothing_left(&world);
    }
    let tunnel = open(&mut client, local, OpenTo::ServerOnly);
    let again = expose(program("other"), tunnel.server_port, OpenTo::ServerOnly);
    let reason = Refusal::ServerPortTaken {
        used_by: PortUser::Tunnel {
            tunnel_id: tunnel.id.clone(),
        },
    };
    let taken = Error::Refused {
        reason,
        tunnel_id: None,
    };
    assert_eq!(failure(client.act("again", again)), taken);
    let local = local.to_string();
    let output = world
        .home
        .fwd(&["expose", HOST, &local, &tunnel.server_port.to_string()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(text.contains("in use by a tunnel to rig"), "{text}");
}

#[test]
fn a_low_port_of_the_server_needs_root() {
    let first = fs::read_to_string("/proc/sys/net/ipv4/ip_unprivileged_port_start");
    if first.is_ok_and(|first| first.trim() != "1024") || crate::rig::user() == "root" {
        return;
    }
    let world = world("");
    let mut client = client(&world);
    let outcome = client.act("a", expose(program("hello"), 81, OpenTo::ServerOnly));
    let expected = Error::Refused {
        reason: Refusal::ServerPortNeedsRoot,
        tunnel_id: None,
    };
    assert_eq!(failure(outcome), expected);
    assert_nothing_left(&world);
}

/// Accepts one connection and keeps it.
pub fn patient_program() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.write_all(b"x").unwrap();
        let _ = stream.read_to_end(&mut Vec::new());
    });
    port
}

/// Everything in the list is open again, with the same ids, on a new connection.
fn come_back(client: &mut Raw, wanted: &[(&Tunnel, &str)]) {
    let state = client.wait_for_state(|state| {
        let mut tunnels = state.tunnels.iter();
        tunnels.all(|tunnel| tunnel.status == TunnelStatus::Open)
    });
    assert_eq!(state.tunnels.len(), wanted.len());
    for (tunnel, says) in wanted {
        let now = get(&state, &tunnel.id);
        let port = match now.direction {
            Direction::Forward => now.local_port,
            Direction::Expose { .. } => {
                assert_eq!(who(now), WhoCanConnect::ServerOnly);
                now.server_port
            }
        };
        assert_eq!(ask(port).as_deref(), Some(*says));
    }
}

/// ssh closes the port and says that all is well, and the connection goes on.
#[test]
fn a_stop_ends_a_connection_that_is_still_open() {
    let world = world("");
    let mut client = client(&world);
    let forward = world.forward(program("forwarded"));
    let other = open(&mut client, program("other"), OpenTo::ServerOnly);
    let used = open(&mut client, patient_program(), OpenTo::ServerOnly);
    let mut stream = TcpStream::connect(("127.0.0.1", used.server_port)).unwrap();
    stream.read_exact(&mut [0]).unwrap();
    let master = world.home.masters()[0];

    stop(&mut client, &used);
    assert!(!is_running(master));
    let limit = Some(Duration::from_secs(5));
    stream.set_read_timeout(limit).unwrap();
    assert!(matches!(stream.read(&mut [0]), Ok(0) | Err(_)));
    assert!(TcpStream::connect(("127.0.0.1", used.server_port)).is_err());
    come_back(&mut client, &[(&forward, "forwarded"), (&other, "other")]);
}

/// Either ssh complains, with exit code 0, or the scan still shows the port.
#[test]
fn a_stop_that_nothing_confirms_closes_the_whole_connection() {
    let (world, tool) = world_with_tool("");
    let mut client = client(&world);
    let other = open(&mut client, program("other"), OpenTo::ServerOnly);
    for case in 0..2 {
        let local = program("hello");
        let tunnel = open(&mut client, local, OpenTo::ServerOnly);
        let master = world.home.masters()[0];
        let port = tunnel.server_port;
        if case == 0 {
            let folder = fs::read_dir(world.home.paths().state_dir.join("s"));
            let socket = folder.unwrap().next().unwrap().unwrap().path();
            let spec = format!("localhost:{port}:127.0.0.1:{local}");
            let cancelled = app::ssh::control(&socket)
                .args(["-O", "cancel", "-R", &spec, "--", "x"])
                .output()
                .unwrap();
            assert!(cancelled.stderr.is_empty(), "{cancelled:?}");
        } else {
            tool.says(&format!(
                "case \"$*\" in *{port}*) echo LISTEN 0 5 127.0.0.1:{port} x;; *) real \"$@\";; esac"
            ));
        }
        stop(&mut client, &tunnel);
        assert!(!is_running(master));
        come_back(&mut client, &[(&other, "other")]);
    }
}

/// Until the reply to this action, with all others on the way. All of them have to be done.
fn read_until(client: &mut Raw, done: &mut Vec<ActionId>, wanted: &str) {
    while !done.contains(&wanted.into()) {
        match client.read() {
            Some(DaemonMessage::State(state)) => client.state = Some(state),
            Some(DaemonMessage::Reply { id, outcome }) => {
                assert!(is_done(&outcome), "{id:?} {outcome:?}");
                done.push(id);
            }
            other => panic!("not the reply to {wanted}: {other:?}"),
        }
    }
}

/// The jobs of a connection run one after the other, and here each scan takes its time.
#[test]
fn a_public_port_closes_at_once_while_another_one_opens() {
    let (world, tool) = world_with_tool(PUBLIC);
    let mut client = client(&world);
    let port = server_port();
    let first = Program::start(&world, "first", port);
    let stopped = open(&mut client, program("stopped"), OpenTo::Anyone);
    let changed = open(&mut client, port, OpenTo::Anyone);
    let limit = Duration::from_secs(2);
    let answers = |tunnel: &Tunnel| ask(tunnel.server_port).is_some_and(|text| !text.is_empty());

    let master = world.home.masters();
    let is_slow = world.rig.dir.join("slow");
    tool.says(&format!(
        "echo >>{}; sleep 5; real \"$@\"",
        is_slow.display()
    ));
    client.start("b", expose(program("b"), server_port(), OpenTo::Anyone));
    let started = Instant::now();
    while !is_slow.exists() {
        assert!(started.elapsed() < PATIENCE, "no scan");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(answers(&stopped) && answers(&changed));
    let tunnel_id = stopped.id.clone();
    let started = Instant::now();
    client.start("c", Action::Stop { tunnel_id });
    while answers(&stopped) {
        assert!(started.elapsed() < limit, "still open after a stop");
        thread::sleep(Duration::from_millis(20));
    }

    // The same when the daemon closes one by itself.
    drop(first);
    let _second = Program::start(&world, "second", port);
    // It sees the change before it answers.
    client.start("d", Action::Scan { host_id: None });
    let mut done = vec![];
    read_until(&mut client, &mut done, "d");
    let started = Instant::now();
    while answers(&changed) {
        assert!(started.elapsed() < limit, "still open for another program");
        thread::sleep(Duration::from_millis(20));
    }
    // Nothing above waited for the other one.
    assert!(!done.contains(&"b".into()));

    tool.says("real \"$@\"");
    read_until(&mut client, &mut done, "b");
    read_until(&mut client, &mut done, "c");
    // Both were closed for certain, so the connection is still the same.
    client.wait_for_state(|state| {
        let is = |status, tunnel: &Tunnel| tunnel.status == status;
        let changed = TunnelStatus::Closed {
            reason: ClosedReason::ProgramChanged,
        };
        // In the order in which they were made.
        matches!(&state.tunnels[..], [one, two] if is(changed, one) && is(TunnelStatus::Open, two))
    });
    assert_eq!(world.home.masters(), master);
}

/// Its tool runs and shows only the heading, as where the kernel does not let it look.
#[test]
fn a_scan_that_sees_nothing_does_not_prove_that_a_port_is_closed() {
    let (world, tool) = world_with_tool("");
    tool.says("real \"$@\" | head -n 1");
    let mut client = client(&world);
    let tunnel = open(&mut client, patient_program(), OpenTo::Anyone);
    assert_eq!(who(&tunnel), WhoCanConnect::NotConfirmed);
    let mut stream = TcpStream::connect(("127.0.0.1", tunnel.server_port)).unwrap();
    stream.read_exact(&mut [0]).unwrap();
    let master = world.home.masters()[0];
    stop(&mut client, &tunnel);
    assert!(!is_running(master));
    let limit = Some(Duration::from_secs(5));
    stream.set_read_timeout(limit).unwrap();
    assert!(matches!(stream.read(&mut [0]), Ok(0) | Err(_)));
    assert_nothing_left(&world);
}

/// See [`Program`].
#[test]
#[ignore = "a program for other tests, which start it with its port"]
fn listens_as_another_program() {
    let Ok(port) = std::env::var("FWD_TEST_LISTEN_ON") else {
        return;
    };
    let listener = TcpListener::bind(("127.0.0.1", port.parse().unwrap())).unwrap();
    let name = std::env::args().next().unwrap();
    let name = name.rsplit('/').next().unwrap();
    for stream in listener.incoming() {
        let _ = stream.and_then(|mut stream| stream.write_all(name.as_bytes()));
    }
}

/// This test program under another name, listening on a port.
pub struct Program(Child);

impl Program {
    pub fn start(world: &World, name: &str, port: u16) -> Program {
        let path = world.rig.dir.join(name);
        if !path.exists() {
            symlink(std::env::current_exe().unwrap(), &path).unwrap();
        }
        let child = Command::new(path)
            .args([
                "--ignored",
                "--exact",
                "exposes::listens_as_another_program",
            ])
            .env("FWD_TEST_LISTEN_ON", port.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let program = Program(child);
        // It is this whole test program, and with many of them at once it starts slowly.
        let started = Instant::now();
        while ask(port).as_deref() != Some(name) {
            assert!(started.elapsed() < PATIENCE, "{name} does not listen");
            thread::sleep(Duration::from_millis(20));
        }
        program
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn look(client: &mut Raw, id: &TunnelId) -> Tunnel {
    let scan = Action::Scan { host_id: None };
    assert!(is_done(&client.act("look", scan)));
    get(client.state.as_ref().unwrap(), id).clone()
}

pub fn named(name: &str) -> Option<Label> {
    Some(Label::new(name))
}

#[test]
fn another_program_closes_a_port_that_is_open_to_anyone() {
    let world = world(PUBLIC);
    let mut client = client(&world);
    let port = server_port();
    let first = Program::start(&world, "first", port);
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    assert_eq!(tunnel.program, named("first"));

    // Another process of the same program is no change.
    drop(first);
    let stopped = look(&mut client, &tunnel.id);
    assert_eq!(stopped.status, TunnelStatus::Open);
    assert_eq!(stopped.answering, Answering::No);
    assert_eq!(who(&stopped), WhoCanConnect::Anyone);
    let first = Program::start(&world, "first", port);
    let back = look(&mut client, &tunnel.id);
    assert_eq!(back.status, TunnelStatus::Open);
    assert_eq!((back.program, back.program_before), (named("first"), None));

    drop(first);
    let second = Program::start(&world, "second", port);
    look(&mut client, &tunnel.id);
    let changed = TunnelStatus::Closed {
        reason: ClosedReason::ProgramChanged,
    };
    let state = client.wait_for_state(|state| state.tunnels[0].status == changed);
    let closed = &state.tunnels[0];
    assert_eq!(closed.program, named("second"));
    assert_eq!(closed.program_before, named("first"));
    assert_eq!(who(closed), WhoCanConnect::Nobody);
    assert!(open_ports(&world).is_empty());

    // The user agrees to this one.
    let tunnel_id = tunnel.id.clone();
    assert!(is_done(&client.act("a", allow(tunnel_id))));
    let open = client.state.as_ref().unwrap().tunnels[0].clone();
    assert_eq!((open.program, open.program_before), (named("second"), None));
    assert_eq!(ask(tunnel.server_port).as_deref(), Some("second"));

    // Yet another one comes between the question and the click. The user saw the second one.
    drop(second);
    let third = Program::start(&world, "third", port);
    look(&mut client, &tunnel.id);
    client.wait_for_state(|state| state.tunnels[0].status == changed);
    drop(third);
    let second = Program::start(&world, "second", port);
    let again = |client: &mut Raw, id| {
        let tunnel_id = tunnel.id.clone();
        client.act(id, allow(tunnel_id))
    };
    let asked_again = Error::Closed {
        reason: ClosedReason::ProgramChanged,
        tunnel_id: Some(tunnel.id.clone()),
    };
    assert_eq!(failure(again(&mut client, "c")), asked_again);
    let closed = client.state.as_ref().unwrap().tunnels[0].clone();
    assert_eq!(closed.status, changed);
    assert_eq!(closed.program, named("second"));
    assert_eq!(closed.program_before, named("third"));
    assert!(open_ports(&world).is_empty());
    assert!(is_done(&again(&mut client, "d")));

    // While the connection is gone, nobody looks. So it is checked before the port opens again.
    signal(world.home.masters()[0], "-KILL");
    client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Reconnecting);
    drop(second);
    let _third = Program::start(&world, "third", port);
    let state = client.wait_for_state(|state| state.tunnels[0].status == changed);
    let closed = &state.tunnels[0];
    assert_eq!(closed.program, named("third"));
    assert_eq!(closed.program_before, named("second"));
    assert!(open_ports(&world).is_empty());
}

/// The yes was for the program that the user saw, and no scan has seen the other one yet.
#[test]
fn a_yes_with_a_program_opens_the_port_for_no_other_one() {
    let world = world(PUBLIC);
    let mut client = client(&world);
    let settings = Action::ChangeSettings {
        scan_every_seconds: Some(3600),
        auto_reconnect: None,
    };
    assert!(is_done(&client.act("s", settings)));
    let port = server_port();
    let server = server_port();
    let shown = |name: Option<&str>| {
        let name = name.map(Label::new);
        Some(ShownProgram { name })
    };
    let to_anyone = |program| Action::Expose {
        host_id: HOST.into(),
        local_port: port,
        server_port: server,
        open_to: OpenTo::Anyone,
        program,
    };
    let changed = |tunnel_id| Error::Closed {
        reason: ClosedReason::ProgramChanged,
        tunnel_id,
    };
    let here = |state: &State| {
        let Scan::Done { ports, .. } = &state.local_scan else {
            return None;
        };
        ports.iter().find(|row| row.port == port)?.program.clone()
    };

    let alpha = Program::start(&world, "alpha", port);
    assert!(is_done(&client.act("a", Action::Scan { host_id: None })));
    drop(alpha);
    let beta = Program::start(&world, "beta", port);
    for (id, name) in [("b", Some("alpha")), ("c", None)] {
        let outcome = client.act(id, to_anyone(shown(name)));
        assert_eq!(failure(outcome), changed(None), "{name:?}");
        assert!(client.state.as_ref().unwrap().tunnels.is_empty());
        assert!(open_ports(&world).is_empty());
        // Nobody has to wait an hour to see who it is.
        client.wait_for_state(|state| here(state) == named("beta"));
    }
    assert!(is_done(&client.act("d", to_anyone(shown(Some("beta"))))));
    let tunnel = client.state.as_ref().unwrap().tunnels[0].clone();
    assert_eq!(tunnel.program, named("beta"));

    // The same for one that was closed.
    let id = Some(tunnel.id.clone());
    drop(beta);
    let gamma = Program::start(&world, "gamma", port);
    look(&mut client, &tunnel.id);
    let is_closed = |state: &State| {
        let reason = ClosedReason::ProgramChanged;
        state.tunnels[0].status == TunnelStatus::Closed { reason }
    };
    client.wait_for_state(is_closed);
    let allow = |program| Action::AllowAnyone {
        tunnel_id: tunnel.id.clone(),
        program,
    };
    // The client had an older state.
    let outcome = client.act("e", allow(shown(Some("beta"))));
    assert_eq!(failure(outcome), changed(id.clone()));
    drop(gamma);
    let _delta = Program::start(&world, "delta", port);
    let outcome = client.act("f", allow(shown(Some("gamma"))));
    assert_eq!(failure(outcome), changed(id));
    let closed = client.wait_for_state(is_closed).tunnels[0].clone();
    assert_eq!(closed.program, named("delta"));
    assert!(open_ports(&world).is_empty());
    assert!(is_done(&client.act("g", allow(shown(Some("delta"))))));
    assert_eq!(ask(server).as_deref(), Some("delta"));
}

/// Nobody new can reach it, so it stays, and the change is shown.
#[test]
fn another_program_behind_a_server_only_port_is_shown() {
    let world = world("");
    let mut client = client(&world);
    let port = server_port();
    // The first program can also come after the port is open.
    let tunnel = open(&mut client, port, OpenTo::ServerOnly);
    assert_eq!(tunnel.answering, Answering::No);
    let first = Program::start(&world, "first", port);
    let now = look(&mut client, &tunnel.id);
    assert_eq!((now.program, now.program_before), (named("first"), None));
    drop(first);
    let second = Program::start(&world, "second", port);
    let now = look(&mut client, &tunnel.id);
    assert_eq!(now.status, TunnelStatus::Open);
    assert_eq!(now.program, named("second"));
    assert_eq!(now.program_before, named("first"));
    assert_eq!(ask(tunnel.server_port).as_deref(), Some("second"));
    drop(second);
    let _first = Program::start(&world, "first", port);
    let now = look(&mut client, &tunnel.id);
    assert_eq!((now.program, now.program_before), (named("first"), None));
}

/// As for a program of another user: only that the port was free in between is a sign.
#[test]
fn a_program_without_a_name_counts_as_another_one_when_it_comes_back() {
    let world = world(PUBLIC);
    let here = Tool::new(world.home.dir.join("tool"));
    let nameless = "real \"$@\" | sed 's/users:.*//'";
    here.says(nameless);
    let path = format!("{}:/usr/bin:/bin", here.folder.join("bin").display());
    let started = world.home.fwd(&["status"]).env("PATH", path).status();
    assert!(started.unwrap().success());
    let mut client = Raw::join(&world.home);
    let port = server_port();
    let first = Program::start(&world, "first", port);
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    assert_eq!(tunnel.program, None);
    assert_eq!(tunnel.answering, Answering::Yes);
    let same = look(&mut client, &tunnel.id);
    assert_eq!(same.status, TunnelStatus::Open);
    drop(first);
    assert_eq!(look(&mut client, &tunnel.id).answering, Answering::No);
    let _first = Program::start(&world, "first", port);
    look(&mut client, &tunnel.id);
    let changed = TunnelStatus::Closed {
        reason: ClosedReason::ProgramChanged,
    };
    client.wait_for_state(|state| state.tunnels[0].status == changed);

    // One scan without a name, right when a program starts, is no change.
    here.says("real \"$@\"");
    let tunnel_id = tunnel.id.clone();
    assert!(is_done(&client.act("a", allow(tunnel_id))));
    let once = here.folder.join("once");
    let once = once.display();
    here.says(&format!(
        "[ -e {once} ] || {{ touch {once}; {nameless}; exit; }}; real \"$@\""
    ));
    look(&mut client, &tunnel.id);
    let after = look(&mut client, &tunnel.id);
    assert_eq!(after.status, TunnelStatus::Open);
    assert_eq!(after.program, named("first"));
}

/// Its key has a passphrase, so ssh asks once.
pub fn world_that_asks() -> World {
    let rig = Rig::start();
    let key = rig.dir.join("locked");
    locked_key(&key, "secret");
    let public = fs::read(key.with_extension("pub")).unwrap();
    fs::write(rig.dir.join("authorized_keys"), public).unwrap();
    World::with(rig, |config| config.replace("/client_key", "/locked"))
}

pub fn prompt(client: &mut Raw) -> Prompt {
    loop {
        match client.read() {
            Some(DaemonMessage::State(state)) => client.state = Some(state),
            Some(DaemonMessage::Prompt(prompt)) => return prompt,
            other => panic!("not a question: {other:?}"),
        }
    }
}

#[test]
fn an_expose_that_needs_a_login_asks_its_own_client_only() {
    let world = world_that_asks();
    world.ok(&["status"]);
    let mut menu = Raw::join_as(&world.home, ClientKind::MenuBar);
    let mut tui = Raw::join_as(&world.home, ClientKind::Tui);
    let action = || expose(program("hello"), server_port(), OpenTo::ServerOnly);

    // Cancelled.
    tui.start("a", action());
    let question = prompt(&mut tui);
    assert_eq!(question.action_id, "a".into());
    let answer = Answer::Cancel;
    let prompt_id = question.id;
    tui.send(&ClientMessage::Answer { prompt_id, answer });
    let cancelled = Error::LoginCancelled { timed_out: None };
    assert_eq!(failure(tui.wait_for("a")), cancelled);
    assert_nothing_left(&world);
    assert!(world.home.masters().is_empty());

    // The client leaves. The other one never gets a question: it would fail to read here.
    tui.start("b", action());
    prompt(&mut tui);
    menu.wait_for_state(|state| state.tunnels.len() == 1);
    let error = failure(menu.act("m", action()));
    assert!(matches!(error, Error::LoginElsewhere { .. }), "{error:?}");
    drop(tui);
    menu.wait_for_state(|state| state.tunnels.is_empty());
    wait_until("ssh is gone", || world.home.masters().is_empty());
    assert_nothing_left(&world);

    // A command is never asked.
    let local = program("hello").to_string();
    let output = world.home.fwd(&["expose", HOST, &local]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(text.contains("needs a login"), "{text}");
    assert_nothing_left(&world);

    // It works, and only then something opens.
    menu.start("c", action());
    let question = prompt(&mut menu);
    assert!(open_ports(&world).is_empty());
    let state = menu.state.clone().unwrap();
    assert_eq!(state.tunnels[0].status, TunnelStatus::Opening);
    let text = Secret::new("secret".into());
    let (prompt_id, answer) = (question.id, Answer::Text { text });
    menu.send(&ClientMessage::Answer { prompt_id, answer });
    let outcome = menu.wait_for("c");
    if !is_server_port_taken(&outcome) {
        assert!(is_done(&outcome), "{outcome:?}");
        let tunnel = menu.state.as_ref().unwrap().tunnels[0].clone();
        assert_eq!(ask(tunnel.server_port).as_deref(), Some("hello"));
    }
}

/// The connection ends while the probe is open.
#[test]
fn a_connection_that_drops_takes_the_probe_along() {
    let (world, tool) = world_with_tool("");
    let mut client = client(&world);
    let probed = world.rig.dir.join("probed");
    // Two scans start with the connection: before the probe, and for the list of ports.
    let count = world.rig.dir.join("count");
    let (probed_file, count) = (probed.display(), count.display());
    tool.says(&format!(
        "echo >>{count}
[ $(wc -l <{count}) -ge 3 ] && {{ touch {probed_file}; exec sleep 9; }}
real \"$@\""
    ));
    let server = server_port();
    client.start("a", expose(program("hello"), server, OpenTo::Anyone));
    // Three scans on a busy machine need their time.
    let started = Instant::now();
    while !probed.exists() {
        assert!(started.elapsed() < PATIENCE, "no probe");
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(open_ports(&world).len(), 1);
    signal(world.home.masters()[0], "-KILL");
    let error = failure(client.wait_for("a"));
    // The thread that opens the port can notice it before the one that watches the connection.
    let other = Error::Refused {
        reason: Refusal::Other,
        tunnel_id: None,
    };
    let is_right = matches!(error, Error::NotConnected { .. }) || error == other;
    assert!(is_right, "{error:?}");
    // The next connection is made at once, and nothing of the old one opens there.
    tool.says("real \"$@\"");
    let host_id = HOST.into();
    assert!(is_done(&client.act("b", Action::Connect { host_id })));
    thread::sleep(Duration::from_millis(500));
    assert_nothing_left(&world);
}

#[test]
fn an_old_connection_never_talks_to_the_new_one() {
    let rig = Rig::start();
    let paths = rig.paths();
    paths.make_state_dir().unwrap();
    let start = || {
        let master = Master::new(&paths, HOST);
        assert_eq!(master.start(&Way::default(), || {}), Ok(()));
        master
    };
    let old = start();
    let check = |master: &Master| {
        let output = master.control(&["-O", "check"]);
        output.is_ok_and(|output| output.status.success())
    };
    assert!(check(&old));
    old.make_room();
    let new = start();
    assert!(check(&new));
    assert!(!check(&old));
    assert!(old.control_server(&["-O", "check"]).is_err());
    new.close();
}

#[test]
fn a_host_that_is_removed_takes_its_tunnels_along() {
    let world = world("");
    let mut client = client(&world);
    let key_file = world.rig.dir.join("client_key");
    let known = fs::read_to_string(world.rig.dir.join("known_hosts")).unwrap();
    let added = Action::AddHost {
        name: "added".into(),
        address: "127.0.0.1".into(),
        port: world.rig.port,
        user: crate::rig::user(),
        key_file: Some(key_file.to_str().unwrap().into()),
        jump_host: None,
    };
    assert!(!known.is_empty());
    assert!(is_done(&client.act("a", added)));
    // It has no known host key, so it cannot connect. The tunnel that nobody can start stays.
    let kept = open(&mut client, program("hello"), OpenTo::ServerOnly);
    let action = Action::Expose {
        host_id: "added".into(),
        local_port: 4000,
        server_port: 4000,
        open_to: OpenTo::ServerOnly,
        program: None,
    };
    assert!(matches!(client.act("b", action), Outcome::Failed { .. }));
    let host_id = "added".into();
    assert!(is_done(&client.act("c", Action::RemoveHost { host_id })));
    let state = client.state.clone().unwrap();
    assert_eq!(state.tunnels.len(), 1);
    assert_eq!(state.tunnels[0].id, kept.id);
}

/// What the terminal screen shows of a tunnel that another client has made.
#[test]
fn the_terminal_screen_shows_who_can_connect() {
    let world = world("GatewayPorts clientspecified");
    let mut client = client(&world);
    let local = program("hello");
    let private = open(&mut client, local, OpenTo::ServerOnly);
    let public = open(&mut client, local, OpenTo::Anyone);
    let mut screen = crate::tui::Screen::new(client.state.clone().unwrap());
    screen.keys("enter");
    let text = screen.text();
    let row = |tunnel: &Tunnel| {
        let (left, right) = (format!("{local} "), format!("<- {}", tunnel.server_port));
        let mut lines = text.lines();
        let line = lines.find(|line| line.contains(&left) && line.contains(&right));
        line.unwrap_or_else(|| panic!("{text}")).to_string()
    };
    assert!(row(&private).contains("server only  listening"), "{text}");
    assert!(row(&public).contains("! anyone     listening"), "{text}");
}

/// The short `ssh -O forward` is killed when the connection has already done what it asked for. So
/// that is no "no" of the server: the port has to go, and with it the whole connection.
#[test]
fn a_port_with_an_unknown_answer_is_closed() {
    let world = world("GatewayPorts clientspecified");
    let bin = world.rig.dir.join("bin");
    fs::create_dir(&bin).unwrap();
    let wanted = bin.join("wanted");
    let script = format!(
        "#!/bin/sh\ncase \" $* \" in\n*\" -O forward $(cat '{}')\"*) \
         /usr/bin/ssh \"$@\"; : >'{}'; kill -9 $$ ;;\nesac\nexec /usr/bin/ssh \"$@\"\n",
        wanted.display(),
        bin.join("killed").display()
    );
    write_private(&wanted, "none");
    start_with_ssh(&world, &script);
    let mut client = Raw::join(&world.home);
    client.stream.set_read_timeout(Some(PATIENCE)).unwrap();
    // It comes back by itself every time.
    let other = open(&mut client, program("other"), OpenTo::ServerOnly);

    let local = program("private");
    let server = server_port();
    let free = free_port();
    let forward = Action::Forward {
        host_id: HOST.into(),
        server_port: program("server program"),
        local_port: free,
    };
    for (id, kills, action, port) in [
        (
            "probe",
            "-R *:0:",
            expose(local, server, OpenTo::Anyone),
            server,
        ),
        (
            "expose",
            &format!("-R *:{server}:"),
            expose(local, server, OpenTo::Anyone),
            server,
        ),
        ("forward", "-L ", forward, free),
    ] {
        let master = world.home.masters()[0];
        write_private(&wanted, kills);
        let outcome = client.act(id, action);
        assert!(bin.join("killed").exists(), "{id}: {outcome:?}");
        let expected = Error::Refused {
            reason: Refusal::Other,
            tunnel_id: None,
        };
        assert_eq!(failure(outcome), expected, "{id}");
        wait_until("the connection is gone", || !is_running(master));
        wait_until("the port is closed", || ask(port).is_none());
        write_private(&wanted, "none");
        fs::remove_file(bin.join("killed")).unwrap();
        client.wait_for_state(|state| {
            state.tunnels.len() == 1 && state.tunnels[0].status == TunnelStatus::Open
        });
        assert_eq!(open_ports(&world), [other.server_port], "{id}");
        assert_eq!(ask(other.server_port).as_deref(), Some("other"));
    }
}

/// A server where the login cannot see the name of the program `stranger`, as if it belonged to
/// another user.
fn world_with_a_stranger() -> (World, Tool) {
    let (world, tool) = world_with_tool("");
    tool.says("real \"$@\" | sed 's/users:((\"stranger.*//'");
    (world, tool)
}

pub fn connect(client: &mut Raw) {
    let host_id = HOST.into();
    assert!(is_done(&client.act("connect", Action::Connect { host_id })));
}

pub fn scan_server(client: &mut Raw) {
    let host_id = Some(HOST.into());
    assert!(is_done(&client.act("scan", Action::Scan { host_id })));
}

pub fn forward_to(client: &mut Raw, server_port: u16) -> Tunnel {
    for _ in 0..5 {
        let action = Action::Forward {
            host_id: HOST.into(),
            server_port,
            local_port: free_port(),
        };
        if let Outcome::Done { tunnel_id, .. } = client.act("forward", action) {
            return get(client.state.as_ref().unwrap(), &tunnel_id.unwrap()).clone();
        }
    }
    panic!("every free port was taken at once");
}

/// Its old name would say that all is as before.
#[test]
fn a_forward_loses_the_name_of_its_program_with_the_program() {
    let (world, _tool) = world_with_a_stranger();
    let mut client = client(&world);
    let port = server_port();
    let mine = Program::start(&world, "mine", port);
    connect(&mut client);
    scan_server(&mut client);
    let id = forward_to(&mut client, port).id;
    let shown = |client: &mut Raw| {
        scan_server(client);
        let tunnel = get(client.state.as_ref().unwrap(), &id);
        assert_eq!(tunnel.program_before, None);
        (tunnel.answering, tunnel.program.clone())
    };
    assert_eq!(shown(&mut client), (Answering::Yes, named("mine")));
    drop(mine);
    // What has stopped is worth a name.
    assert_eq!(shown(&mut client), (Answering::No, named("mine")));
    let stranger = Program::start(&world, "stranger", port);
    assert_eq!(shown(&mut client), (Answering::Yes, None));
    drop(stranger);
    let _mine = Program::start(&world, "mine", port);
    assert_eq!(shown(&mut client), (Answering::Yes, named("mine")));
}

/// ssh goes to 127.0.0.1 first, and the program of the user has only the other address.
#[test]
fn a_program_that_ssh_does_not_reach_is_marked() {
    let (world, _tool) = world_with_a_stranger();
    let mut client = client(&world);
    let port = server_port();
    let _stranger = Program::start(&world, "stranger", port);
    let _mine = TcpListener::bind(("::1", port)).unwrap();
    let alone = TcpListener::bind("[::1]:0").unwrap();
    let alone = alone.local_addr().unwrap().port();
    connect(&mut client);
    scan_server(&mut client);
    let state = client.state.as_ref().unwrap();
    let rows = |scan: &Scan, port: u16| -> Vec<(String, bool, bool)> {
        let Scan::Done { ports, .. } = scan else {
            panic!("{scan:?}");
        };
        let rows = ports.iter().filter(|row| row.port == port);
        rows.map(|row| {
            let address = row.addresses[0].as_str().to_string();
            (address, row.program.is_some(), row.not_reached)
        })
        .collect()
    };
    let expected = [
        ("127.0.0.1".into(), false, false),
        ("::1".into(), true, true),
    ];
    assert_eq!(rows(&host(state, HOST).scan, port), expected);
    let tunnel = forward_to(&mut client, port);
    assert_eq!((tunnel.answering, tunnel.program), (Answering::Yes, None));
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("stranger"));

    // This machine: our own forward has the address, and it is not in the list.
    let _here = TcpListener::bind(("::1", tunnel.local_port)).unwrap();
    assert!(is_done(&client.act("here", Action::Scan { host_id: None })));
    let state = client.state.as_ref().unwrap();
    let here = rows(&state.local_scan, tunnel.local_port);
    assert_eq!(here, [("::1".into(), true, true)]);
    assert!(rows(&state.local_scan, alone).iter().all(|row| !row.2));
}

/// Says "six" on `::1` of this port.
fn six_only(port: u16) {
    let listener = TcpListener::bind(("::1", port)).unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let _ = stream.and_then(|mut stream| stream.write_all(b"six"));
        }
    });
}

/// It is what the row of the tunnel says about the program, and not where a new tunnel to the
/// same port would lead.
#[test]
fn a_forward_keeps_the_name_of_its_program_when_another_one_comes_before_it() {
    let world = world("");
    let mut client = client(&world);
    let (known, unknown) = (server_port(), server_port());
    [known, unknown].into_iter().for_each(six_only);
    // Before the first scan, so ssh gets `localhost`. That can be both addresses.
    let to_unknown = forward_to(&mut client, unknown);
    scan_server(&mut client);
    let to_known = forward_to(&mut client, known);
    let mine = to_known.program.clone();
    assert!(mine.is_some());
    let shown = |client: &mut Raw, tunnel: &Tunnel| {
        let tunnel = get(client.state.as_ref().unwrap(), &tunnel.id);
        (tunnel.answering, tunnel.program.clone())
    };
    assert_eq!(
        shown(&mut client, &to_unknown),
        (Answering::Yes, mine.clone())
    );

    let _others = [known, unknown].map(|port| Program::start(&world, "other", port));
    scan_server(&mut client);
    assert_eq!(ask(to_known.local_port).as_deref(), Some("six"));
    assert_eq!(shown(&mut client, &to_known), (Answering::Yes, mine));
    assert_eq!(shown(&mut client, &to_unknown), (Answering::Yes, None));
    // A new one leads to the other program.
    let new = forward_to(&mut client, known);
    assert_eq!(new.program, named("other"));
    assert_eq!(ask(new.local_port).as_deref(), Some("other"));
}
