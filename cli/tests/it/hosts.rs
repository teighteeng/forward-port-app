//! The list of hosts, through the real daemon: the config, settings, checks, added and hidden
//! hosts.

use std::fs;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use app::proto::action::Action;
use app::proto::reply::{Error, Field, ValueProblem};
use app::proto::state::*;
use app::proto::{ClientKind, DaemonMessage, HostId, Outcome, State};

use crate::client::{Raw, is_done, signal, wait_until};
use crate::rig::{HOST, Rig, StateDir, user, write_ssh_config};
use crate::tunnels::{World, ask, program};

/// A client with a screen. Starts the daemon.
fn screen(home: &StateDir) -> Raw {
    assert!(home.fwd(&["status"]).output().unwrap().status.success());
    let mut client = Raw::join_as(home, ClientKind::Tui);
    assert!(is_done(&client.act("list", list(Some(true)))));
    client
}

/// No host, and what it says about the list.
fn list(shows_list: Option<bool>) -> Action {
    Action::ShowHost {
        host_id: None,
        shows_list,
    }
}

fn find<'a>(state: &'a State, name: &str) -> Option<&'a Host> {
    state.hosts.iter().find(|host| host.id.0 == name)
}

fn get<'a>(state: &'a State, name: &str) -> &'a Host {
    find(state, name).unwrap_or_else(|| panic!("no {name}"))
}

fn names(state: &State) -> Vec<&str> {
    state.hosts.iter().map(|host| host.name.as_str()).collect()
}

fn show(name: &str) -> Action {
    Action::ShowHost {
        host_id: Some(name.into()),
        shows_list: Some(true),
    }
}

fn add(name: &str, address: &str, port: u16) -> Action {
    Action::AddHost {
        name: name.into(),
        address: address.into(),
        port,
        user: user(),
        key_file: None,
        jump_host: None,
    }
}

fn through(action: Action, jump: &str) -> Action {
    match action {
        Action::AddHost {
            name,
            address,
            port,
            user,
            key_file,
            ..
        } => Action::AddHost {
            name,
            address,
            port,
            user,
            key_file,
            jump_host: Some(jump.into()),
        },
        _ => panic!("not a new host"),
    }
}

fn error(outcome: Outcome) -> Error {
    match outcome {
        Outcome::Failed { error, .. } => error,
        done => panic!("{done:?}"),
    }
}

fn invalid(field: Field, problem: ValueProblem) -> Error {
    Error::InvalidValue { field, problem }
}

fn config_of(home: &StateDir) -> PathBuf {
    home.paths().ssh_config.unwrap()
}

/// Accepts and counts connections.
fn counter() -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let count = Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    thread::spawn(move || {
        for _ in listener.incoming() {
            counted.fetch_add(1, Ordering::Relaxed);
        }
    });
    (port, count)
}

#[test]
fn the_state_has_the_settings_and_who_can_be_reached() {
    let (port, _) = counter();
    let home = StateDir::with_files(
        &format!(
            "Include more
Host open
  Port {port}
Host closed
  Port 1
Host behind
  Port {port}
  ProxyJump open
Host by_command
  Port {port}
  ProxyCommand false
Host pattern-*
  User nobody
"
        ),
        &[("more", "Host included\n  User somebody\n  Port 1\n")],
    );
    let all = ["included", "open", "closed", "behind", "by_command"];
    // Nobody looks, so nothing is read and nothing is tried.
    let mut command = {
        home.fwd(&["status"]).output().unwrap();
        Raw::join(&home)
    };
    assert_eq!(names(command.state.as_ref().unwrap()), all);
    assert!(is_done(&command.act("a1", Action::Scan { host_id: None })));
    let state = command.state.clone().unwrap();
    assert!(state.hosts.iter().all(|host| host.target.is_none()));

    let mut client = screen(&home);
    let state = client.wait_for_state(|state| {
        let checked = |name| get(state, name).reach != Reach::NotChecked;
        let read = state.hosts.iter().all(|host| host.target.is_some());
        read && ["included", "open", "closed"].into_iter().all(checked)
    });
    let target = |name| get(&state, name).target.clone().unwrap();
    assert_eq!(target("included").user, "somebody".into());
    assert_eq!(target("open").address, "127.0.0.1".into());
    assert_eq!(
        (target("open").port, target("open").jump_host),
        (port, None)
    );
    assert_eq!(target("behind").jump_host, Some("open".into()));
    let reach = all.map(|name| get(&state, name).reach);
    use Reach::*;
    let expected = [Unreachable, Reachable, Unreachable, NotChecked, NotChecked];
    assert_eq!(reach, expected);
}

