//! Logins that ask something: through the real daemon, helper and ssh, against a throwaway sshd.
//! Its log counts the wrong passwords. It runs without root, so it accepts no password at all.

#[cfg(target_os = "linux")]
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;
#[cfg(target_os = "linux")]
use std::process::{Child, Stdio};
use std::thread;
use std::time::Duration;

#[cfg(target_os = "linux")]
use app::askpass::{SOCKET, TOKEN};
#[cfg(target_os = "linux")]
use app::proto::ForeignText;
use app::proto::action::Action;
use app::proto::prompt::Question;
use app::proto::reply::Error;
use app::proto::state::*;
use app::proto::{Answer, ClientKind, ClientMessage, DaemonMessage, Outcome, Prompt, Secret};

use crate::client::{Raw, is_done, signal, wait_until};
use crate::rig::{
    HOST, Rig, StateDir, free_port, locked_key, user, write_private, write_ssh_config,
};
use crate::tunnels::{World, config_port, host};

/// What the user types. No file may ever hold it.
const TYPED: &str = "typed-marker-5d1c";

/// Without its key, `rig` asks for a password, which is always wrong.
fn password_world() -> World {
    let rig = Rig::start_with("Match all\n  PasswordAuthentication yes");
    World::with(rig, |config| {
        let config = config.replace("/client_key", "/host_key");
        let port = config.lines().find(|line| line.contains("Port ")).unwrap();
        format!(
            "{config}
Host behind
  HostName 127.0.0.1
{port}
  ProxyJump rig
Host other
  HostName 127.0.0.1
{port}
  UserKnownHostsFile {known}
",
            known = config
                .lines()
                .find_map(|line| line.trim().strip_prefix("UserKnownHostsFile "))
                .unwrap()
        )
    })
}

fn screen(home: &StateDir, kind: ClientKind) -> Raw {
    if home.daemons().is_empty() {
        assert!(home.fwd(&["status"]).status().unwrap().success());
    }
    Raw::join_as(home, kind)
}

fn connect(name: &str) -> Action {
    let host_id = name.into();
    Action::Connect { host_id }
}

/// Until the daemon has so many. A client only sees the first one that is open.
#[cfg(target_os = "linux")]
fn wait_for_questions(world: &World, count: usize) {
    wait_until("the question is there", || {
        let log = fs::read_to_string(world.home.paths().daemon_log()).unwrap_or_default();
        log.matches("a login asks a question").count() >= count
    });
}

/// Reads on until a question comes.
fn prompt(client: &mut Raw) -> Prompt {
    loop {
        match client.read() {
            Some(DaemonMessage::State(state)) => client.state = Some(state),
            Some(DaemonMessage::Prompt(prompt)) => return prompt,
            other => panic!("not a question: {other:?}"),
        }
    }
}

fn ask(client: &mut Raw, name: &str) -> Prompt {
    client.start("a1", connect(name));
    let prompt = prompt(client);
    assert_eq!(prompt.action_id, "a1".into());
    assert_eq!(prompt.host_id, name.into());
    prompt
}

fn answer(client: &mut Raw, prompt: &Prompt, answer: Answer) {
    let prompt_id = prompt.id.clone();
    client.send(&ClientMessage::Answer { prompt_id, answer });
}

fn type_in(client: &mut Raw, prompt: &Prompt, text: &str) {
    let text = Secret::new(text.into());
    answer(client, prompt, Answer::Text { text });
}

fn error(outcome: Outcome) -> Error {
    match outcome {
        Outcome::Failed { error, .. } => error,
        done => panic!("{done:?}"),
    }
}

fn connection(client: &Raw, name: &str) -> Connection {
    host(client.state.as_ref().unwrap(), name)
        .connection
        .clone()
}

const CANCELLED: Error = Error::LoginCancelled { timed_out: None };

fn refused() -> Error {
    let reason = ConnectFailure::LoginRefused;
    Error::NotConnected { reason }
}

/// Every ssh of this world.
fn login_processes(world: &World) -> Vec<String> {
    let folder = format!("{}/", world.home.paths().state_dir.display());
    let ps = Command::new("ps")
        .args(["-A", "-o", "args="])
        .output()
        .unwrap();
    let ps = String::from_utf8_lossy(&ps.stdout).into_owned();
    let is_ssh = |line: &&str| line.contains(&folder) && line.contains("ssh -");
    ps.lines().filter(is_ssh).map(String::from).collect()
}

fn runs(pid: u32) -> bool {
    let pid = pid.to_string();
    let ps = Command::new("ps")
        .args(["-o", "args=", "-p", &pid])
        .output();
    String::from_utf8_lossy(&ps.unwrap().stdout).contains("/fwd ")
}

fn failed_passwords(world: &World) -> usize {
    let log = fs::read_to_string(world.rig.dir.join("sshd.log")).unwrap();
    log.matches("Failed password").count()
}

/// No ssh is left, and none has sent a password. A wrong one takes the server far less time than
/// this to log.
fn assert_killed_in_silence(world: &World) {
    wait_until("every ssh is gone", || login_processes(world).is_empty());
    thread::sleep(Duration::from_millis(500));
    assert_eq!(failed_passwords(world), 0);
}

