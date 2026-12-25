//! Connecting, scanning and forwarding, through the real daemon and a throwaway sshd.

use std::fs;
use std::io::{BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use app::proto::action::Action;
use app::proto::reply::Error;
use app::proto::state::*;
use app::proto::{
    ClientKind, ClosingReason, DaemonMessage, Hello, HostId, Outcome, PROTOCOL, State, TunnelId,
};
use app::ssh::master::{Failure, Master, Masters};

use crate::client::{Raw, is_done, signal, wait_until};
use crate::rig::{HOST, Rig, StateDir, free_port, write_private};

/// The daemon goes first, then its server.
pub struct World {
    pub home: StateDir,
    pub rig: Rig,
}

/// Next to the reason of a failed test.
impl Drop for World {
    fn drop(&mut self) {
        if thread::panicking() {
            let log = fs::read_to_string(self.home.paths().daemon_log());
            eprintln!("the daemon said:\n{}", log.unwrap_or_default());
        }
    }
}

impl World {
    pub fn new() -> World {
        Self::with(Rig::start(), |config| config)
    }

    /// `change` gets the block of `rig` in the config. The settings that keep every other host
    /// away from the real `~/.ssh` come after it by themselves.
    pub fn with(rig: Rig, change: impl FnOnce(String) -> String) -> World {
        let home = StateDir::with_config(&change(rig.client_config()));
        World { home, rig }
    }

    fn fwd(&self, args: &[&str]) -> Output {
        self.home.fwd(args).output().expect("run fwd")
    }

    /// Standard output of a command that has to work.
    pub fn ok(&self, args: &[&str]) -> String {
        let output = self.fwd(args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args:?}: {stderr}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// The error of a command that has to fail, and what it says.
    fn error(&self, args: &[&str]) -> (Error, String) {
        let args = [args, &["--json"]].concat();
        let output = self.fwd(&args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        match serde_json::from_slice(&output.stdout) {
            Ok(Outcome::Failed { error, .. }) => (error, stderr),
            other => panic!("{args:?}: {other:?} {stderr}"),
        }
    }

    pub fn state(&self) -> State {
        serde_json::from_str(&self.ok(&["status", "--json"])).unwrap()
    }

    /// On any free local port. Another program can take the port before ssh does, then another
    /// one is tried.
    pub fn forward(&self, server_port: u16) -> Tunnel {
        let server = server_port.to_string();
        for _ in 0..5 {
            let local = free_port().to_string();
            let output = self.fwd(&["forward", HOST, &server, &local, "--json"]);
            if output.status.success() {
                return serde_json::from_slice(&output.stdout).unwrap();
            }
            let outcome: Outcome = serde_json::from_slice(&output.stdout).unwrap();
            assert!(is_port_taken(&outcome), "{outcome:?}");
        }
        panic!("every free port was taken at once");
    }

    pub fn master(&self) -> u32 {
        let masters = self.home.masters();
        assert_eq!(masters.len(), 1, "{masters:?}");
        masters[0]
    }
}

pub fn is_port_taken(outcome: &Outcome) -> bool {
    matches!(
        outcome,
        Outcome::Failed {
            error: Error::Refused {
                reason: Refusal::LocalPortTaken { .. },
                ..
            },
            ..
        }
    )
}

fn rig_id() -> HostId {
    HOST.into()
}

fn connect() -> Action {
    Action::Connect { host_id: rig_id() }
}

pub fn host<'a>(state: &'a State, name: &str) -> &'a Host {
    let mut hosts = state.hosts.iter();
    hosts.find(|host| host.name.as_str() == name).unwrap()
}

pub fn is_running(pid: u32) -> bool {
    let ps = Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&ps.stdout);
    !state.trim().is_empty() && !state.starts_with('Z')
}

/// A program on the server: says its name to everybody who connects.
pub fn program(name: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let _ = stream.and_then(|mut stream| stream.write_all(name.as_bytes()));
        }
    });
    port
}

pub fn ask(port: u16) -> Option<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut text = String::new();
    stream.read_to_string(&mut text).ok()?;
    Some(text)
}