#[test]
fn a_host_is_checked_once_a_minute_and_only_while_the_list_shows() {
    let (port, count) = counter();
    let home = StateDir::with_config(&format!("Host one\n  Port {port}\n"));
    assert!(home.fwd(&["status"]).output().unwrap().status.success());
    let mut client = Raw::join_as(&home, ClientKind::MenuBar);
    // A client that says nothing about its list does not show it.
    client.wait_for_state(|state| get(state, "one").target.is_some());
    thread::sleep(Duration::from_millis(2500));
    assert!(is_done(&client.act("l1", list(None))));
    assert!(is_done(&client.act("l2", Action::Scan { host_id: None })));
    thread::sleep(Duration::from_millis(2500));
    assert_eq!(count.load(Ordering::Relaxed), 0);

    assert!(is_done(&client.act("l3", list(Some(true)))));
    client.wait_for_state(|state| get(state, "one").reach == Reach::Reachable);
    for n in 0..5 {
        client.act(&format!("a{n}"), Action::Scan { host_id: None });
        thread::sleep(Duration::from_millis(600));
    }
    assert_eq!(count.load(Ordering::Relaxed), 1);

    // Another address is another question, but nobody looks at the list now.
    assert!(is_done(&client.act("b1", list(Some(false)))));
    let (other_port, other_count) = counter();
    write_ssh_config(
        &config_of(&home),
        &format!("Host one\n  Port {other_port}\n"),
    );
    let is_new = |state: &State| get(state, "one").target.as_ref().unwrap().port == other_port;
    let state = client.wait_for_state(is_new);
    assert_eq!(get(&state, "one").reach, Reach::NotChecked);
    thread::sleep(Duration::from_millis(2500));
    assert_eq!(other_count.load(Ordering::Relaxed), 0);
    assert!(is_done(&client.act("b2", show("one"))));
    client.wait_for_state(|state| get(state, "one").reach == Reach::Reachable);
    // The system accepts the connection before the thread that counts gets to see it.
    wait_until("it was checked", || {
        other_count.load(Ordering::Relaxed) == 1
    });
}

