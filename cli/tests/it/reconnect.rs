//! Connections that end by themselves and come back by themselves. Nobody is ever asked, and the
//! log of sshd counts the logins, because servers punish repeated failures.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::{Action, CheckCause, OpenTo};
use app::proto::state::*;
use app::proto::{Answer, ClientKind, ClientMessage, Secret, State};

use crate::client::{Raw, is_done, signal, wait_until};
use crate::crash::{assert_as_shown, is_connected, journal};
use crate::exposes::{
    self, PATIENCE, PUBLIC, get, open, open_ports, patient_program, prompt, who, world,
};
use crate::rig::{HOST, Rig, write_private};
use crate::tunnels::{World, ask, config_port, host, program, start_with_ssh};

fn screen(world: &World) -> Raw {
    world.ok(&["status"]);
    let client = Raw::join_as(&world.home, ClientKind::Tui);
    client.stream.set_read_timeout(Some(PATIENCE)).unwrap();
    client
}

fn connection(state: &State) -> Connection {
    host(state, HOST).connection.clone()
}

fn is_open(state: &State) -> bool {
    let mut tunnels = state.tunnels.iter();
    tunnels.all(|tunnel| tunnel.status == TunnelStatus::Open)
}

fn reconnecting(attempt: u32) -> Connection {
    let cause = DropCause::ConnectionLost;
    Connection::Reconnecting { attempt, cause }
}

fn logins(world: &World) -> usize {
    world.rig.log().matches("Accepted publickey").count()
}

/// Connections that sshd has seen, whatever became of them.
fn tries(world: &World) -> usize {
    world.rig.log().matches("Connection from ").count()
}

/// Needed for [`tries`].
const VERBOSE: &str = "LogLevel VERBOSE";

#[test]
fn a_killed_connection_comes_back_with_its_tunnels() {
    let world = World::new();
    let forward = world.forward(program("hello"));
    let mut client = screen(&world);
    let expose = open(&mut client, program("exposed"), OpenTo::ServerOnly);
    let dropped = Instant::now();
    signal(world.master(), "-KILL");
    let state = client.wait_for_state(|state| !is_connected(state));
    assert_eq!(connection(&state), reconnecting(1));
    assert_eq!(host(&state, HOST).scan, Scan::NotScanned);
    for tunnel in &state.tunnels {
        assert_eq!(tunnel.status, TunnelStatus::Reconnecting);
    }
    assert_eq!(who(get(&state, &expose.id)), WhoCanConnect::Nobody);
    // The journal was first.
    let entries = journal(&world)["tunnels"].as_array().unwrap().clone();
    assert_eq!(entries.len(), 2);
    let is_waiting = |entry: &serde_json::Value| entry["phase"] == "waiting";
    assert!(entries.iter().all(is_waiting), "{entries:?}");
    assert_eq!(ask(forward.local_port), None);

    let state = client.wait_for_state(is_open);
    assert!(dropped.elapsed() > Duration::from_millis(900));
    let now = get(&state, &forward.id);
    assert_eq!(now.local_port, forward.local_port);
    assert_eq!(ask(now.local_port).as_deref(), Some("hello"));
    let now = get(&state, &expose.id);
    assert_eq!(now.server_port, expose.server_port);
    assert_eq!(who(now), WhoCanConnect::ServerOnly);
    assert_eq!(ask(now.server_port).as_deref(), Some("exposed"));
    assert_eq!(logins(&world), 2);
    assert_as_shown(&world);

    // It dropped again so soon that the pauses go on.
    signal(world.master(), "-KILL");
    client.wait_for_state(|state| connection(state) == reconnecting(2));
    client.wait_for_state(is_open);
}

/// The daemon crashes while the drop is news, before and after it has heard of it.
#[test]
fn a_crash_right_after_a_drop_loses_no_tunnel() {
    let try_out = |pause: u64| {
        let world = World::new();
        let tunnel = world.forward(program("hello"));
        let daemon = world.home.daemons()[0];
        signal(world.master(), "-KILL");
        thread::sleep(Duration::from_millis(pause));
        signal(daemon, "-KILL");
        let mut client = exposes::client(&world);
        let state = client.wait_for_state(|state| is_connected(state) && is_open(state));
        assert_eq!(state.tunnels.len(), 1, "{pause} ms");
        assert_eq!(state.tunnels[0].id, tunnel.id);
        assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
        assert_as_shown(&world);
    };
    thread::scope(|scope| {
        for pause in [0, 10, 30, 60] {
            scope.spawn(move || try_out(pause));
        }
    });
}