#[test]
fn a_wrong_password_is_asked_again_and_then_refused() {
    let world = password_world();
    let mut client = screen(&world.home, ClientKind::Tui);
    let first = ask(&mut client, HOST);
    assert_eq!(first.question, Question::Password);
    assert_eq!(first.from_proxy_command, None);
    assert!(!first.wrong_answer);
    assert_eq!(first.login_host.as_str(), HOST);
    assert_eq!(first.login_user.as_str(), user());
    let Connection::LoggingIn { client: kind, .. } = connection(&client, HOST) else {
        panic!("{:?}", client.state);
    };
    assert_eq!(kind, ClientKind::Tui);
    // An answer to another question, or from somebody else, changes nothing.
    let mut stranger = screen(&world.home, ClientKind::MenuBar);
    type_in(&mut stranger, &first, "from somebody else");
    let made_up = Prompt {
        id: "p0".into(),
        ..first.clone()
    };
    type_in(&mut client, &made_up, "to another question");

    type_in(&mut client, &first, TYPED);
    for _ in 0..2 {
        let again = prompt(&mut client);
        assert_ne!(again.id, first.id);
        assert!(again.wrong_answer);
        assert_eq!(again.question, Question::Password);
        type_in(&mut client, &again, TYPED);
    }
    let outcome = client.wait_for("a1");
    assert_eq!(error(outcome), refused());
    assert!(matches!(
        connection(&client, HOST),
        Connection::Failed {
            reason: ConnectFailure::LoginRefused,
            ..
        }
    ));
    assert_eq!(failed_passwords(&world), 3);
}

/// Every way a login can end while its question is open. With an ssh for a jump host, that one
/// asks and the other one waits.
#[test]
fn a_login_that_ends_without_an_answer_sends_no_password() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum End {
        Cancel,
        WrongKindOfAnswer,
        ClientLeaves,
        Disconnect,
        DaemonEnds,
        DaemonIsKilled,
        FirstSshIsKilled,
        HelperIsKilled,
    }
    let ends = [
        End::Cancel,
        End::WrongKindOfAnswer,
        End::ClientLeaves,
        End::Disconnect,
        End::DaemonEnds,
        End::DaemonIsKilled,
        End::FirstSshIsKilled,
        End::HelperIsKilled,
    ];
    let end = |end: End| {
        for name in [HOST, "behind"] {
            let world = password_world();
            let mut client = screen(&world.home, ClientKind::Tui);
            let question = ask(&mut client, name);
            assert_eq!(question.question, Question::Password, "{end:?} {name}");
            // The jump host asks, not the host that the user picked.
            assert_eq!(question.login_host.as_str(), HOST);
            let daemon = world.home.daemons()[0];
            let helpers = helpers_of(&world);
            assert_eq!(helpers.len(), 1, "{helpers:?}");
            assert_ne!(login_processes(&world), [""; 0]);
            let mut expected = Some(CANCELLED);
            match end {
                End::Cancel => answer(&mut client, &question, Answer::Cancel),
                End::WrongKindOfAnswer => answer(&mut client, &question, Answer::TrustHostKey),
                End::ClientLeaves => {
                    client = screen(&world.home, ClientKind::Tui);
                    expected = None;
                }
                End::Disconnect => {
                    let host_id = name.into();
                    let mut other = screen(&world.home, ClientKind::MenuBar);
                    assert!(is_done(&other.act("b1", Action::Disconnect { host_id })));
                }
                End::DaemonEnds | End::DaemonIsKilled => {
                    let how = match end {
                        End::DaemonEnds => "-TERM",
                        _ => "-KILL",
                    };
                    signal(daemon, how);
                    expected = None;
                }
                End::FirstSshIsKilled => {
                    signal(world.home.masters()[0], "-KILL");
                    let reason = ConnectFailure::Other;
                    expected = Some(Error::NotConnected { reason });
                }
                End::HelperIsKilled => signal(helpers[0], "-KILL"),
            }
            if let Some(expected) = expected {
                assert_eq!(error(client.wait_for("a1")), expected, "{end:?} {name}");
            }
            wait_until("the helper is gone", || !runs(helpers[0]));
            // Here ssh can be faster than the daemon, and nobody else kills a helper.
            if end == End::HelperIsKilled {
                continue;
            }
            assert_killed_in_silence(&world);
            if end == End::Cancel || end == End::ClientLeaves {
                client.wait_for_state(|state| {
                    host(state, name).connection == Connection::NotConnected
                });
            }
        }
    };
    thread::scope(|scope| {
        for how in ends {
            scope.spawn(move || end(how));
        }
    });
}

/// The helpers that wait for an answer: the children of an ssh of this world.
fn helpers_of(world: &World) -> Vec<u32> {
    let ps = Command::new("ps")
        .args(["-A", "-o", "pid=", "-o", "ppid=", "-o", "args="])
        .output()
        .unwrap();
    let ps = String::from_utf8_lossy(&ps.stdout).into_owned();
    let rows: Vec<(u32, u32, &str)> = (ps.lines())
        .map(|line| {
            let mut words = line.split_whitespace();
            let mut number = || words.next().unwrap().parse().unwrap();
            (number(), number(), line)
        })
        .collect();
    let folder = format!(
        "{}/ssh_config_login",
        world.home.paths().state_dir.display()
    );
    let is_ours =
        |pid: u32| (rows.iter()).any(|(row, _, line)| *row == pid && line.contains(&folder));
    (rows.iter())
        .filter(|(_, parent, line)| is_ours(*parent) && line.contains("/fwd "))
        .map(|(pid, ..)| *pid)
        .collect()
}

fn trusting(rig: &Rig, key: &Path) {
    let public = fs::read_to_string(key.with_extension("pub")).unwrap();
    let mut keys = (fs::OpenOptions::new().append(true))
        .open(rig.dir.join("authorized_keys"))
        .unwrap();
    keys.write_all(public.as_bytes()).unwrap();
}