/// `ssh -G` runs these commands, so it is only called for a host that the user picks.
#[test]
fn with_a_command_in_the_config_only_the_picked_host_is_read() {
    let home = StateDir::new();
    let marker = home.dir.join("ran");
    let plain = "Host one two three\n  Port 1\n";
    let with_command = format!(
        "{plain}Match exec \"echo %n >> {}\"\n  User found\n",
        marker.display()
    );
    let config = config_of(&home);
    write_ssh_config(&config, &with_command);
    // The check of the test config has run it too.
    let _ = fs::remove_file(&marker);
    let ran = || fs::read_to_string(&marker).unwrap_or_default();

    let mut client = screen(&home);
    thread::sleep(Duration::from_secs(1));
    assert_eq!(ran(), "");
    assert!(is_done(&client.act("a1", show("two"))));
    let state = client.wait_for_state(|state| get(state, "two").reach != Reach::NotChecked);
    assert_eq!(
        get(&state, "two").target.as_ref().unwrap().user,
        "found".into()
    );
    for name in ["one", "three"] {
        let host = get(&state, name);
        assert_eq!((&host.target, host.reach), (&None, Reach::NotChecked));
    }
    assert!(is_done(&client.act("a2", show("two"))));
    thread::sleep(Duration::from_millis(2500));
    assert_eq!(ran(), "two\n", "it is read once");

    // Without the command all are read, and when it comes back the others are forgotten.
    write_ssh_config(&config, plain);
    let all = |state: &State| state.hosts.iter().all(|host| host.target.is_some());
    client.wait_for_state(all);
    let _ = fs::remove_file(&marker);
    // Written in one step: the check of a test config would run the command.
    let new = home.dir.join("new_config");
    write_ssh_config(&new, &with_command);
    let _ = fs::remove_file(&marker);
    fs::rename(&new, &config).unwrap();
    client.wait_for_state(|state| get(state, "one").target.is_none());
    client.wait_for_state(|state| {
        let target = get(state, "two").target.as_ref();
        target.is_some_and(|target| target.user == "found".into())
    });
    assert_eq!(ran(), "two\n");
}

#[test]
fn a_host_that_leaves_the_config_stays_until_it_is_disconnected() {
    let world = World::new();
    let home = &world.home;
    let tunnel = world.forward(program("hello"));
    let mut client = screen(home);
    let before = get(client.state.as_ref().unwrap(), HOST).clone();
    write_ssh_config(&config_of(home), "Host other\n");
    let state = client.wait_for_state(|state| find(state, "other").is_some());
    let host = get(&state, HOST);
    assert_eq!(
        (&host.id, &host.connection),
        (&before.id, &before.connection)
    );
    assert_eq!(state.tunnels[0].id, tunnel.id);
    assert_eq!(ask(tunnel.local_port).as_deref(), Some("hello"));

    // Back again, it is the same host.
    write_ssh_config(&config_of(home), &world.rig.client_config());
    client.wait_for_state(|state| find(state, "other").is_none());
    assert_eq!(client.state.as_ref().unwrap().hosts.len(), 1);

    // A tunnel that ended keeps its row too, but ssh would take the name for an address now.
    write_ssh_config(&config_of(home), "Host other\n");
    client.wait_for_state(|state| find(state, "other").is_some());
    signal(home.masters()[0], "-KILL");
    client.wait_for_state(|state| state.tunnels[0].status == TunnelStatus::Stopped);
    let start = Action::Start {
        tunnel_id: tunnel.id.clone(),
    };
    let reason = ConnectFailure::NameNotFound;
    assert_eq!(
        error(client.act("a1", start)),
        Error::NotConnected { reason }
    );
    assert!(home.masters().is_empty());
    let state = client.state.clone().unwrap();
    assert_eq!(state.tunnels[0].status, TunnelStatus::Stopped);

    let disconnect = Action::Disconnect {
        host_id: HOST.into(),
    };
    assert!(is_done(&client.act("a2", disconnect)));
    client.wait_for_state(|state| names(state) == ["other"]);
}