#[test]
fn a_server_that_stops_is_tried_with_longer_pauses() {
    let mut world = World::new();
    let tunnel = world.forward(program("hello"));
    let mut client = exposes::client(&world);
    world.rig.stop_server();
    let mut seen = vec![];
    for attempt in 1..=3 {
        client.wait_for_state(|state| connection(state) == reconnecting(attempt));
        seen.push(Instant::now());
    }
    // The second try comes 2 s after the first one, the third one after 5 more.
    let pause = seen[2] - seen[1];
    assert!(pause > Duration::from_millis(1900), "{pause:?}");
    assert_eq!(journal(&world)["tunnels"][0]["phase"], "waiting");
    world.rig.start_server_again("");
    let state = client.wait_for_state(is_open);
    assert!(seen[2].elapsed() > Duration::from_millis(4900));
    assert_eq!(state.tunnels[0].id, tunnel.id);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
    assert_eq!(logins(&world), 1);
}

/// It never sends a password, it does not insist, and the tunnel comes back with the login.
#[test]
fn a_server_that_wants_a_password_is_tried_once() {
    let mut world = World::new();
    let tunnel = world.forward(program("hello"));
    let mut client = screen(&world);
    world.rig.stop_server();
    let passwords = "Match all\n PubkeyAuthentication no\n PasswordAuthentication yes";
    world
        .rig
        .start_server_again(&format!("{VERBOSE}\n{passwords}"));
    let needs_login = |state: &State| connection(state) == Connection::NeedsLogin;
    let state = client.wait_for_state(needs_login);
    assert_eq!(state.tunnels[0].status, TunnelStatus::Stopped);
    assert!(state.tunnels[0].needs_look);
    thread::sleep(Duration::from_secs(4));
    assert_eq!(world.rig.log().matches("Failed password").count(), 0);
    assert_eq!(tries(&world), 1, "{}", world.rig.log());
    // Nobody was asked, although there is a screen.
    let id = client.act("a", Action::Scan { host_id: None });
    assert!(is_done(&id));
    assert_eq!(
        connection(client.state.as_ref().unwrap()),
        Connection::NeedsLogin
    );

    // A crash does not forget it either, and costs one more try.
    signal(world.home.daemons()[0], "-KILL");
    drop(client);
    let mut client = exposes::client(&world);
    client.wait_for_state(needs_login);
    assert_eq!(tries(&world), 2);

    world.rig.stop_server();
    world.rig.start_server_again("");
    let host_id = HOST.into();
    assert!(is_done(&client.act("b", Action::Connect { host_id })));
    let state = client.wait_for_state(is_open);
    assert_eq!(state.tunnels[0].id, tunnel.id);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
}

/// It can also be started by itself, stopped, or go with its host.
#[test]
fn a_tunnel_that_waits_for_a_login_can_be_started_and_stopped() {
    let mut world = World::new();
    let first = world.forward(program("first"));
    let second = world.forward(program("second"));
    let mut client = exposes::client(&world);
    world.rig.stop_server();
    world.rig.start_server_again("PubkeyAuthentication no");
    client.wait_for_state(|state| connection(state) == Connection::NeedsLogin);
    let start = Action::Start {
        tunnel_id: first.id.clone(),
    };
    assert!(!is_done(&client.act("a", start.clone())));
    let state = client.state.clone().unwrap();
    assert_eq!(state.tunnels.len(), 2);
    assert_eq!(connection(&state), Connection::NeedsLogin);
    assert!(
        state
            .tunnels
            .iter()
            .all(|it| it.status == TunnelStatus::Stopped)
    );

    let tunnel_id = second.id.clone();
    assert!(is_done(&client.act("b", Action::Stop { tunnel_id })));
    assert_eq!(journal(&world)["tunnels"].as_array().unwrap().len(), 1);
    world.rig.stop_server();
    world.rig.start_server_again("");
    assert!(is_done(&client.act("c", start)));
    let state = client.state.clone().unwrap();
    assert!(is_open(&state) && state.tunnels.len() == 1);
    assert_eq!(ask(first.local_port).as_deref(), Some("first"));
}