/// The same key at the jump host and at the host: two ssh ask the same, and the second question
/// does not mean that the first answer was wrong.
#[test]
fn a_key_with_a_passphrase_is_asked_for_by_each_ssh() {
    let rig = Rig::start();
    // ssh cuts the path in its question.
    let folder = rig.dir.join("k".repeat(100));
    fs::create_dir(&folder).unwrap();
    let key = folder.join("locked");
    locked_key(&key, TYPED);
    trusting(&rig, &key);
    let world = World::with(rig, |config| {
        let config = config.replace("/client_key", &format!("/{}/locked", "k".repeat(100)));
        let behind = config.replace("Host rig", "Host behind\n  ProxyJump rig");
        format!("{config}\n{behind}")
    });
    let mut client = screen(&world.home, ClientKind::MenuBar);
    let passphrase = Question::KeyPassphrase {
        key_file: key.to_str().unwrap().into(),
    };
    let jump = ask(&mut client, "behind");
    assert_eq!(jump.question, passphrase);
    assert_eq!((jump.login_host.as_str(), jump.wrong_answer), (HOST, false));
    type_in(&mut client, &jump, "a mistake");
    let again = prompt(&mut client);
    assert_eq!(again.question, passphrase);
    assert_eq!(
        (again.login_host.as_str(), again.wrong_answer),
        (HOST, true)
    );
    type_in(&mut client, &again, TYPED);
    let own = prompt(&mut client);
    assert_eq!(own.question, passphrase);
    assert_eq!(
        (own.login_host.as_str(), own.wrong_answer),
        ("behind", false)
    );
    type_in(&mut client, &own, TYPED);
    assert!(is_done(&client.wait_for("a1")));
    assert!(matches!(
        connection(&client, "behind"),
        Connection::Connected { .. }
    ));
    // Everything else goes through the connection, without a question.
    let scan = Action::Scan {
        host_id: Some("behind".into()),
    };
    assert!(is_done(&client.act("a2", scan)));
}

#[test]
fn a_new_host_key_is_only_trusted_by_the_user() {
    let rig = Rig::start();
    let known = rig.dir.join("new_known_hosts");
    let world = World::with(rig, |config| {
        config
            .replace("/known_hosts", "/new_known_hosts")
            .replace("StrictHostKeyChecking yes", "StrictHostKeyChecking ask")
    });
    let fingerprint = Command::new("ssh-keygen")
        .arg("-lf")
        .arg(world.rig.dir.join("host_key.pub"))
        .output()
        .unwrap();
    let fingerprint = String::from_utf8(fingerprint.stdout).unwrap();
    let expected = Question::NewHostKey {
        address: format!("[127.0.0.1]:{}", world.rig.port).as_str().into(),
        key_type: "ED25519".into(),
        fingerprint: fingerprint.split(' ').nth(1).unwrap().into(),
        known_hosts_file: known.to_str().unwrap().into(),
    };
    let mut client = screen(&world.home, ClientKind::Tui);
    for text in [None, Some("yes")] {
        let question = ask(&mut client, HOST);
        assert_eq!(question.question, expected);
        match text {
            None => answer(&mut client, &question, Answer::Cancel),
            Some(text) => type_in(&mut client, &question, text),
        }
        assert_eq!(error(client.wait_for("a1")), CANCELLED);
        assert!(!known.exists());
    }
    let question = ask(&mut client, HOST);
    answer(&mut client, &question, Answer::TrustHostKey);
    assert!(is_done(&client.wait_for("a1")));
    assert!(fs::read_to_string(&known).unwrap().contains("ssh-ed25519"));
}

#[test]
fn a_changed_key_of_a_jump_host_names_the_jump_host() {
    let rig = Rig::start();
    let place = format!("[127.0.0.1]:{}", rig.port);
    let other = fs::read_to_string(rig.dir.join("client_key.pub")).unwrap();
    let changed = rig.dir.join("changed hosts");
    write_private(&changed, &format!("# a line before\n{place} {other}"));
    let world = World::with(rig, |config| {
        let gate = config.replace("Host rig", "Host gate");
        let own = format!("{}/known_hosts", config_folder(&config));
        assert!(gate.contains(&own));
        let gate = gate.replace(
            &own,
            &format!("\"{}/changed hosts\"", config_folder(&config)),
        );
        let config = config.replace(
            "Host rig",
            "Host behind\n  ProxyJump gate\n  HostKeyAlias b",
        );
        format!("{gate}\n{config}")
    });
    let mut client = screen(&world.home, ClientKind::Tui);
    for name in ["behind", "gate"] {
        client.start("a1", connect(name));
        let reason = ConnectFailure::HostKeyChanged;
        assert_eq!(error(client.wait_for("a1")), Error::NotConnected { reason });
        let Connection::HostKeyChanged {
            key_type,
            saved_fingerprint,
            fingerprint,
            remove_command,
            jump_host,
        } = connection(&client, name)
        else {
            panic!("{:?}", connection(&client, name));
        };
        assert_eq!(key_type.as_str(), "ED25519");
        assert!(fingerprint.as_str().starts_with("SHA256:"));
        assert!(saved_fingerprint.is_some_and(|saved| saved != fingerprint));
        let jump_host = jump_host.as_ref().map(|jump| jump.as_str());
        assert_eq!(jump_host, (name == "behind").then_some("gate"));
        // The command does what it says.
        fs::write(&changed, format!("# a line before\n{place} {other}")).unwrap();
        let removed = Command::new("/bin/sh")
            .args(["-c", remove_command.as_str()])
            .output()
            .unwrap();
        assert!(removed.status.success(), "{remove_command:?} {removed:?}");
        assert!(!fs::read_to_string(&changed).unwrap().contains(&place));
        fs::write(&changed, format!("# a line before\n{place} {other}")).unwrap();
    }
    assert_eq!(failed_passwords(&world), 0);
}

/// What a server shows before the login. The file is there before the server is.
struct Banner(std::path::PathBuf);

impl Banner {
    fn new(name: &str) -> Banner {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&folder).unwrap();
        let banner = Banner(folder.join(format!("banner-test.{}.{name}", std::process::id())));
        fs::write(&banner.0, "").unwrap();
        banner
    }

    /// A server that shows it and then ends the login, so that nothing of ssh comes after it.
    fn server(&self) -> Rig {
        let rig = Rig::start_with(&format!(
            "Banner {}\nLoginGraceTime 2\nAuthorizedKeysCommand /usr/bin/sleep 20\n\
             AuthorizedKeysCommandUser {}",
            self.0.display(),
            user()
        ));
        fs::write(rig.dir.join("authorized_keys"), "").unwrap();
        rig
    }

    /// The words of ssh, about a host and the line of its saved key.
    fn says_changed(&self, host: &str, place: &str) {
        let text = format!(
            "@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n\
             The fingerprint for the ED25519 key sent by the remote host is\n\
             SHA256:madeUp.\n\
             Offending ED25519 key in {place}\n\
             Host key for {host} has changed and you have requested strict checking.\n\
             Host key verification failed.\n"
        );
        fs::write(&self.0, text).unwrap();
    }
}