/// Against a user's config that has something else for the same name.
#[test]
fn an_added_host_is_what_was_typed() {
    let rig = Rig::start();
    let known_hosts = rig.dir.join("known_hosts");
    let world = World::with(rig, |config| {
        format!(
            "Host by*
  HostName 127.0.0.9
  User wrong
  Port 1
  IdentitiesOnly no
  UserKnownHostsFile {}
{config}",
            known_hosts.display()
        )
    });
    let (home, rig) = (&world.home, &world.rig);
    let config = fs::read(config_of(home)).unwrap();
    let keys = home.dir.join("home/keys");
    fs::create_dir(&keys).unwrap();
    let key = keys.join("my 100% \"key\" %d");
    fs::copy(rig.dir.join("client_key"), &key).unwrap();

    let mut client = screen(home);
    let new = |name: &str, key_file: Option<String>| Action::AddHost {
        name: name.into(),
        address: "127.0.0.1".into(),
        port: rig.port,
        user: user(),
        key_file,
        jump_host: None,
    };
    let typed = "~/keys/my 100% \"key\" %d".to_string();
    let absolute = key.to_str().unwrap().to_string();
    for (n, name, key_file) in [(1, "byhand", typed), (2, "bypath", absolute)] {
        let outcome = client.act(&format!("a{n}"), new(name, Some(key_file)));
        let expected = Outcome::Done {
            tunnel_id: None,
            host_id: Some(name.into()),
        };
        assert_eq!(outcome, expected);
        let host = get(client.state.as_ref().unwrap(), name);
        let target = host.target.clone().unwrap();
        assert_eq!(host.source, HostSource::Added);
        assert_eq!(target.address, "127.0.0.1".into());
        assert_eq!(
            (target.port, target.user),
            (rig.port, user().as_str().into())
        );
        // It really connects, with that key.
        let host_id = HostId::from(name);
        let connected = client.act(&format!("b{n}"), Action::Connect { host_id });
        assert!(is_done(&connected), "{connected:?}");
    }
    // Through one that was added, which the ssh for the jump has to know too.
    let last = through(new("bylast", Some(key.to_str().unwrap().into())), "byhand");
    assert!(is_done(&client.act("c1", last)));
    let connect = Action::Connect {
        host_id: "bylast".into(),
    };
    let connected = client.act("c2", connect);
    assert!(is_done(&connected), "{connected:?}");

    let remove = |name: &str| Action::RemoveHost {
        host_id: name.into(),
    };
    // Connected, used by another one, from the config, not there.
    let refused = [
        ("bypath", Error::NotPossible),
        ("byhand", Error::NotPossible),
        (HOST, Error::NotPossible),
        ("nobody", Error::NotFound),
    ];
    for (n, (name, expected)) in refused.into_iter().enumerate() {
        assert_eq!(error(client.act(&format!("d{n}"), remove(name))), expected);
    }
    assert!(is_done(&client.act("e1", Action::StopAll)));
    assert_eq!(
        error(client.act("e2", remove("byhand"))),
        Error::NotPossible
    );

    // They are still there after a restart, and the user's config never changed.
    drop(client);
    signal(home.daemons()[0], "-TERM");
    wait_until("it is gone", || home.daemons().is_empty());
    let mut client = screen(home);
    let state = client.state.clone().unwrap();
    assert_eq!(names(&state), [HOST, "byhand", "bypath", "bylast"]);
    assert!(state.hosts.iter().all(|host| !host.also_in_ssh_config));

    // The user's config gets one of the names: still the added one, and it says so.
    let twice = [&config[..], b"\nHost byhand\n  HostName 127.0.0.8\n"].concat();
    fs::write(config_of(home), twice).unwrap();
    let state = client.wait_for_state(|state| get(state, "byhand").also_in_ssh_config);
    assert_eq!(names(&state), [HOST, "byhand", "bypath", "bylast"]);
    let added = get(&state, "byhand");
    assert_eq!(added.source, HostSource::Added);
    assert_eq!(added.target.clone().unwrap().address, "127.0.0.1".into());
    assert!(!get(&state, "bypath").also_in_ssh_config);
    fs::write(config_of(home), &config).unwrap();
    client.wait_for_state(|state| !get(state, "byhand").also_in_ssh_config);
    for (n, name) in ["bylast", "byhand", "bypath"].into_iter().enumerate() {
        assert!(is_done(&client.act(&format!("f{n}"), remove(name))));
    }
    assert_eq!(names(client.state.as_ref().unwrap()), [HOST]);
    let own = fs::read_to_string(home.paths().own_ssh_config()).unwrap();
    client.act("g1", Action::Scan { host_id: None });
    assert_eq!(fs::read(config_of(home)).unwrap(), config);
    let left = fs::read_dir(home.paths().state_dir).unwrap();
    let left: Vec<_> = left.map(|file| file.unwrap().file_name()).collect();
    assert!(
        !left
            .iter()
            .any(|name| name.to_str().unwrap().contains("trial")),
        "{left:?} {own}"
    );
}

