//! Scans and exposes on machines that do not have `ss`: the tools of `tests/rig/tools/` show what
//! this Linux machine really does in the form of another tool. Only on Linux, for its `ss`.

use std::fs;
use std::io::Read;
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app::proto::Outcome;
use app::proto::action::{Action, OpenTo};
use app::proto::reply::Error;
use app::proto::state::*;

use crate::client::{Raw, is_done};
use crate::exposes::{
    Program, WOULD_OPEN, assert_nothing_left, cannot_tell, client, connect, expose, failure, get,
    is_port_of_probe_taken, look, named, open, patient_program, server_port, stop, who, world,
};
use crate::rig::{HOST, write_private};
use crate::tunnels::{World, ask, host, is_running, program};

const BSD_NETSTAT: (&str, &str) = ("netstat", "netstat-bsd");
const LINUX_NETSTAT: (&str, &str) = ("netstat", "netstat-linux");
const LSOF: (&str, &str) = ("lsof", "lsof");

/// A machine with a system and tools of our choice, as a folder for its `PATH`.
struct Machine {
    bin: PathBuf,
}

impl Machine {
    fn new(bin: PathBuf, system: &str, tools: &[(&str, &str)]) -> Machine {
        fs::create_dir_all(&bin).unwrap();
        let machine = Machine { bin };
        machine.says("uname", &format!("echo {system}"));
        for tool in tools {
            machine.works(*tool);
        }
        machine
    }

    /// Shell lines for a tool. `real` is the one that works.
    fn says(&self, name: &str, script: &str) {
        let new = self.bin.join("new");
        write_private(&new, &format!("#!/bin/sh\n{script}\n"));
        fs::set_permissions(&new, fs::Permissions::from_mode(0o700)).unwrap();
        fs::rename(new, self.bin.join(name)).unwrap();
    }

    fn works(&self, (name, file): (&str, &str)) {
        self.says(name, &real(file));
    }
}

/// The command for a tool that works.
fn real(file: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rig/tools");
    format!("/bin/sh '{}/{file}.sh' \"$@\"", folder.display())
}

/// A server with only these tools.
fn server(sshd_config: &str, system: &str, tools: &[(&str, &str)]) -> (World, Machine) {
    let world = world(&format!(
        "{sshd_config}\nForceCommand /usr/bin/env PATH=$HOME/bin /bin/sh"
    ));
    let machine = Machine::new(world.rig.dir.join("home/bin"), system, tools);
    (world, machine)
}

fn scan(client: &mut Raw) -> Scan {
    let host_id = Some(HOST.into());
    assert!(is_done(&client.act("scan", Action::Scan { host_id })));
    host(client.state.as_ref().unwrap(), HOST).scan.clone()
}

/// The addresses and the program of a port, and whether the scan may miss some.
fn row(scan: &Scan, port: u16) -> (Vec<ListeningPort>, bool) {
    let Scan::Done {
        ports,
        may_miss_ports,
        ..
    } = scan
    else {
        panic!("{scan:?}");
    };
    let mut ports = ports.clone();
    ports.retain(|row| row.port == port);
    (ports, *may_miss_ports)
}

/// Everything that `ss` does for an expose, with a tool that sees every port and connection.
fn works_like_ss(system: &str, tools: &[(&str, &str)], shows_names: bool) {
    let (world, _machine) = server("GatewayPorts clientspecified", system, tools);
    let mut client = client(&world);
    let local = program("hello");
    let private = open(&mut client, local, OpenTo::ServerOnly);
    assert_eq!(who(&private), WhoCanConnect::ServerOnly);
    let public = open(&mut client, local, OpenTo::Anyone);
    assert_eq!(who(&public), WhoCanConnect::Anyone);

    let now = scan(&mut client);
    let (rows, may_miss) = row(&now, local);
    assert!(!may_miss);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].addresses, ["127.0.0.1".into()]);
    assert_eq!(rows[0].program.is_some(), shows_names);
    // They are tunnels and no programs of the server.
    for tunnel in [&private, &public] {
        assert_eq!(row(&now, tunnel.server_port).0, []);
    }
    let state = client.state.as_ref().unwrap();
    assert_eq!(who(get(state, &private.id)), WhoCanConnect::ServerOnly);
    assert_eq!(who(get(state, &public.id)), WhoCanConnect::Anyone);

    // A port that is taken is seen, with the name if there is one.
    let taken = client.act("taken", expose(local, local, OpenTo::ServerOnly));
    let Error::Refused {
        reason:
            Refusal::ServerPortTaken {
                used_by: PortUser::Program { name },
            },
        ..
    } = failure(taken)
    else {
        panic!("not taken");
    };
    assert_eq!(name.is_some(), shows_names);

    // Nothing is left for certain, so the connection stays.
    let master = world.home.masters();
    stop(&mut client, &private);
    stop(&mut client, &public);
    assert_eq!(world.home.masters(), master);

    // And here something is.
    let used = open(&mut client, patient_program(), OpenTo::ServerOnly);
    let mut stream = TcpStream::connect(("127.0.0.1", used.server_port)).unwrap();
    stream.read_exact(&mut [0]).unwrap();
    stop(&mut client, &used);
    assert!(!is_running(master[0]));
    assert_nothing_left(&world);
}