#[test]
fn a_changed_host_key_ends_the_tries() {
    let mut world = World::new();
    world.forward(program("hello"));
    let mut client = exposes::client(&world);
    world.rig.stop_server();
    world.rig.new_host_key();
    world.rig.start_server_again(VERBOSE);
    let state = client
        .wait_for_state(|state| matches!(connection(state), Connection::HostKeyChanged { .. }));
    assert_eq!(state.tunnels[0].status, TunnelStatus::Stopped);
    thread::sleep(Duration::from_secs(4));
    assert_eq!(tries(&world), 1, "{}", world.rig.log());
    assert_eq!(logins(&world), 0);
}

/// The server has not noticed the end of the connection yet, so it still has our port.
#[test]
fn a_server_port_that_is_still_ours_is_tried_again() {
    let world = world(PUBLIC);
    let mut client = exposes::client(&world);
    let forward = world.forward(program("other"));
    let tunnel = open(&mut client, program("hello"), OpenTo::Anyone);
    let old = exposes::process_with_port(tunnel.server_port);
    signal(old, "-STOP");
    signal(world.master(), "-KILL");
    client.wait_for_state(|state| !is_connected(state));
    // The others do not wait for it.
    let state = client.wait_for_state(|state| {
        is_connected(state) && get(state, &forward.id).status == TunnelStatus::Open
    });
    let status = &get(&state, &tunnel.id).status;
    assert!(matches!(
        status,
        TunnelStatus::Checking | TunnelStatus::Reconnecting
    ));
    // Several tries, and between them it waits.
    for _ in 0..2 {
        let status = |state: &State| get(state, &tunnel.id).status.clone();
        client.wait_for_state(|state| status(state) == TunnelStatus::Checking);
        let state = client.wait_for_state(|state| status(state) == TunnelStatus::Reconnecting);
        assert_eq!(who(get(&state, &tunnel.id)), WhoCanConnect::Nobody);
    }

    signal(old, "-CONT");
    let state = client.wait_for_state(is_open);
    let now = get(&state, &tunnel.id);
    assert_eq!(
        (now.server_port, who(now)),
        (tunnel.server_port, WhoCanConnect::Anyone)
    );
    assert_eq!(
        (&now.program, &now.program_before),
        (&tunnel.program, &None)
    );
    assert_eq!(ask(tunnel.server_port).as_deref(), Some("hello"));
    // All on one connection.
    assert_eq!(logins(&world), 2);
    assert_as_shown(&world);
}

/// Each time nobody knows whether its port is open, so the whole connection has to go. The healthy
/// tunnel does not pay for that without an end.
#[test]
fn a_tunnel_that_ends_the_connection_each_time_is_given_up() {
    let world = world(PUBLIC);
    let broken = world.rig.dir.join("broken");
    let script = format!(
        "#!/bin/sh\ncase \" $* \" in\n*\" -O forward -R \"*) [ -e {} ] && exit 1 ;;\nesac\n\
         exec /usr/bin/ssh \"$@\"\n",
        broken.display()
    );
    start_with_ssh(&world, &script);
    let mut client = exposes::client(&world);
    let healthy = world.forward(program("healthy"));
    let tunnel = open(&mut client, program("hello"), OpenTo::Anyone);
    fs::write(&broken, "").unwrap();
    signal(world.master(), "-KILL");
    let state = client.wait_for_state(|state| {
        let status = &get(state, &tunnel.id).status;
        matches!(status, TunnelStatus::Refused { .. })
    });
    let reason = Refusal::Other;
    let status = &get(&state, &tunnel.id).status;
    assert!(matches!(status, TunnelStatus::Refused { reason: it, .. } if *it == reason));
    client.wait_for_state(|state| get(state, &healthy.id).status == TunnelStatus::Open);
    // The first one, one after the kill, and one after each of the three.
    assert_eq!(logins(&world), 5);
    let master = world.master();
    thread::sleep(Duration::from_secs(3));
    assert_eq!(world.master(), master);
    assert_eq!(ask(healthy.local_port).as_deref(), Some("healthy"));
    assert_as_shown(&world);

    // The user can start it again.
    fs::remove_file(&broken).unwrap();
    let tunnel_id = tunnel.id.clone();
    assert!(is_done(&client.act("a", Action::Start { tunnel_id })));
    assert_as_shown(&world);
}

/// Then there is no reason to log in any more.
#[test]
fn the_last_stop_ends_the_tries() {
    let mut world = World::new();
    let tunnel = world.forward(program("hello"));
    let mut client = exposes::client(&world);
    world.rig.stop_server();
    client.wait_for_state(|state| connection(state) == reconnecting(2));
    let tunnel_id = tunnel.id.clone();
    assert!(is_done(&client.act("a", Action::Stop { tunnel_id })));
    client.wait_for_state(|state| connection(state) == Connection::NotConnected);
    world.rig.start_server_again(VERBOSE);
    thread::sleep(Duration::from_secs(3));
    assert_eq!(tries(&world), 0);
    assert!(world.state().tunnels.is_empty());
}