impl Drop for Banner {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The host behind a jump host writes that the key of the jump host has changed. It has not, so
/// nobody may be told to remove it.
#[test]
fn a_host_cannot_speak_about_the_jump_host_before_it() {
    let banner = Banner::new("target");
    let (gate, target) = (Rig::start(), banner.server());
    let known = gate.dir.join("known_hosts");
    banner.says_changed(
        &format!("[127.0.0.1]:{}", gate.port),
        &format!("{}:1", known.display()),
    );
    let gate_config = gate.client_config().replace("Host rig", "Host gate");
    let world = World::with(target, |config| {
        let config = config.replace("Host rig", "Host rig\n  ProxyJump gate");
        format!("{gate_config}\n{config}")
    });
    let mut client = screen(&world.home, ClientKind::Tui);
    client.start("a1", connect(HOST));
    let reason = ConnectFailure::Other;
    assert_eq!(error(client.wait_for("a1")), Error::NotConnected { reason });
    let shown = connection(&client, HOST);
    let Connection::Failed { reason, ssh_text } = &shown else {
        panic!("{shown:?}");
    };
    assert_eq!(*reason, ConnectFailure::Other);
    // It did reach the text, and the jump host was asked.
    assert!(ssh_text.lines().iter().any(|line| line.contains("madeUp")));
    // One login on the way to the target. The other one ends without a try.
    let log = || fs::read_to_string(gate.dir.join("sshd.log")).unwrap();
    // sshd writes it only after that ssh is gone.
    wait_until("the gate has seen the end of the question", || {
        log().contains("Connection closed by authenticating user")
    });
    let log = log();
    assert_eq!(log.matches("Accepted publickey").count(), 1, "{log}");
    drop(gate);
}

/// The other direction: it could cut that host off anyway, so it gains nothing.
#[test]
fn a_jump_host_can_speak_about_the_host_behind_it() {
    let banner = Banner::new("jump");
    let gate = banner.server();
    let known = gate.dir.join("known_hosts");
    let key = fs::read_to_string(gate.dir.join("host_key.pub")).unwrap();
    let mut file = fs::OpenOptions::new().append(true).open(&known).unwrap();
    file.write_all(format!("127.0.0.9 {key}").as_bytes())
        .unwrap();
    banner.says_changed("127.0.0.9", &format!("{}:2", known.display()));
    let world = World::with(gate, |config| {
        let own = format!("Port {}", config_port(&config));
        let behind = config
            .replace("Host rig", "Host behind\n  ProxyJump rig")
            .replace("HostName 127.0.0.1", "HostName 127.0.0.9")
            .replace(&own, "Port 22");
        format!("{config}\n{behind}")
    });
    let mut client = screen(&world.home, ClientKind::Tui);
    client.start("a1", connect("behind"));
    let reason = ConnectFailure::HostKeyChanged;
    assert_eq!(error(client.wait_for("a1")), Error::NotConnected { reason });
    let shown = connection(&client, "behind");
    let Connection::HostKeyChanged {
        remove_command,
        jump_host: None,
        ..
    } = &shown
    else {
        panic!("{shown:?}");
    };
    assert!(remove_command.as_str().ends_with(" -R 127.0.0.9"));
}

/// The jump host is only reached through another one of the same list.
#[test]
fn a_changed_key_in_a_list_of_jump_hosts_is_confirmed_on_the_same_way() {
    let first = Rig::start();
    let rig = Rig::start();
    let place = format!("[127.0.0.1]:{}", rig.port);
    let other = fs::read_to_string(rig.dir.join("client_key.pub")).unwrap();
    let changed = rig.dir.join("changed");
    write_private(&changed, &format!("{place} {other}"));
    let first_config = first.client_config().replace("Host rig", "Host first");
    let world = World::with(rig, |config| {
        let gate = config.replace("Host rig", "Host gate");
        let gate = gate.replace("/known_hosts", "/changed");
        let config = config.replace(
            "Host rig",
            "Host rig\n  ProxyJump first,gate\n  HostKeyAlias b",
        );
        format!("{first_config}\n{gate}\n{config}")
    });
    let mut client = screen(&world.home, ClientKind::Tui);
    client.start("a1", connect(HOST));
    let reason = ConnectFailure::HostKeyChanged;
    assert_eq!(error(client.wait_for("a1")), Error::NotConnected { reason });
    let shown = connection(&client, HOST);
    let Connection::HostKeyChanged { jump_host, .. } = &shown else {
        panic!("{shown:?}");
    };
    assert_eq!(jump_host.as_ref().unwrap().as_str(), "gate");
    // Once for the login, and once to ask the jump host alone.
    let log = fs::read_to_string(first.dir.join("sshd.log")).unwrap();
    assert_eq!(log.matches("Accepted publickey").count(), 2, "{log}");
}

/// The token of a login is not good any more once it has worked. A question that comes then gets a
/// no: without an answer, the helper would end the ssh that asks, and that connection is ours.
#[test]
fn a_question_after_the_login_gets_a_no() {
    let rig = Rig::start();
    let folder = rig.dir.clone();
    // Asks as an ssh does that ours has started, and tells when the helper has ended.
    let proxy = folder.join("proxy");
    let script = format!(
        "(until [ -e {0}/go ]; do sleep 0.1; done; \"$SSH_ASKPASS\" late; echo $? >{0}/said) \\\n\
         >/dev/null & exec /usr/sbin/sshd -i -f {0}/sshd_config\n",
        folder.display()
    );
    write_private(&proxy, &script);
    let world = World::with(rig, |config| {
        let command = format!("ProxyCommand /bin/sh {}", proxy.display());
        config.replace("Host rig", &format!("Host rig\n  {command}"))
    });
    let mut client = screen(&world.home, ClientKind::Tui);
    assert!(is_done(&client.act("a1", connect(HOST))));
    let master = world.home.masters();
    fs::write(folder.join("go"), "").unwrap();
    wait_until("the helper has its answer", || {
        fs::read_to_string(folder.join("said")).is_ok_and(|said| said == "1\n")
    });
    assert_eq!(world.home.masters(), master);
}

/// The daemon is killed after ssh has started and before it asks. The question then comes to the
/// next daemon, which does not know the login.
#[test]
fn a_login_of_a_killed_daemon_sends_no_password() {
    let rig = Rig::start_with("Match all\n  PasswordAuthentication yes");
    // ssh waits for the server until the test lets it go on.
    let relay = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = relay.local_addr().unwrap().port();
    let sshd = rig.port;
    let world = World::with(rig, |config| {
        let config = config.replace("/client_key", "/host_key");
        let config = config.replace("ConnectTimeout 5", "HostKeyAlias relayed");
        config.replace(&format!("Port {sshd}"), &format!("Port {port}"))
    });
    let known = world.rig.dir.join("known_hosts");
    let key = fs::read_to_string(&known).unwrap();
    let (_, key) = key.split_once(' ').unwrap();
    fs::write(&known, format!("relayed {key}")).unwrap();
    let mut client = screen(&world.home, ClientKind::Tui);
    client.start("a1", connect(HOST));
    let (near, _) = relay.accept().unwrap();
    let orphan = world.home.masters()[0];
    signal(world.home.daemons()[0], "-KILL");
    wait_until("the daemon is gone", || world.home.daemons().is_empty());
    let next = screen(&world.home, ClientKind::Tui);
    assert_eq!(world.home.masters(), [orphan]);

    let far = std::net::TcpStream::connect(("127.0.0.1", sshd)).unwrap();
    let pipe = |mut from: std::net::TcpStream, mut to: std::net::TcpStream| {
        thread::spawn(move || {
            let _ = std::io::copy(&mut from, &mut to);
            let _ = to.shutdown(std::net::Shutdown::Both);
        });
    };
    pipe(near.try_clone().unwrap(), far.try_clone().unwrap());
    pipe(far, near);
    wait_until("the next daemon got the question", || {
        let log = fs::read_to_string(world.home.paths().daemon_log()).unwrap();
        log.contains("a login that is not ours asked something")
    });
    assert_killed_in_silence(&world);
    drop(next);
}

fn config_folder(config: &str) -> &str {
    let line = config
        .lines()
        .find_map(|line| line.trim().strip_prefix("UserKnownHostsFile "));
    line.unwrap().strip_suffix("/known_hosts").unwrap()
}

/// Two logins at once: each client gets its own question only, and nobody inherits one.
#[test]
fn a_question_reaches_only_the_client_that_started_the_login() {
    let world = password_world();
    let mut tui = screen(&world.home, ClientKind::Tui);
    let mut menu = screen(&world.home, ClientKind::MenuBar);
    let first = ask(&mut tui, HOST);
    let second = ask(&mut menu, "other");
    assert_ne!(first.id, second.id);

    // The other client, and a command, do not wait for that user.
    let elsewhere = |kind| {
        move |error: Error| match error {
            Error::LoginElsewhere { client, .. } => assert_eq!(client, kind),
            other => panic!("{other:?}"),
        }
    };
    elsewhere(ClientKind::Tui)(error(menu.act("b1", connect(HOST))));
    let forward = Action::Forward {
        host_id: HOST.into(),
        server_port: 80,
        local_port: free_port(),
    };
    elsewhere(ClientKind::Tui)(error(menu.act("b2", forward)));
    let scan = world.home.fwd(&["scan", "other"]).output().unwrap();
    let text = String::from_utf8_lossy(&scan.stderr).into_owned();
    assert_eq!(scan.status.code(), Some(1), "{text}");
    assert!(text.contains("the menu bar app"), "{text}");

    // It leaves: its login ends, and the other one goes on.
    drop(tui);
    let state =
        menu.wait_for_state(|state| host(state, HOST).connection == Connection::NotConnected);
    assert!(matches!(
        host(&state, "other").connection,
        Connection::LoggingIn { .. }
    ));
    assert!(state.tunnels.is_empty());
    assert_eq!(failed_passwords(&world), 0);
    type_in(&mut menu, &second, TYPED);
    // Reads only its own next question: the one of the client that left goes nowhere.
    let again = prompt(&mut menu);
    assert_eq!((again.host_id, again.wrong_answer), ("other".into(), true));
}

/// A command starts the connection, so it may not ask. Somebody with a screen who waits for the
/// same connection is asked then.
#[test]
fn needs_login_becomes_a_question_when_a_screen_asks() {
    let world = password_world();
    let mut client = screen(&world.home, ClientKind::Tui);
    let scan = world.home.fwd(&["scan", HOST]).output().unwrap();
    assert_eq!(scan.status.code(), Some(1));
    client.wait_for_state(|state| host(state, HOST).connection == Connection::NeedsLogin);
    let question = ask(&mut client, HOST);
    answer(&mut client, &question, Answer::Cancel);
    assert_eq!(error(client.wait_for("a1")), CANCELLED);
    // As it was before.
    assert_eq!(connection(&client, HOST), Connection::NeedsLogin);

    // Both at once, in one connection attempt.
    let mut command = screen(&world.home, ClientKind::Command);
    command.start("c1", connect(HOST));
    client.start("a2", connect(HOST));
    let question = prompt(&mut client);
    assert_eq!(question.action_id, "a2".into());
    let told = error(command.wait_for("c1"));
    let is_fine = matches!(told, Error::NeedsLogin | Error::LoginElsewhere { .. });
    assert!(is_fine, "{told:?}");
    assert_eq!(failed_passwords(&world), 0);
}

/// Stopping the tunnel whose action started the login ends the login.
#[test]
fn a_tunnel_that_is_stopped_takes_its_question_along() {
    let world = password_world();
    let mut client = screen(&world.home, ClientKind::Tui);
    let forward = Action::Forward {
        host_id: HOST.into(),
        server_port: 80,
        local_port: free_port(),
    };
    client.start("a1", forward);
    let question = prompt(&mut client);
    assert_eq!(question.action_id, "a1".into());
    let tunnel_id = client.state.as_ref().unwrap().tunnels[0].id.clone();
    client.start("a2", Action::Stop { tunnel_id });
    assert_eq!(error(client.wait_for("a1")), CANCELLED);
    assert!(is_done(&client.wait_for("a2")));
    assert_killed_in_silence(&world);
}

/// The environment of a running login, to start a helper as ssh does.
#[cfg(target_os = "linux")]
fn login_environment(world: &World) -> Vec<(String, String)> {
    let master = world.home.masters()[0];
    let text = fs::read(format!("/proc/{master}/environ")).unwrap();
    let text = String::from_utf8_lossy(&text).into_owned();
    let pairs = text.split('\0').filter_map(|pair| pair.split_once('='));
    pairs
        .map(|(name, value)| (name.into(), value.into()))
        .collect()
}

/// A helper that this test starts, with a token of a login.
#[cfg(target_os = "linux")]
fn helper(environment: &[(String, String)], text: &str, kind: &str) -> Child {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(env!("CARGO_BIN_EXE_fwd"));
    command
        .env_clear()
        .envs(environment.iter().cloned())
        .env("SSH_ASKPASS_PROMPT", kind)
        .arg(text)
        // Its parent, this test, must never be taken for the ssh that asks.
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.spawn().unwrap()
}

/// No security key is here, so the helper is started as ssh does for one.
#[cfg(target_os = "linux")]
#[test]
fn a_touch_is_a_notice_and_other_programs_get_no_trust() {
    let world = password_world();
    let mut client = screen(&world.home, ClientKind::Tui);
    let own = ask(&mut client, HOST);
    let environment = login_environment(&world);
    let names: BTreeSet<_> = environment.iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.contains(TOKEN) && names.contains(SOCKET));