/// Starts the daemon with this script as its `ssh`.
pub fn start_with_ssh(world: &World, script: &str) {
    let bin = world.rig.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    write_private(&bin.join("ssh"), script);
    fs::set_permissions(bin.join("ssh"), fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let started = world.home.fwd(&["status"]).env("PATH", path).status();
    assert!(started.unwrap().success());
}

/// For a moment after our own look at the port, ssh can find it taken.
#[test]
fn ssh_is_asked_again_when_it_refuses_a_free_port() {
    let world = World::new();
    let tries = world.rig.dir.join("tries");
    let script = |refusals: usize| {
        format!(
            "#!/bin/sh\ncase \" $* \" in\n*\" -O forward -L \"*)\n echo >>{0}\n \
             if [ $(wc -l <{0}) -le {refusals} ]; then\n \
             echo 'mux_client_forward: forwarding request failed: Port forwarding failed' >&2\n \
             exit 255\n fi ;;\nesac\nexec /usr/bin/ssh \"$@\"\n",
            tries.display()
        )
    };
    start_with_ssh(&world, &script(3));
    let tunnel = world.forward(program("hello"));
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
    assert_eq!(fs::read_to_string(&tries).unwrap().len(), 4);

    // It does not go on for ever.
    fs::remove_file(&tries).unwrap();
    write_private(&world.rig.dir.join("bin/ssh"), &script(99));
    let mut client = Raw::join(&world.home);
    let action = Action::Forward {
        host_id: HOST.into(),
        server_port: program("hello"),
        local_port: free_port(),
    };
    let Outcome::Failed { error, ssh_text } = client.act("a", action) else {
        panic!("it is open")
    };
    let (reason, tunnel_id) = (Refusal::Other, None);
    assert_eq!(error, Error::Refused { reason, tunnel_id });
    assert!(format!("{ssh_text:?}").contains("Port forwarding failed"));
    assert_eq!(fs::read_to_string(&tries).unwrap().len(), 4);
}

#[test]
fn a_forward_opens_carries_data_and_stops() {
    let world = World::new();
    let server_port = program("hello");
    let tunnel = world.forward(server_port);
    assert_eq!(tunnel.status, TunnelStatus::Open);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));

    let state = world.state();
    let connection = &host(&state, HOST).connection;
    assert!(matches!(connection, Connection::Connected { .. }));
    assert_eq!(state.tunnels.len(), 1);
    let text = world.ok(&["status"]);
    assert!(text.starts_with("1 host connected, 1 tunnel open\n"));
    let line = format!("127.0.0.1:{} -> rig:{server_port}", tunnel.local_port);
    assert!(text.contains(&line), "{text}");

    let master = world.master();
    let stopped = world.ok(&["stop", &tunnel.local_port.to_string()]);
    assert_eq!(stopped, "stopped\n");
    assert_eq!(ask(tunnel.local_port), None);
    assert!(world.state().tunnels.is_empty());
    // A stop that works leaves the connection alone.
    assert_eq!(world.master(), master);

    world.ok(&["stop", "--all"]);
    assert!(world.home.masters().is_empty());
    assert_eq!(
        host(&world.state(), HOST).connection,
        Connection::NotConnected
    );
}

#[test]
fn a_scan_shows_the_programs_of_the_server() {
    let world = World::new();
    let server_port = program("hello");
    let scanned: Host = serde_json::from_str(&world.ok(&["scan", HOST, "--json"])).unwrap();
    let Scan::Done { ports, .. } = &scanned.scan else {
        panic!("{scanned:?}");
    };
    let ours = ports.iter().find(|row| row.port == server_port).unwrap();
    assert_eq!(ours.addresses, ["127.0.0.1".into()]);
    assert!(ours.program.is_some());
    let text = world.ok(&["scan", HOST]);
    assert!(text.contains(&format!("{server_port}  ")), "{text}");

    // The next tunnel knows its program at once.
    let tunnel = world.forward(server_port);
    assert_eq!(tunnel.answering, Answering::Yes);
    assert_eq!(tunnel.program, ours.program);
    let silent = world.forward(1);
    assert_eq!(silent.answering, Answering::No);
}

#[test]
fn a_host_id_stays_the_same_after_a_restart() {
    let world = World::new();
    let before = world.state().hosts;
    signal(world.home.daemons()[0], "-TERM");
    wait_until("it is gone", || world.home.daemons().is_empty());
    assert_eq!(world.state().hosts, before);
}