/// Without a tunnel there is nothing to bring back, except for somebody who looks at it.
#[test]
fn a_connection_without_a_tunnel_comes_back_for_a_screen_only() {
    let world = World::new();
    let mut client = screen(&world);
    let connect = || Action::Connect {
        host_id: HOST.into(),
    };
    assert!(is_done(&client.act("a", connect())));
    signal(world.master(), "-KILL");
    client.wait_for_state(|state| connection(state) == Connection::NotConnected);
    let show = |host_id| Action::ShowHost {
        host_id,
        shows_list: None,
    };
    client.act("b", show(Some(HOST.into())));
    assert!(is_done(&client.act("c", connect())));
    signal(world.master(), "-KILL");
    client.wait_for_state(|state| connection(state) == reconnecting(1));
    client.wait_for_state(is_connected);
    signal(world.master(), "-KILL");
    client.wait_for_state(|state| connection(state) == reconnecting(2));
    client.act("d", show(None));
    client.wait_for_state(|state| connection(state) == Connection::NotConnected);
}

/// Both hosts log in through the same jump host.
#[test]
fn hosts_behind_one_jump_host_log_in_one_after_the_other() {
    let world = World::with(Rig::start(), |config| {
        let one = config.replace("Host rig", "Host one\n  ProxyJump rig");
        let two = config.replace("Host rig", "Host two\n  ProxyJump rig");
        format!("{one}\n{two}\n{config}")
    });
    let mut client = screen(&world);
    for name in ["one", "two"] {
        let id = format!("a-{name}");
        let host_id = name.into();
        assert!(is_done(&client.act(&id, Action::Connect { host_id })));
        crate::crash::forward_from_any_port(&mut client, name, program("hello"));
    }
    let masters = world.home.masters();
    assert_eq!(masters.len(), 2);
    masters.iter().for_each(|&pid| signal(pid, "-KILL"));
    client.wait_for_state(|state| !is_open(state));
    client.wait_for_state(is_open);
    let log = fs::read_to_string(world.home.paths().daemon_log()).unwrap();
    let after = log.split("a connection dropped").last().unwrap();
    let words: Vec<_> = (after.lines())
        .filter_map(|line| line.split_once(' ').map(|(_, text)| text))
        .filter(|text| ["connecting again", "connected"].contains(text))
        .collect();
    assert_eq!(
        words,
        [
            "connecting again",
            "connected",
            "connecting again",
            "connected"
        ],
        "{log}"
    );
}

/// The stop ends the connection, because somebody still uses the port. The other tunnel can only
/// come back with a login, so the one who has pressed Stop is asked, and only that one.
#[test]
fn the_client_that_stops_a_tunnel_is_asked_for_the_others() {
    for answers in [true, false] {
        let world = exposes::world_that_asks();
        let mut client = screen(&world);
        let mut other = Raw::join_as(&world.home, ClientKind::MenuBar);
        let unlock = |client: &mut Raw, action: &str| {
            let question = prompt(client);
            assert_eq!(question.action_id, action.into());
            let text = Secret::new("secret".into());
            let (prompt_id, answer) = (question.id, Answer::Text { text });
            client.send(&ClientMessage::Answer { prompt_id, answer });
        };
        let host_id = HOST.into();
        client.start("a", Action::Connect { host_id });
        unlock(&mut client, "a");
        assert!(is_done(&client.wait_for("a")));
        let forward = world.forward(program("other"));
        let used = open(&mut client, patient_program(), OpenTo::ServerOnly);
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", used.server_port)).unwrap();
        std::io::Read::read_exact(&mut stream, &mut [0]).unwrap();

        let tunnel_id = used.id.clone();
        client.start("stop", Action::Stop { tunnel_id });
        if answers {
            unlock(&mut client, "stop");
            assert!(is_done(&client.wait_for("stop")));
            let state = client.wait_for_state(is_open);
            assert_eq!(state.tunnels.len(), 1);
            assert_eq!(ask(forward.local_port).as_deref(), Some("other"));
        } else {
            let question = prompt(&mut client);
            // The port is closed already, whatever the answer is.
            assert!(open_ports(&world).is_empty());
            let (prompt_id, answer) = (question.id, Answer::Cancel);
            client.send(&ClientMessage::Answer { prompt_id, answer });
            // The stop itself has worked.
            assert!(is_done(&client.wait_for("stop")));
            let state = client.state.clone().unwrap();
            assert_eq!(connection(&state), Connection::NeedsLogin);
            assert_eq!(state.tunnels.len(), 1);
            assert_eq!(state.tunnels[0].status, TunnelStatus::Stopped);
        }
        // It would fail to read a question.
        assert!(is_done(&other.act("x", Action::Scan { host_id: None })));
        other.wait_for_state(|state| state.tunnels.len() == 1);
    }
}