#[test]
fn a_linux_server_with_only_netstat() {
    works_like_ss("Linux", &[LINUX_NETSTAT], true);
}

#[test]
fn a_macos_server() {
    works_like_ss("Darwin", &[BSD_NETSTAT, LSOF], true);
}

#[test]
fn a_bsd_server_without_lsof() {
    works_like_ss("FreeBSD", &[BSD_NETSTAT], false);
}

#[test]
fn a_public_server_is_noticed_with_every_tool() {
    for (system, tool) in [("Linux", LINUX_NETSTAT), ("Darwin", BSD_NETSTAT)] {
        let (world, _machine) = server("GatewayPorts yes", system, &[tool]);
        let mut client = client(&world);
        let action = expose(program("hello"), server_port(), OpenTo::ServerOnly);
        assert_eq!(failure(client.act("a", action)), WOULD_OPEN, "{system}");
        assert_nothing_left(&world);
    }
}

/// It shows only the programs of the user, and the ports that we open belong to sshd.
#[test]
fn with_only_lsof_nothing_is_ever_confirmed() {
    let (world, _machine) = server("", "Linux", &[LSOF]);
    let mut client = client(&world);
    let local = program("hello");
    let mut try_once = || client.act("a", expose(local, server_port(), OpenTo::ServerOnly));
    let mut outcome = try_once();
    for _ in 0..3 {
        if is_port_of_probe_taken(&outcome) {
            outcome = try_once();
        }
    }
    let reason = cannot_tell(CannotTell::UnclearScan);
    let tunnel_id = None;
    assert_eq!(failure(outcome), Error::Closed { reason, tunnel_id });
    assert_nothing_left(&world);

    let tunnel = open(&mut client, local, OpenTo::Anyone);
    assert_eq!(who(&tunnel), WhoCanConnect::NotConfirmed);
    // A forward to a port that lsof shows, and one to a port that it does not show.
    let shown = world.forward(local);
    let hidden = world.forward(world.rig.port);
    let now = scan(&mut client);
    let (rows, may_miss) = row(&now, local);
    assert!(may_miss && rows.len() == 1 && rows[0].program.is_some());
    let state = client.state.as_ref().unwrap();
    assert_eq!(who(get(state, &tunnel.id)), WhoCanConnect::NotConfirmed);
    assert_eq!(get(state, &shown.id).answering, Answering::Yes);
    assert_eq!(get(state, &hidden.id).answering, Answering::NotChecked);

    // It cannot show that no connection is open.
    let master = world.home.masters()[0];
    stop(&mut client, &tunnel);
    assert!(!is_running(master));
    assert_eq!(ask(tunnel.server_port), None);
}

/// Of another user, for example. The server opens nothing, and only a scan could say why.
#[test]
fn a_taken_port_that_the_tool_cannot_show_is_no_server_that_says_no() {
    let (world, machine) = server("", "Darwin", &[BSD_NETSTAT]);
    let mut client = client(&world);
    let local = program("hello");
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let _taken = std::net::TcpListener::bind(("::1", port));
    // The row is there, and nobody can read its address.
    let hides = format!(
        "{} | sed 's/[^ ]*[.]{port} /cut.off /'",
        real("netstat-bsd")
    );
    machine.says("netstat", &hides);
    let outcome = client.act("a", expose(local, port, OpenTo::Anyone));
    let Outcome::Failed { error, .. } = outcome else {
        panic!("{outcome:?}");
    };
    let expected = Error::Refused {
        reason: Refusal::Other,
        tunnel_id: None,
    };
    assert_eq!(error, expected);
    assert_nothing_left(&world);
}

/// For each form: it fails, it answers with nothing, and it shows everything but our port.
#[test]
fn an_answer_without_our_port_is_never_server_only() {
    for (system, tool) in [("Linux", LINUX_NETSTAT), ("Darwin", BSD_NETSTAT)] {
        let (world, machine) = server("", system, &[tool]);
        let mut client = client(&world);
        for case in 0..3 {
            let tunnel = open(&mut client, program("hello"), OpenTo::ServerOnly);
            assert_eq!(who(&tunnel), WhoCanConnect::ServerOnly);
            let (real, port) = (real(tool.1), tunnel.server_port);
            let script = [
                "echo no >&2; exit 1".into(),
                "exit 0".into(),
                format!("{real} | grep -v '[.:]{port} '"),
            ];
            // `sed` and `grep` are only in the folders of the real system.
            machine.says(tool.0, &format!("PATH=/usr/bin:/bin; {}", script[case]));
            scan(&mut client);
            let state = client.state.as_ref().unwrap();
            let now = who(get(state, &tunnel.id));
            assert_eq!(now, WhoCanConnect::NotConfirmed, "{system} {case}");
            let action = expose(program("other"), server_port(), OpenTo::ServerOnly);
            if case < 2 {
                let reason = cannot_tell(CannotTell::UnclearScan);
                let tunnel_id = None;
                let expected = Error::Closed { reason, tunnel_id };
                assert_eq!(failure(client.act("more", action)), expected);
            }
            // Without an answer about its connections, the connection has to go.
            let master = world.home.masters()[0];
            stop(&mut client, &tunnel);
            assert_eq!(is_running(master), case == 2, "{system} {case}");
            assert_eq!(ask(port), None);
            machine.works(tool);
        }
        assert_nothing_left(&world);
    }
}