#[test]
fn a_host_without_a_usable_key_needs_a_login() {
    // It accepts passwords, so that a try with an empty one shows up in its log.
    let rig = Rig::start_with("Match all\n  PasswordAuthentication yes");
    let sshd_log = rig.dir.join("sshd.log");
    let marker = rig.dir.join("asked");
    let askpass = rig.dir.join("askpass");
    crate::rig::write_private(
        &askpass,
        &format!("#!/bin/sh\ntouch {}\n", marker.display()),
    );
    let made = Command::new("chmod").arg("700").arg(&askpass).status();
    assert!(made.unwrap().success());
    let proxy_config = rig.dir.join("proxy_config");
    let world = World::with(rig, |config| {
        let refused = config.replace("/client_key", "/host_key");
        let unknown = config.replace("Host rig", "Host unknown");
        let unknown = unknown.replace("/known_hosts", "/no_known_hosts");
        // `behind` has to log in to `rig` first, and nothing in this config forbids to ask.
        let refused = refused.replace("BatchMode yes", "BatchMode no");
        // The same with an ssh that does not get our config.
        crate::rig::write_ssh_config(&proxy_config, &refused);
        let proxy = proxy_config.display();
        format!(
            "{refused}\n{unknown}
Host behind
  HostName 127.0.0.1
  ProxyJump rig
Host by_command
  HostName 127.0.0.1
  ProxyCommand ssh -F {proxy} -W %h:%p rig
"
        )
    });
    // A daemon with a screen, where ssh could open a window of its own.
    let started = (world.home.fwd(&["status"]))
        .env("DISPLAY", ":99")
        .env("SSH_ASKPASS", &askpass)
        .output();
    assert!(started.unwrap().status.success());

    for name in [HOST, "unknown", "behind", "by_command"] {
        for args in [&["scan", name][..], &["forward", name, "8080"]] {
            let (error, text) = world.error(args);
            assert_eq!(error, Error::NeedsLogin, "{name}: {text}");
            assert!(text.contains("open fwd"), "{text}");
        }
        assert_eq!(
            host(&world.state(), name).connection,
            Connection::NeedsLogin
        );
        let log = fs::read_to_string(&sshd_log).unwrap();
        // Here nobody but the user can stop the empty passwords.
        assert_eq!(
            log.contains("Failed password"),
            name == "by_command",
            "{log}"
        );
    }
    assert!(world.state().tunnels.is_empty());
    assert!(world.home.masters().is_empty());
    assert!(!marker.exists(), "ssh asked a question by itself");
}

#[test]
fn a_failed_connection_says_why() {
    let rig = Rig::start();
    let other_key = fs::read_to_string(rig.dir.join("client_key.pub")).unwrap();
    let changed = rig.dir.join("changed");
    let text = format!("[127.0.0.1]:{} {other_key}", rig.port);
    crate::rig::write_private(&changed, &text);
    let world = World::with(rig, |config| {
        let copy = |name: &str, from: &str, to: &str| {
            let config = config.replace("Host rig", &format!("Host {name}"));
            assert!(config.contains(from));
            config.replace(from, to)
        };
        let closed = format!("Port {}", free_port());
        [
            copy("closed", &format!("Port {}", config_port(&config)), &closed),
            copy("nowhere", "HostName 127.0.0.1", "HostName no-such.invalid"),
            copy("changed", "/known_hosts", "/changed"),
        ]
        .join("\n")
    });
    for (name, reason) in [
        ("closed", ConnectFailure::PortClosed),
        ("nowhere", ConnectFailure::NameNotFound),
        ("changed", ConnectFailure::HostKeyChanged),
    ] {
        let (error, text) = world.error(&["scan", name]);
        assert_eq!(error, Error::NotConnected { reason }, "{text}");
        // ssh's own words are there too.
        assert!(text.contains("\nssh: "), "{text}");
        let state = world.state();
        match &host(&state, name).connection {
            Connection::Failed { reason: shown, .. } => assert_eq!(*shown, reason),
            Connection::HostKeyChanged { .. } => assert_eq!(name, "changed"),
            other => panic!("{other:?}"),
        }
    }
    let output = world.fwd(&["scan", "no-such-host"]);
    assert_eq!(output.status.code(), Some(1));
}

pub fn config_port(config: &str) -> &str {
    let line = config
        .lines()
        .find_map(|line| line.trim().strip_prefix("Port "));
    line.unwrap()
}