/// A key agent with a window for each signature, as with Touch ID. While it is `locked`, nobody is
/// there to answer.
struct Agent {
    real: Child,
    locked: Arc<AtomicBool>,
    /// How many windows it has opened.
    asked: Arc<AtomicUsize>,
}

impl Agent {
    /// In this folder, with this key.
    fn start(folder: &Path, key: &Path) -> Agent {
        fs::create_dir(folder).unwrap();
        let socket = folder.join("real");
        let mut agent = Command::new("ssh-agent");
        agent.arg("-D").arg("-a").arg(&socket).stdout(Stdio::null());
        let real = agent.spawn().unwrap();
        wait_until("the agent is there", || socket.exists());
        let mut add = Command::new("ssh-add");
        add.arg("-q").arg(key).env("SSH_AUTH_SOCK", &socket);
        assert!(add.status().unwrap().success());
        let (locked, asked) = (Arc::<AtomicBool>::default(), Arc::<AtomicUsize>::default());
        let listener = UnixListener::bind(folder.join("agent")).unwrap();
        let shared = (locked.clone(), asked.clone());
        thread::spawn(move || {
            for client in listener.incoming() {
                let (client, socket, shared) = (client.unwrap(), socket.clone(), shared.clone());
                thread::spawn(move || Self::serve(client, socket, &shared.0, &shared.1));
            }
        });
        Agent {
            real,
            locked,
            asked,
        }
    }

    fn serve(
        mut client: UnixStream,
        socket: PathBuf,
        locked: &AtomicBool,
        asked: &AtomicUsize,
    ) -> Option<()> {
        const SIGN: u8 = 13;
        fn message(from: &mut UnixStream) -> Option<Vec<u8>> {
            let mut size = [0; 4];
            from.read_exact(&mut size).ok()?;
            let mut text = vec![0; u32::from_be_bytes(size) as usize];
            from.read_exact(&mut text).ok()?;
            Some([&size[..], &text].concat())
        }
        let mut real = UnixStream::connect(socket).ok()?;
        loop {
            let request = message(&mut client)?;
            if request[4] == SIGN {
                asked.fetch_add(1, Ordering::SeqCst);
                if locked.load(Ordering::SeqCst) {
                    // Until ssh gives up.
                    return message(&mut client).map(drop);
                }
            }
            real.write_all(&request).ok()?;
            client.write_all(&message(&mut real)?).ok()?;
        }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.real.kill();
        let _ = self.real.wait();
    }
}

/// Long enough for two logins that hang and what is around them.
const TWO_LOGINS: Duration = Duration::from_secs(90);

/// Nobody is there to answer the window, so it does not come back all night. The jump host asks
/// for a signature too.
#[test]
fn an_agent_that_asks_somebody_is_not_asked_again_and_again() {
    thread::scope(|scope| {
        for name in [HOST, "behind"] {
            scope.spawn(move || {
                let mut agent = None;
                let rig = Rig::start_with(VERBOSE);
                let folder = rig.dir.join("agent");
                let key = rig.dir.join("client_key");
                let world = World::with(rig, |config| {
                    agent = Some(Agent::start(&folder, &key));
                    let public = folder.join("only.pub");
                    fs::copy(key.with_extension("pub"), &public).unwrap();
                    let own = format!("IdentityAgent {}/agent", folder.display());
                    let config = config
                        .replace(&key.display().to_string(), &public.display().to_string())
                        .replace("IdentityAgent none", &own);
                    let behind = config.replace("Host rig", "Host behind\n  ProxyJump rig");
                    format!("{config}\n{behind}")
                });
                let agent = agent.unwrap();
                let mut client = exposes::client(&world);
                client.stream.set_read_timeout(Some(TWO_LOGINS)).unwrap();
                let port = crate::crash::forward_from_any_port(&mut client, name, program("hello"));
                agent.locked.store(true, Ordering::SeqCst);
                agent.asked.store(0, Ordering::SeqCst);
                signal(world.master(), "-KILL");
                let needs_login =
                    |state: &State| host(state, name).connection == Connection::NeedsLogin;
                client.wait_for_state(needs_login);
                assert_eq!(agent.asked.load(Ordering::SeqCst), 2, "{name}");
                thread::sleep(Duration::from_secs(3));
                assert_eq!(agent.asked.load(Ordering::SeqCst), 2, "{name}");
                assert!(needs_login(&world.state()));

                // With somebody there.
                agent.locked.store(false, Ordering::SeqCst);
                let host_id = name.into();
                assert!(is_done(&client.act("a", Action::Connect { host_id })));
                client.wait_for_state(is_open);
                assert_eq!(ask(port).as_deref(), Some("hello"));
            });
        }
    });
}