#[test]
fn a_tool_that_hangs_is_a_scan_that_failed() {
    let (world, machine) = server("", "Darwin", &[BSD_NETSTAT, LSOF]);
    let mut client = client(&world);
    let tunnel = open(&mut client, program("hello"), OpenTo::ServerOnly);
    machine.says("lsof", "exec /bin/sleep 60");
    let started = Instant::now();
    assert!(matches!(scan(&mut client), Scan::Failed { .. }));
    assert!(started.elapsed() < Duration::from_secs(25));
    let state = client.state.as_ref().unwrap();
    assert_eq!(who(get(state, &tunnel.id)), WhoCanConnect::NotConfirmed);
    machine.works(LSOF);
    scan(&mut client);
    let state = client.state.as_ref().unwrap();
    assert_eq!(who(get(state, &tunnel.id)), WhoCanConnect::ServerOnly);
}

/// This machine is a Mac: netstat shows every port, and lsof has names for ours only.
#[test]
fn a_mac_that_exposes_a_port() {
    let world = world("GatewayPorts yes");
    let mac = Machine::new(world.home.dir.join("mac"), "Darwin", &[BSD_NETSTAT, LSOF]);
    let path = format!("{}:/usr/bin:/bin", mac.bin.display());
    let started = world.home.fwd(&["status"]).env("PATH", path).status();
    assert!(started.unwrap().success());
    let mut client = Raw::join(&world.home);
    let port = server_port();
    let first = Program::start(&world, "first", port);
    let tunnel = open(&mut client, port, OpenTo::Anyone);
    assert_eq!(tunnel.program, named("first"));
    assert_eq!(tunnel.answering, Answering::Yes);

    // A program of another user takes the port: lsof does not show it.
    drop(first);
    let second = Program::start(&world, "second", port);
    let hides = format!(
        "PATH=/usr/bin:/bin; {} | sed '/^csecond/,/^TST/d'",
        real("lsof")
    );
    mac.says("lsof", &hides);
    look(&mut client, &tunnel.id);
    let changed = TunnelStatus::Closed {
        reason: ClosedReason::ProgramChanged,
    };
    let state = client.wait_for_state(|state| state.tunnels[0].status == changed);
    let closed = &state.tunnels[0];
    assert_eq!(closed.program, None);
    assert_eq!(closed.program_before, named("first"));

    // The user agrees. The missing name tells the client that a change would not be noticed.
    let tunnel_id = tunnel.id.clone();
    assert!(is_done(&client.act("a", Action::AllowAnyone { tunnel_id })));
    let unseen = look(&mut client, &tunnel.id);
    assert_eq!(unseen.status, TunnelStatus::Open);
    assert_eq!(unseen.answering, Answering::Yes);
    assert_eq!((unseen.program, unseen.program_before), (None, None));

    // A blind scan does not say that it has stopped, and it can have been another one since.
    mac.says("netstat", "exit 0");
    mac.says("lsof", "exit 1");
    let blind = look(&mut client, &tunnel.id);
    assert_eq!(blind.status, TunnelStatus::Open);
    assert_eq!(blind.answering, Answering::NotChecked);
    mac.works(BSD_NETSTAT);
    look(&mut client, &tunnel.id);
    client.wait_for_state(|state| state.tunnels[0].status == changed);
    drop(second);
}

/// FreeBSD can hide the sockets of other users, and nothing in the answer of `netstat` says so.
#[test]
fn a_bsd_server_that_hides_other_users_confirms_nothing() {
    let (world, machine) = server("", "FreeBSD", &[BSD_NETSTAT]);
    let setting = |value: u8| {
        format!("[ \"$1 $2\" = '-n security.bsd.see_other_uids' ] && echo {value} && echo 1")
    };
    machine.says("sysctl", &setting(0));
    machine.says("id", "echo 1001");
    let mut client = client(&world);
    let local = program("hello");
    connect(&mut client);
    let (rows, may_miss) = row(&scan(&mut client), local);
    assert_eq!((rows.len(), may_miss), (1, true));
    let mut try_once = || client.act("a", expose(local, server_port(), OpenTo::ServerOnly));
    let mut outcome = try_once();
    for _ in 0..3 {
        if is_port_of_probe_taken(&outcome) {
            outcome = try_once();
        }
    }
    let reason = cannot_tell(CannotTell::UnclearScan);
    let tunnel_id = None;
    assert_eq!(failure(outcome), Error::Closed { reason, tunnel_id });

    machine.says("sysctl", &setting(1));
    let tunnel = open(&mut client, local, OpenTo::ServerOnly);
    assert_eq!(who(&tunnel), WhoCanConnect::ServerOnly);
    stop(&mut client, &tunnel);
    assert_nothing_left(&world);
}