/// Each of these would break the master or open something on its own.
#[test]
fn the_users_config_cannot_change_what_the_master_does() {
    let rig = Rig::start();
    // A file and not a port: another test could listen on that.
    let opened = rig.dir.join("opened");
    let socket = opened.display();
    let world = World::with(rig, |config| {
        format!(
            "{config}  LocalForward {socket} 127.0.0.1:1
  ControlMaster auto
  ControlPath none
  ControlPersist yes
  ForkAfterAuthentication yes
  RemoteCommand echo no
  RequestTTY force
  LogLevel QUIET
  GatewayPorts yes
"
        )
    });
    let tunnel = world.forward(program("hello"));
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
    assert!(!opened.exists());
    // Another address of this machine: the forward listens on 127.0.0.1 only.
    assert!(TcpStream::connect(("127.0.0.2", tunnel.local_port)).is_err());
    let master = world.master();
    let daemon = world.home.daemons()[0];
    let ps = Command::new("ps")
        .args(["-o", "ppid=", "-p", &master.to_string()])
        .output()
        .unwrap();
    let parent = String::from_utf8_lossy(&ps.stdout);
    assert_eq!(parent.trim(), daemon.to_string());
}

#[test]
fn clients_that_connect_at_once_share_one_master() {
    let world = World::new();
    world.ok(&["status"]);
    let mut clients: Vec<_> = (0..6).map(|_| Raw::join(&world.home)).collect();
    clients.iter_mut().for_each(|c| c.start("a1", connect()));
    for client in &mut clients {
        assert!(is_done(&client.wait_for("a1")));
    }
    world.master();
    let log = fs::read_to_string(world.rig.dir.join("sshd.log")).unwrap();
    assert_eq!(log.matches("Accepted publickey").count(), 1, "{log}");
}

/// ssh says "port not forwarded" and exits with 0, so nothing proves that the port is closed.
#[test]
fn a_stop_that_ssh_does_not_confirm_closes_the_whole_connection() {
    let world = World::new();
    let (one, two) = (world.forward(program("one")), world.forward(program("two")));
    let old = world.master();
    let socket = fs::read_dir(world.home.paths().state_dir.join("s"));
    let socket = socket.unwrap().next().unwrap().unwrap().path();
    let spec = format!("127.0.0.1:{}:localhost:{}", one.local_port, one.server_port);
    let cancelled = app::ssh::control(&socket)
        .args(["-O", "cancel", "-L", &spec, "--", "x"])
        .output();
    let cancelled = cancelled.unwrap();
    assert!(cancelled.stderr.is_empty(), "{cancelled:?}");
    // Someone else has the port now, and has to keep it.
    let other = TcpListener::bind(("127.0.0.1", one.local_port)).unwrap();

    world.ok(&["stop", &one.local_port.to_string()]);
    assert!(!is_running(old));
    drop(other);
    comes_back(&world, &two, "two");
}

/// The other tunnel is open again, on a new connection.
fn comes_back(world: &World, tunnel: &Tunnel, says: &str) {
    let mut client = Raw::join(&world.home);
    let state = client.wait_for_state(|state| {
        state.tunnels.len() == 1 && state.tunnels[0].status == TunnelStatus::Open
    });
    assert_eq!(state.tunnels[0].id, tunnel.id);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some(says));
    world.master();
}

#[test]
fn a_stop_works_while_the_master_hangs() {
    let world = World::new();
    let (one, two) = (world.forward(program("one")), world.forward(program("two")));
    let old = world.master();
    signal(old, "-STOP");
    let started = Instant::now();
    world.ok(&["stop", &one.local_port.to_string()]);
    assert!(started.elapsed() < Duration::from_secs(12));
    assert!(!is_running(old));
    assert_eq!(ask(one.local_port), None);
    comes_back(&world, &two, "two");
}

#[test]
fn a_lost_connection_stops_its_tunnels_and_they_can_start_again() {
    let world = World::new();
    let tunnel = world.forward(program("hello"));
    let mut client = Raw::join(&world.home);
    signal(world.master(), "-KILL");
    let state = client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Stopped);
    assert_eq!(state.hosts[0].connection, Connection::Dropped);
    assert_eq!(state.hosts[0].scan, Scan::NotScanned);
    assert!(state.tunnels[0].needs_look);
    assert_eq!(ask(tunnel.local_port), None);

    let start = Action::Start {
        tunnel_id: tunnel.id.clone(),
    };
    let started = client.act("a1", start);
    assert!(is_done(&started), "{started:?}");
    let state = client.state.take().unwrap();
    assert_eq!(state.tunnels[0].status, TunnelStatus::Open);
    assert_eq!(state.tunnels[0].id, tunnel.id);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
}