/// The jump host is fine and the host behind it says nothing: that is no reason to need a login.
#[test]
fn a_host_that_is_silent_behind_its_jump_host_is_tried_again() {
    let mut target = Rig::start();
    let behind = target.client_config();
    let port: u16 = config_port(&behind).parse().unwrap();
    let world = World::with(Rig::start_with(VERBOSE), |config| {
        let behind = behind.replace("Host rig", "Host behind\n  ProxyJump rig");
        format!("{config}\n{behind}")
    });
    let mut client = exposes::client(&world);
    client.stream.set_read_timeout(Some(TWO_LOGINS)).unwrap();
    let local = crate::crash::forward_from_any_port(&mut client, "behind", program("hello"));
    target.stop_server();
    let silent = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let state = client.wait_for_state(|state| {
        let connection = &host(state, "behind").connection;
        assert_ne!(*connection, Connection::NeedsLogin);
        matches!(connection, Connection::Reconnecting { attempt: 3, .. })
    });
    assert_eq!(state.tunnels[0].status, TunnelStatus::Reconnecting);
    drop(silent);
    target.start_server_again("");
    client.wait_for_state(is_open);
    assert_eq!(ask(local).as_deref(), Some("hello"));
}

/// Each start of the program can open a page in the browser, so it does not go on for ever.
#[test]
fn a_proxy_command_that_fails_is_started_five_times() {
    let mut folder = PathBuf::new();
    let world = World::with(Rig::start(), |config| {
        let key = config
            .lines()
            .find_map(|line| line.trim().strip_prefix("IdentityFile "));
        folder = Path::new(key.unwrap()).parent().unwrap().join("proxy");
        fs::create_dir(&folder).unwrap();
        let script = "#!/bin/sh\necho >>DIR/count\n[ -e DIR/expired ] && exit 1\n\
                      exec nc \"$1\" \"$2\"\n";
        let script = script.replace("DIR", &folder.display().to_string());
        write_private(&folder.join("proxy"), &script);
        let mode = fs::Permissions::from_mode(0o700);
        fs::set_permissions(folder.join("proxy"), mode).unwrap();
        format!(
            "{config}\n  ProxyCommand {}/proxy %h %p\n",
            folder.display()
        )
    });
    let starts = || fs::read(folder.join("count")).map_or(0, |text| text.len());
    let tunnel = world.forward(program("hello"));
    let mut client = exposes::client(&world);
    client.stream.set_read_timeout(Some(TWO_LOGINS)).unwrap();
    fs::write(folder.join("expired"), "").unwrap();
    fs::remove_file(folder.join("count")).unwrap();
    signal(world.master(), "-KILL");
    let is_given_up = |state: &State| matches!(connection(state), Connection::Failed { .. });
    let state = client.wait_for_state(is_given_up);
    assert_eq!(starts(), 5);
    assert_eq!(state.tunnels[0].status, TunnelStatus::Stopped);
    assert!(state.tunnels[0].needs_look);
    assert_eq!(journal(&world)["tunnels"][0]["phase"], "waiting");

    // A wake starts it again.
    fs::remove_file(folder.join("expired")).unwrap();
    let cause = CheckCause::WokeUp;
    assert!(is_done(
        &client.act("a", Action::CheckConnections { cause })
    ));
    let state = client.state.clone().unwrap();
    assert_eq!(state.tunnels[0].status, TunnelStatus::Reconnecting);
    client.wait_for_state(is_open);
    assert_eq!(starts(), 6);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));
}