    let text = "Confirm user presence for key ED25519-SK SHA256:abc";
    let mut touch = helper(&environment, text, "none");
    let state = client.wait_for_state(|state| host(state, HOST).touch_key.is_some());
    let key = host(&state, HOST).touch_key.clone().unwrap();
    assert_eq!(key.as_str(), "ED25519-SK SHA256:abc");
    // ssh ends it when it was touched.
    signal(touch.id(), "-TERM");
    touch.wait().unwrap();
    client.wait_for_state(|state| host(state, HOST).touch_key.is_none());

    // Something on the side, which a login does not need.
    let confirm = helper(&environment, "Add key x (y) to agent?", "confirm");
    let output = confirm.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());

    // With a wrong token nobody is asked.
    let mut wrong = environment.clone();
    for (name, value) in &mut wrong {
        if name == TOKEN {
            *value = "made-up".into();
        }
    }
    let output = helper(&wrong, "Password: ", "").wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));

    // It has the right words, but it is not one of the ssh of this login. It waits until the
    // question before it has an answer.
    let words = format!("{}@127.0.0.1's password: ", user());
    let stranger = helper(&environment, &words, "");
    wait_for_questions(&world, 2);
    type_in(&mut client, &own, TYPED);
    let theirs = prompt(&mut client);
    let server_text = ForeignText::new(&words);
    assert_eq!(theirs.question, Question::ServerSays { server_text });
    assert_eq!(theirs.from_proxy_command, Some(true));
    assert!(!theirs.wrong_answer);
    type_in(&mut client, &theirs, "for the stranger");
    assert!(prompt(&mut client).wrong_answer);
    let output = stranger.wait_with_output().unwrap();
    assert_eq!(output.stdout, b"for the stranger\n");
}