#[test]
fn a_local_port_that_is_taken_is_explained() {
    let world = World::new();
    let busy = program("mine").to_string();
    let (error, text) = world.error(&["forward", HOST, "8080", &busy]);
    let Error::Refused {
        reason: Refusal::LocalPortTaken { used_by, free_port },
        tunnel_id: None,
    } = error
    else {
        panic!("{error:?}");
    };
    // Without a scan tool on this machine there is no name, and the rest still works.
    let PortUser::Program { name } = used_by else {
        panic!("{used_by:?}");
    };
    assert_eq!(name.is_some(), cfg!(target_os = "linux"));
    assert!(free_port.is_some());
    assert!(text.contains("is in use by"), "{text}");

    let tunnel = world.forward(program("hello"));
    let taken = tunnel.local_port.to_string();
    let (error, text) = world.error(&["forward", HOST, "8080", &taken]);
    let Error::Refused {
        reason: Refusal::LocalPortTaken { used_by, .. },
        ..
    } = error
    else {
        panic!("{error:?}");
    };
    let tunnel_id = tunnel.id;
    assert_eq!(used_by, PortUser::Tunnel { tunnel_id });
    assert!(text.contains("a tunnel to rig"), "{text}");

    // Refused ones are not in the list.
    assert_eq!(world.state().tunnels.len(), 1);
    // macOS lets everybody have these ports, and so does Linux with another setting.
    if TcpListener::bind("127.0.0.1:81").is_err() {
        let (error, _) = world.error(&["forward", HOST, "81"]);
        let expected = Error::Refused {
            reason: Refusal::LocalPortNeedsAdmin {
                free_port: Some(8081),
            },
            tunnel_id: None,
        };
        if TcpListener::bind("127.0.0.1:8081").is_ok() {
            assert_eq!(error, expected);
        }
    }
}

/// On macOS ssh may get the port although a program has it on all addresses. Then
/// `localhost:<port>` would suddenly lead to the server.
#[test]
fn a_forward_never_takes_the_port_of_a_program_on_all_addresses() {
    let world = World::new();
    for address in ["0.0.0.0:0", "[::]:0"] {
        // A machine without IPv6 has no second one.
        let Ok(listener) = TcpListener::bind(address) else {
            continue;
        };
        let port = listener.local_addr().unwrap().port().to_string();
        let (error, text) = world.error(&["forward", HOST, "80", &port]);
        let outcome = Outcome::Failed {
            error,
            ssh_text: Default::default(),
        };
        assert!(is_port_taken(&outcome), "{address}: {text}");
    }
    assert!(world.state().tunnels.is_empty());
}