#[test]
fn a_host_that_is_not_right_is_refused_with_its_field() {
    let marker = |home: &StateDir| home.dir.join("evil");
    let home = StateDir::with_config(
        "Host taken
Host loops
  ProxyJump later
Host round
  ProxyJump about
Host about
  ProxyJump round
",
    );
    let mut client = screen(&home);
    let evil = format!("ProxyCommand touch {}", marker(&home).display());
    let line = format!("127.0.0.1\n  {evil}");
    let key = |path: String| match add("web", "127.0.0.1", 1) {
        Action::AddHost {
            name,
            address,
            port,
            user,
            ..
        } => Action::AddHost {
            name,
            address,
            port,
            user,
            key_file: Some(path),
            jump_host: None,
        },
        _ => unreachable!(),
    };
    use Field::*;
    use ValueProblem::*;
    let web = || add("web", "127.0.0.1", 1);
    let folder = home.dir.to_str().unwrap().to_string();
    let cases = [
        (add("-oProxyCommand=x", "127.0.0.1", 1), Name, NotAllowed),
        (add("", "127.0.0.1", 1), Name, Empty),
        (add("taken", "127.0.0.1", 1), Name, Taken),
        (add("web", &line, 1), Address, NotAllowed),
        (add("web", "-oProxyCommand=x", 1), Address, NotAllowed),
        (add("web", "127.0.0.1", 0), Port, NotAllowed),
        (key(format!("/a\n  {evil}")), KeyFile, NotAllowed),
        (key("~/no-such-key".into()), KeyFile, NotFound),
        (key(folder), KeyFile, NotAllowed),
        (through(web(), "nobody"), JumpHost, NotFound),
        (through(web(), "a,b"), JumpHost, NotAllowed),
        // Itself, a host that comes back here, and a circle that is there already.
        (through(web(), "web"), JumpHost, NotFound),
        (
            through(add("later", "127.0.0.1", 1), "loops"),
            JumpHost,
            NotAllowed,
        ),
        (through(web(), "round"), JumpHost, NotAllowed),
    ];
    for (n, (action, field, problem)) in cases.into_iter().enumerate() {
        let said = format!("{action:?}");
        let refused = error(client.act(&format!("a{n}"), action));
        assert_eq!(refused, invalid(field, problem), "{said}");
    }
    assert!(!home.paths().hosts_file().exists());
    assert!(!marker(&home).exists());
    // The same one twice at once: only one of them gets the name.
    client.start("b1", web());
    client.start("b2", web());
    // Each is tried out by itself, so either can be the first to end.
    let mut outcomes = vec![];
    while outcomes.len() < 2 {
        match client.read() {
            Some(DaemonMessage::Reply { outcome, .. }) => outcomes.push(outcome),
            Some(DaemonMessage::State(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        outcomes.iter().filter(|outcome| is_done(outcome)).count(),
        1
    );
}

#[test]
fn a_hidden_host_stays_hidden_and_shows_again() {
    let home = StateDir::with_config("Host one two\n  Port 1\n");
    let mut client = screen(&home);
    let hide = |hidden| Action::HideHost {
        host_id: "one".into(),
        hidden,
    };
    assert!(is_done(&client.act("a1", hide(true))));
    assert!(get(client.state.as_ref().unwrap(), "one").hidden);
    assert!(!get(client.state.as_ref().unwrap(), "two").hidden);
    drop(client);
    signal(home.daemons()[0], "-TERM");
    wait_until("it is gone", || home.daemons().is_empty());
    let mut client = screen(&home);
    assert!(get(client.state.as_ref().unwrap(), "one").hidden);
    assert!(is_done(&client.act("a1", hide(false))));
    assert!(!get(client.state.as_ref().unwrap(), "one").hidden);
    let unknown = Action::HideHost {
        host_id: "x".into(),
        hidden: true,
    };
    assert_eq!(error(client.act("a2", unknown)), Error::NotFound);
}

#[test]
fn a_hosts_file_of_a_newer_build_is_left_alone() {
    let home = StateDir::with_config("Host one\n  Port 1\n");
    home.paths().make_state_dir().unwrap();
    let file = home.paths().hosts_file();
    for (text, problem) in [
        (r#"{"version":99,"hosts":[]}"#, FileProblem::NeedsNewerBuild),
        ("{", FileProblem::Damaged),
    ] {
        fs::write(&file, text).unwrap();
        let mut client = screen(&home);
        let state = client.wait_for_state(|state| state.hosts_file_problem == Some(problem));
        assert_eq!(names(&state), ["one"]);
        let hide = Action::HideHost {
            host_id: "one".into(),
            hidden: true,
        };
        let new = add("web", "127.0.0.1", 1);
        for (id, action) in [("a1", hide), ("a2", new)] {
            assert_eq!(error(client.act(id, action)), Error::CannotSave);
        }
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }
    let log = fs::read_to_string(home.paths().daemon_log()).unwrap();
    assert!(log.contains("newer build"), "{log}");

    // It is used as soon as it is right.
    fs::remove_file(&file).unwrap();
    let mut client = screen(&home);
    client.wait_for_state(|state| state.hosts_file_problem.is_none());
    assert!(is_done(&client.act("a1", add("web", "127.0.0.1", 1))));

    // Nothing is added when it cannot be saved.
    let text = fs::read(&file).unwrap();
    let state_dir = home.paths().state_dir;
    let mode = |mode| {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&state_dir, fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o500);
    let outcome = client.act("a2", add("web2", "127.0.0.1", 1));
    mode(0o700);
    assert_eq!(error(outcome), Error::CannotSave);
    assert_eq!(fs::read(&file).unwrap(), text);
}

/// Eight hosts that do not answer must not hold up the daemon.
#[test]
fn slow_checks_block_nobody() {
    use std::os::fd::AsRawFd;
    let full = TcpListener::bind("127.0.0.1:0").unwrap();
    // SAFETY: a plain system call on an open socket. Room for very few connections, which nobody
    // takes. For macOS, 0 would mean as many as it allows.
    assert_eq!(unsafe { libc::listen(full.as_raw_fd(), 1) }, 0);
    let address = full.local_addr().unwrap();
    let wait = Duration::from_millis(300);
    let mut waiting = Vec::new();
    while let Ok(stream) = TcpStream::connect_timeout(&address, wait) {
        waiting.push(stream);
        assert!(waiting.len() < 100, "it is never full");
    }
    let hosts = "Host h1 h2 h3 h4 h5 h6 h7 h8\n  Port ";
    let home = StateDir::with_config(&format!("{hosts}{}\n", address.port()));
    let mut client = screen(&home);
    client.wait_for_state(|state| state.hosts.iter().all(|host| host.target.is_some()));
    let started = Instant::now();
    // Actions that wait for nothing but the daemon itself: it answers them while the checks run.
    let mut answers = 0;
    let is_checked = |state: &State| {
        let mut hosts = state.hosts.iter();
        hosts.all(|host| host.reach == Reach::Unreachable)
    };
    while !client.state.as_ref().is_some_and(is_checked) {
        assert!(is_done(
            &client.act(&format!("a{answers}"), list(Some(true)))
        ));
        answers += 1;
        thread::sleep(Duration::from_millis(50));
        // One after the other, the checks would take 24 seconds.
        assert!(started.elapsed() < Duration::from_secs(18));
    }
    // About 50 on a machine with nothing else to do.
    assert!(answers >= 10, "only {answers} answers");
}