/// Nothing was asked yet, so only the touch would keep ssh waiting for a user who is gone.
#[cfg(target_os = "linux")]
#[test]
fn a_client_that_leaves_before_a_touch_ends_the_login() {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let world = World::with(Rig::start(), |config| {
        let own = format!("Port {}", config_port(&config));
        let config = config.replace("  ConnectTimeout 5\n", "");
        config.replace(&own, &format!("Port {port}"))
    });
    let mut client = screen(&world.home, ClientKind::Tui);
    let mut other = screen(&world.home, ClientKind::MenuBar);
    client.start("a1", connect(HOST));
    wait_until("ssh runs", || world.home.masters().len() == 1);
    let text = "Confirm user presence for key ED25519-SK SHA256:abc";
    let touch = helper(&login_environment(&world), text, "none");
    other.wait_for_state(|state| host(state, HOST).touch_key.is_some());
    drop(client);
    let state = other.wait_for_state(|state| host(state, HOST).touch_key.is_none());
    assert_eq!(host(&state, HOST).connection, Connection::NotConnected);
    wait_until("every ssh is gone", || login_processes(&world).is_empty());
    let output = touch.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

/// It has the helper too, but nobody knows which server gets the answer. So its questions never
/// look like the ones of the host, also when they have the same words.
#[test]
fn an_ssh_in_a_proxy_command_does_not_ask_for_the_host() {
    let rig = Rig::start_with("Match all\n  PasswordAuthentication yes");
    let key = rig.dir.join("locked");
    locked_key(&key, TYPED);
    trusting(&rig, &key);
    let proxy_config = rig.dir.join("proxy_config");
    let world = World::with(rig, |config| {
        let config = config.replace("BatchMode yes", "BatchMode no");
        let with = |name: &str, from: &str, to: &str| {
            assert!(config.contains(from));
            let config = config.replace("Host rig", &format!("Host {name}"));
            config.replace(from, to)
        };
        let gates = [
            with("password", "/client_key", "/host_key"),
            with("passphrase", "/client_key", "/locked"),
            with("host_key", "/known_hosts", "/new_known_hosts")
                .replace("StrictHostKeyChecking yes", "StrictHostKeyChecking ask"),
        ];
        write_ssh_config(&proxy_config, &gates.join("\n"));
        let file = proxy_config.display();
        let command = format!("\n  ProxyCommand ssh -F {file} -W %h:%p ");
        ["password", "passphrase", "host_key"]
            .map(|gate| with("rig", "Host rig", &format!("Host by_{gate}{command}{gate}")))
            .join("\n")
            .replace("/client_key", "/locked")
    });
    let mut client = screen(&world.home, ClientKind::MenuBar);
    let password = format!("{}@127.0.0.1's password: ", user());
    let passphrase = format!("Enter passphrase for key '{}': ", key.display());
    for (name, words) in [
        ("by_password", password.as_str()),
        (
            "by_host_key",
            "Are you sure you want to continue connecting",
        ),
        ("by_passphrase", &passphrase),
    ] {
        let question = ask(&mut client, name);
        assert_eq!(question.from_proxy_command, Some(true), "{name}");
        assert_eq!(question.login_host.as_str(), name);
        let Question::ServerSays { server_text } = &question.question else {
            panic!("{question:?}");
        };
        let shown = format!("{server_text:?}");
        assert!(shown.contains(words.trim_end()), "{shown}");
        if name == "by_passphrase" {
            type_in(&mut client, &question, TYPED);
            continue;
        }
        answer(&mut client, &question, Answer::Cancel);
        assert_eq!(error(client.wait_for("a1")), CANCELLED);
        assert_killed_in_silence(&world);
    }
    // The same words again, now from the ssh for the host.
    let own = prompt(&mut client);
    assert_eq!(own.from_proxy_command, None);
    let key_file = key.to_str().unwrap().into();
    assert_eq!(own.question, Question::KeyPassphrase { key_file });
    assert!(!own.wrong_answer);
    type_in(&mut client, &own, TYPED);
    assert!(is_done(&client.wait_for("a1")));
}

/// The user's own time limit for a connection counts, but not the time for an answer.
#[test]
fn a_connect_timeout_counts_only_without_a_question() {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let rig = Rig::start();
    let key = rig.dir.join("locked");
    locked_key(&key, TYPED);
    trusting(&rig, &key);
    let world = World::with(rig, |config| {
        let config = config
            .replace("/client_key", "/locked")
            .replace("ConnectTimeout 5", "ConnectTimeout 1");
        let behind = config.replace("Host rig", "Host behind\n  ProxyJump rig");
        format!(
            "{config}\n{behind}
Host silent
  HostName 127.0.0.1
  Port {port}
  ConnectTimeout 1
"
        )
    });
    let mut client = screen(&world.home, ClientKind::Tui);
    let started = std::time::Instant::now();
    let reason = ConnectFailure::Unreachable;
    let outcome = client.act("a1", connect("silent"));
    assert_eq!(error(outcome), Error::NotConnected { reason });
    assert!(started.elapsed() < Duration::from_secs(5));

    let jump = ask(&mut client, "behind");
    thread::sleep(Duration::from_secs(2));
    type_in(&mut client, &jump, TYPED);
    let own = prompt(&mut client);
    type_in(&mut client, &own, TYPED);
    assert!(is_done(&client.wait_for("a1")));
}

/// Takes two minutes: `cargo test -- --ignored`.
#[test]
#[ignore = "takes two minutes"]
fn a_question_has_two_minutes() {
    let rig = Rig::start_with("Match all\n  PasswordAuthentication yes");
    let key = rig.dir.join("locked");
    locked_key(&key, TYPED);
    trusting(&rig, &key);
    let world = World::with(rig, |config| {
        let patient = config.replace("Host rig", "Host patient");
        format!(
            "{}\n{}",
            config.replace("/client_key", "/host_key"),
            patient.replace("/client_key", "/locked")
        )
    });
    let mut late = screen(&world.home, ClientKind::Tui);
    let mut client = screen(&world.home, ClientKind::MenuBar);
    let started = std::time::Instant::now();
    // With a port that must never open.
    let expose = Action::Expose {
        host_id: HOST.into(),
        local_port: 4000,
        server_port: free_port(),
        open_to: app::proto::action::OpenTo::ServerOnly,
    };
    late.start("a1", expose);
    prompt(&mut late);
    let question = ask(&mut client, "patient");
    // More than the 30 seconds that a login has without a question.
    thread::sleep(Duration::from_secs(40));
    type_in(&mut client, &question, TYPED);
    assert!(is_done(&client.wait_for("a1")));

    late.stream
        .set_read_timeout(Some(Duration::from_secs(120)))
        .unwrap();
    let timed_out = Some(true);
    let outcome = late.wait_for("a1");
    assert_eq!(error(outcome), Error::LoginCancelled { timed_out });
    assert_eq!(late.state.as_ref().unwrap().tunnels, []);
    let took = started.elapsed().as_secs();
    assert!((114..120).contains(&took), "{took}");
    wait_until("only the one that works is left", || {
        world.home.masters().len() == 1
    });
    thread::sleep(Duration::from_millis(500));
    assert_eq!(failed_passwords(&world), 0);
}

/// Every file below a folder that has this text.
#[cfg(target_os = "linux")]
fn files_with(folder: &Path, text: &str) -> Vec<String> {
    let mut found = vec![];
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            found.extend(files_with(&path, text));
        } else if kind.is_file() {
            // A file can go away meanwhile.
            let content = fs::read(&path).unwrap_or_default();
            if content
                .windows(text.len())
                .any(|part| part == text.as_bytes())
            {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

/// Arguments and environment of every process here that has this text. The kernel shows the
/// environment that a process started with.
#[cfg(target_os = "linux")]
fn processes_with(text: &str) -> Vec<String> {
    let mut found = vec![];
    for entry in fs::read_dir("/proc").unwrap().flatten() {
        let name = entry.file_name().into_string().unwrap();
        if name.parse::<u32>().is_err() {
            continue;
        }
        for file in ["cmdline", "environ"] {
            let path = entry.path().join(file);
            let content = fs::read(&path).unwrap_or_default();
            if content
                .windows(text.len())
                .any(|part| part == text.as_bytes())
            {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

/// What the user types is in no file, no argument and no environment, also when everything that
/// had it in its memory crashes.
#[cfg(target_os = "linux")]
#[test]
fn what_is_typed_is_kept_nowhere() {
    // Not in one piece here, because this program is a process too.
    let secret = ["no-file", "may-have", "this-91c4"].join("+");
    let world = password_world();
    // The output of the daemon and of what it starts, should any of it go there.
    let output = world.rig.dir.join("daemon-output");
    let file = fs::File::create(&output).unwrap();
    let mut daemon = (world.home.fwd(&["daemon"]))
        .env("RUST_BACKTRACE", "full")
        .stdout(file.try_clone().unwrap())
        .stderr(file)
        .spawn()
        .unwrap();
    wait_until("the daemon is there", || {
        std::os::unix::net::UnixStream::connect(world.home.paths().socket()).is_ok()
    });
    let folders = [&world.home.dir, &world.rig.dir];
    let assert_nowhere = |when: &str| {
        for folder in folders {
            assert_eq!(files_with(folder, &secret), [""; 0], "{when}");
        }
        assert_eq!(processes_with(&secret), [""; 0], "{when}");
    };
    let mut client = Raw::join_as(&world.home, ClientKind::Tui);
    let question = ask(&mut client, "behind");
    type_in(&mut client, &question, &secret);
    let again = prompt(&mut client);
    assert!(again.wrong_answer);
    assert_nowhere("after a wrong answer");

    // Also as the answer to a question that is not known, and in a line that makes no sense.
    let words = "Your code, please: ";
    let stranger = helper(&login_environment(&world), words, "");
    wait_for_questions(&world, 3);
    type_in(&mut client, &again, &secret);
    let theirs = prompt(&mut client);
    let server_text = ForeignText::new(words);
    assert_eq!(theirs.question, Question::ServerSays { server_text });
    type_in(&mut client, &theirs, &secret);
    let printed = stranger.wait_with_output().unwrap();
    assert_eq!(printed.stdout, format!("{secret}\n").as_bytes());
    assert!(printed.stderr.is_empty());
    let mut other = Raw::join(&world.home);
    let broken = format!("{{\"type\":\"answer\",\"prompt_id\":5,\"answer\":\"{secret}\"}}\n");
    other.stream.write_all(broken.as_bytes()).unwrap();
    other.assert_closed(app::proto::ClosingReason::BadMessage);
    assert_nowhere("after a strange answer");

    // Nothing here may leave a core file.
    prompt(&mut client);
    let helper = helpers_of(&world)[0];
    let master = world.home.masters()[0];
    for pid in [helper, master, daemon.id()] {
        let limits = fs::read_to_string(format!("/proc/{pid}/limits")).unwrap();
        let core = limits.lines().find(|l| l.starts_with("Max core file size"));
        let numbers: Vec<_> = core.unwrap().split_whitespace().skip(4).take(2).collect();
        assert_eq!(numbers, ["0", "0"], "{pid}");
    }
    let both = [helper, daemon.id()].map(|pid| pid.to_string());
    let crashed = Command::new("kill").arg("-ABRT").args(both).status();
    assert!(crashed.unwrap().success());
    daemon.wait().unwrap();
    wait_until("every ssh is gone", || login_processes(&world).is_empty());
    assert_nowhere("after a crash");
}

/// A made-up shell in place of the user's, with this profile.
fn world_with_shell(profile: &str, config: impl FnOnce(&Path, String) -> String) -> World {
    let rig = Rig::start();
    let folder = rig.dir.clone();
    let shell = folder.join("shell");
    let script = format!(
        "#!/bin/sh\necho Welcome, this is a profile\n{}\nwhile [ $# -gt 1 ]; do shift; done\n\
         eval \"$1\"\n",
        profile.replace("$RIG", folder.to_str().unwrap())
    );
    make_program(&shell, &script);
    let world = World::with(rig, |text| config(&folder, text));
    let started = (world.home.fwd(&["status"])).env("SHELL", &shell).status();
    assert!(started.unwrap().success());
    world
}

fn make_program(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    write_private(path, text);
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

/// What the login shell adds to `PATH` is there for the settings, for `Match exec` and for the
/// connection.
#[test]
fn ssh_gets_the_path_of_the_login_shell() {
    let world = world_with_shell(
        "PATH=\"$RIG/tools:$PATH\"; export PATH",
        |folder, config| {
            let tools = folder.join("tools");
            fs::create_dir(&tools).unwrap();
            make_program(&tools.join("only-in-profile"), "#!/bin/sh\nexit 0\n");
            // Without the program, no user is set and the login fails.
            let line = format!("  User {}\n", user());
            assert!(config.contains(&line));
            let config = config.replace(&line, "  User nobody-at-all\n");
            format!("Match host rig exec \"only-in-profile\"\n{line}{config}")
        },
    );
    let mut client = screen(&world.home, ClientKind::Tui);
    let state = client.state.clone().unwrap();
    assert!(state.warnings.is_empty(), "{:?}", state.warnings);
    assert!(is_done(&client.act("a1", connect(HOST))));
}

/// Without the shell, the `PATH` of the client counts, and the list says what is wrong.
#[test]
fn a_login_shell_that_fails_is_a_warning() {
    let world = world_with_shell("exit 3", |_, config| config);
    let mut client = screen(&world.home, ClientKind::Tui);
    let problem = LoginShellProblem::Failed;
    let state = client.wait_for_state(|state| !state.warnings.is_empty());
    assert_eq!(state.warnings, [Warning::LoginShell { problem }]);
    assert!(is_done(&client.act("a1", connect(HOST))));
}