/// Without `--ssh-config`, ssh has to end up with the same settings as without our own file.
/// `HOME` is where `Include` looks for `~`, so nothing here reads the real one.
#[test]
fn our_own_config_keeps_everything_of_the_users_config() {
    let home = StateDir::new();
    let ssh = home.dir.join("home/.ssh");
    fs::create_dir_all(ssh.join("more")).unwrap();
    let write = |name: &str, text: &str| crate::rig::write_private(&ssh.join(name), text);
    write(
        "config",
        "Include more/*.conf\nHost a\n  User me\n  BatchMode no\n",
    );
    write("more/a.conf", "Host a\n  Port 1234\n");
    let paths = app::paths::Paths {
        ssh_config: None,
        ..home.paths()
    };
    paths.make_state_dir().unwrap();
    let ssh_g = |mut command: Command| {
        let output = command
            .env("HOME", home.dir.join("home"))
            .args(["-G", "--", "a"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let settings = String::from_utf8(output.stdout).unwrap();
        settings.lines().map(String::from).collect::<Vec<_>>()
    };
    let settings = ssh_g(app::ssh::command(&paths).unwrap());
    for expected in ["user me", "port 1234", "batchmode yes"] {
        assert!(settings.iter().any(|line| line == expected), "{settings:?}");
    }

    // The system's file counts too: what it alone sets is still there.
    let system = std::path::Path::new("/etc/ssh/ssh_config");
    if system.exists() {
        let mut only_system = Command::new("ssh");
        // Debian's ssh changes another setting along with this one.
        only_system
            .arg("-F")
            .arg(system)
            .args(["-o", "BatchMode=yes"]);
        for line in ssh_g(only_system) {
            let name = line.split(' ').next().unwrap();
            if !["user", "port"].contains(&name) {
                assert!(settings.contains(&line), "{line} is missing");
            }
        }
    }
}

/// A folder name can hold what has a meaning in the SSH config.
#[test]
fn a_config_path_with_special_characters_works() {
    let home = StateDir::new();
    let folder = home.dir.join("a %d \"b\" [c]* ?");
    fs::create_dir(&folder).unwrap();
    let config = folder.join("config");
    crate::rig::write_private(&config, "Host a\n  Port 1234\n");
    let paths = app::paths::Paths {
        ssh_config: Some(config),
        ..home.paths()
    };
    paths.make_state_dir().unwrap();
    let mut command = app::ssh::command(&paths).unwrap();
    let output = command.args(["-G", "--", "a"]).output().unwrap();
    let settings = String::from_utf8_lossy(&output.stdout);
    assert!(settings.contains("\nport 1234\n"), "{output:?}");
}

/// A server that takes the connection and then says nothing.
fn silent_world() -> (World, TcpListener) {
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let world = World::with(Rig::start(), |config| {
        let own = format!("Port {}", config_port(&config));
        // No `ConnectTimeout`: only our own limit counts.
        let config = config.replace("  ConnectTimeout 5\n", "");
        config.replace(&own, &format!("Port {port}"))
    });
    world.ok(&["status"]);
    (world, silent)
}

#[test]
fn a_connection_that_hangs_can_be_cancelled_and_blocks_nobody() {
    let (world, _silent) = silent_world();
    let mut waiting = Raw::join(&world.home);
    waiting.start("a1", connect());
    waiting.start(
        "a2",
        Action::Forward {
            host_id: rig_id(),
            server_port: 80,
            local_port: free_port(),
        },
    );
    wait_until("ssh runs", || world.home.masters().len() == 1);
    // The daemon still answers everybody.
    let started = Instant::now();
    assert_eq!(world.state().tunnels.len(), 1);
    assert!(started.elapsed() < Duration::from_secs(2));

    let mut other = Raw::join(&world.home);
    let disconnect = Action::Disconnect { host_id: rig_id() };
    assert!(is_done(&other.act("b1", disconnect)));
    assert!(world.home.masters().is_empty());
    for id in ["a1", "a2"] {
        let outcome = waiting.wait_for(id);
        let Outcome::Failed { error, .. } = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(error, Error::LoginCancelled { timed_out: None });
    }
    let state = world.state();
    assert_eq!(state.hosts[0].connection, Connection::NotConnected);
    assert!(state.tunnels.is_empty());
}

/// Takes half a minute: `cargo test -- --ignored`.
#[test]
#[ignore = "takes half a minute"]
fn a_connection_that_hangs_ends_by_itself() {
    let (world, _silent) = silent_world();
    let started = Instant::now();
    let (error, _) = world.error(&["scan", HOST]);
    let reason = ConnectFailure::Unreachable;
    assert_eq!(error, Error::NotConnected { reason });
    assert!(started.elapsed() < Duration::from_secs(40));
    assert!(world.home.masters().is_empty());
}

#[test]
fn a_server_without_a_shell_still_forwards() {
    let world = World::with(
        Rig::start_with("ForceCommand echo This account is not available.; exit 1"),
        |config| config,
    );
    let output = world.fwd(&["scan", HOST, "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let scanned: Host = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(scanned.scan, Scan::NoShell);
    let tunnel = world.forward(program("hello"));
    assert_eq!(tunnel.answering, Answering::NotChecked);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
}

#[test]
fn a_shown_host_is_scanned_without_being_asked() {
    let world = World::new();
    world.ok(&["status"]);
    let mut screen = Raw::connect(&world.home);
    screen.send(&app::proto::ClientMessage::Hello(Hello {
        protocol: PROTOCOL,
        build: 0,
        client: ClientKind::Tui,
        can_take_over: false,
    }));
    assert!(matches!(screen.read(), Some(DaemonMessage::Welcome(_))));
    assert!(is_done(&screen.act("a1", connect())));
    let show = Action::ShowHost {
        host_id: Some(rig_id()),
        shows_list: None,
    };
    assert!(is_done(&screen.act("a2", show)));
    let done = |scan: &Scan| matches!(scan, Scan::Done { .. });
    screen.wait_for_state(|state| done(&state.hosts[0].scan));
    // This machine too, for as long as there is a screen.
    if cfg!(target_os = "linux") {
        screen.wait_for_state(|state| done(&state.local_scan));
    }
}

/// A master that does not react to anything holds up the end only for a moment.
#[test]
fn the_end_of_the_daemon_closes_every_connection() {
    let world = World::with(Rig::start(), |config| {
        let second = config.replace("Host rig", "Host second");
        format!("{config}\n{second}")
    });
    let tunnel = world.forward(program("hello"));
    world.ok(&["scan", "second"]);
    let masters = world.home.masters();
    assert_eq!(masters.len(), 2);
    signal(masters[0], "-STOP");
    let mut other = Raw::join(&world.home);
    let daemon = world.home.daemons()[0];
    let started = Instant::now();
    signal(daemon, "-TERM");
    other.assert_closed(ClosingReason::Stopping);
    while is_running(daemon) {
        assert!(started.elapsed() < Duration::from_secs(6));
        thread::sleep(Duration::from_millis(20));
    }
    assert!(started.elapsed() < Duration::from_secs(6));
    assert!(masters.iter().all(|&pid| !is_running(pid)));
    assert_eq!(ask(tunnel.local_port), None);
}

#[test]
fn a_panic_closes_the_connections() {
    let world = World::new();
    let paths = world.home.paths();
    paths.make_state_dir().unwrap();
    let mut pid = 0;
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        let mut masters = Masters::default();
        let master = Master::new(&paths, HOST);
        masters.add(master.clone());
        assert_eq!(master.start(&[], || {}), Ok(()));
        pid = master.pid().unwrap();
        assert!(is_running(pid));
        panic!("on purpose");
    }));
    assert!(panicked.is_err());
    assert!(pid > 0 && !is_running(pid));

    // One that is closed before it starts never starts.
    let master = Master::new(&paths, HOST);
    master.begin_close();
    assert_eq!(master.start(&[], || {}), Err(Failure::Cancelled));
}

/// Connected like a program under Ctrl-Z, while the state keeps changing.
#[test]
fn a_paused_client_gets_the_newest_state_only() {
    // A state of a few hundred KB fills the socket at once.
    let more: String = (0..3000)
        .map(|n| format!("Host another-host-{n}\n"))
        .collect();
    let world = World::with(Rig::start(), |config| format!("{more}\n{config}"));
    world.ok(&["scan", HOST]);
    let paused = Raw::join(&world.home);
    let mut busy = Raw::join(&world.home);
    let forward = |client: &mut Raw, id: &str| {
        for _ in 0..5 {
            let action = Action::Forward {
                host_id: rig_id(),
                server_port: 80,
                local_port: free_port(),
            };
            match client.act(id, action) {
                Outcome::Done { tunnel_id, .. } => return tunnel_id.unwrap(),
                outcome => assert!(is_port_taken(&outcome), "{outcome:?}"),
            }
        }
        panic!("every free port was taken at once");
    };
    let started = Instant::now();
    for round in 0..15 {
        let tunnel_id = forward(&mut busy, &format!("f{round}"));
        let stop = Action::Stop { tunnel_id };
        assert!(is_done(&busy.act(&format!("s{round}"), stop)));
    }
    let last = forward(&mut busy, "last");
    assert!(started.elapsed() < Duration::from_secs(30));

    // It goes on: a few old states that were already on their way, then the newest one.
    let mut paused = paused;
    let mut seen: Vec<Vec<TunnelId>> = Vec::new();
    while seen.last().is_none_or(|ids| *ids != [last.clone()]) {
        match paused.read() {
            Some(DaemonMessage::State(state)) => {
                seen.push(state.tunnels.into_iter().map(|t| t.id).collect());
            }
            other => panic!("{other:?}"),
        }
    }
    // More than 40 states were made.
    assert!(seen.len() <= 4, "{} states", seen.len());
}

/// Takes more than a minute: `cargo test -- --ignored`.
#[test]
#[ignore = "takes more than a minute"]
fn a_daemon_with_a_connection_stays_without_clients() {
    let world = World::new();
    let tunnel = world.forward(program("hello"));
    let daemon = world.home.daemons();
    thread::sleep(Duration::from_secs(66));
    assert_eq!(world.home.daemons(), daemon);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
    // It kept scanning, so what it knows is fresh.
    let state = world.state();
    let scan = &host(&state, HOST).scan;
    let Scan::Done { scanned_at, .. } = *scan else {
        panic!("{scan:?}");
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    assert!(now.as_secs() - scanned_at < 20);
}

/// The commands that go through a master never look at the user's own files, even when the
/// master is gone and ssh goes on by itself.
#[test]
fn a_control_command_never_reads_the_users_files() {
    let home = StateDir::new();
    let output = app::ssh::control(&home.dir.join("no%dsocket"))
        .args(["-vvv", "--", "x", "true"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(255));
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(!log.contains("/.ssh"), "{log}");
    assert!(!log.contains("/etc/ssh"), "{log}");
    assert!(log.contains("no%dsocket"), "{log}");
}

#[test]
fn wrong_words_are_wrong_usage() {
    let home = StateDir::new();
    for args in [
        &["scan"][..],
        &["scan", "-oProxyCommand=x"],
        &["forward", "rig"],
        &["forward", "rig", "0"],
        &["forward", "rig", "80", "70000"],
        &["stop"],
        &["stop", "80", "--all"],
        &["status", "--all"],
        &["expose", "rig"],
        &["expose", "rig", "80", "0"],
        // Open to anyone only with both words, and only here.
        &["expose", "rig", "80", "--anyone"],
        &["expose", "rig", "80", "--yes"],
        &["forward", "rig", "80", "--anyone", "--yes"],
        &["stop", "--all", "--anyone", "--yes"],
        &["--anyone", "--yes"],
        &["--self-check", "status"],
    ] {
        let output = home.fwd(args).stderr(Stdio::piped()).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
    assert!(home.daemons().is_empty());
}

/// `fwd scan host | head -1` must not end with the text of a crash.
#[test]
fn a_reader_that_leaves_is_no_error() {
    let world = World::new();
    let mut scan = (world.home.fwd(&["scan", HOST]))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(BufReader::new(scan.stdout.take().unwrap()));
    let output = scan.wait_with_output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

fn ssh_log(world: &World) -> std::path::PathBuf {
    let folder = fs::read_dir(world.home.paths().state_dir.join("log")).unwrap();
    let mut files = folder.map(|file| file.unwrap().path());
    let is_ssh = |path: &std::path::PathBuf| path.to_str().unwrap().contains("/ssh-");
    files.find(is_ssh).expect("the log of ssh")
}

const MEGABYTE: usize = 1024 * 1024;

/// Both ssh and what it starts go on writing where the log ends then.
#[test]
fn the_log_of_ssh_has_a_limit() {
    // Before the login: a jump host that talks a lot, for example.
    let world = World::with(Rig::start(), |config| {
        let talks = "yes a-long-line | head -c 3000000 >&2; sleep 2; echo late >&2; exec sleep 60";
        config.replace("Host rig", &format!("Host rig\n  ProxyCommand {talks}"))
    });
    world.ok(&["status"]);
    let mut client = Raw::join(&world.home);
    client.start("a1", connect());
    wait_until("the last line is there", || {
        let folder = world.home.paths().state_dir.join("log");
        folder.exists()
            && fs::read_dir(folder).unwrap().count() > 1
            && fs::read(ssh_log(&world)).unwrap().ends_with(b"late\n")
    });
    let text = fs::read(ssh_log(&world)).unwrap();
    assert!(text.len() <= MEGABYTE, "{}", text.len());
    assert!(!text.contains(&0));
    let host_id = rig_id();
    let mut other = Raw::join(&world.home);
    assert!(is_done(&other.act("a2", Action::Disconnect { host_id })));

    // And while it is connected.
    let world = World::new();
    let dead = world.forward(free_port());
    let log = ssh_log(&world);
    let mut more = fs::OpenOptions::new().append(true).open(&log).unwrap();
    more.write_all(&vec![b'x'; 2 * MEGABYTE]).unwrap();
    let mut client = Raw::join(&world.home);
    let host_id = Some(rig_id());
    assert!(is_done(&client.act("a1", Action::Scan { host_id })));
    assert_eq!(
        fs::read(&log).unwrap().iter().find(|&&byte| byte == b'x'),
        None
    );
    // Nobody listens there, which ssh writes down.
    ask(dead.local_port);
    wait_until("ssh writes again", || {
        let text = fs::read(&log).unwrap();
        String::from_utf8_lossy(&text).contains("open failed") && !text.contains(&0)
    });
}
