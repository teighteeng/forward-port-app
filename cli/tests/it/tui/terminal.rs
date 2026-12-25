//! The program in a real terminal, with the real daemon and a throwaway sshd.

use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use app::proto::state::TunnelStatus;
use app::proto::{PROTOCOL, Verdict};

use super::pty::Pty;
use crate::client::{Raw, signal, wait_until};
use crate::rig::{Rig, StateDir, free_port};
use crate::tunnels::{World, ask, program};

fn open(home: &StateDir) -> Pty {
    Pty::start(home.fwd(&[]))
}

/// The program with a list on the screen.
fn open_list(home: &StateDir) -> Pty {
    let pty = open(home);
    pty.wait_for("* Hosts");
    assert!(pty.is_full_screen() && pty.is_raw());
    pty
}

/// From the first screen to a tunnel that carries data, and back to the shell.
/// Hosts that nobody checks, so that the screen changes only when the test does something.
fn not_checked(names: &str) -> String {
    format!("Host {names}\n  ProxyCommand false\n")
}

#[test]
fn a_port_is_forwarded_and_stopped_by_keys() {
    let world = World::new();
    let server_port = program("hello");
    let mut pty = open_list(&world.home);
    pty.wait_for("> rig");
    pty.send("\r");
    pty.wait_for("[ 1 Server ports");
    pty.wait(&format!("port {server_port}"), |text| {
        text.contains("connected,") && text.contains(" of ")
    });

    // The local port: another program has the same one here, on this same machine.
    let local_port = free_port();
    pty.send(&format!("/{server_port}"));
    pty.wait_for(&format!("> {server_port:>5}"));
    pty.send("\rp");
    pty.wait_for("Local port");
    pty.send(&format!("{local_port}\r"));
    pty.wait_for(&format!("localhost:{local_port}"));
    pty.wait_for("Tunnels 1");
    pty.wait_for("listening");
    assert_eq!(ask(local_port).as_deref(), Some("hello"));

    pty.send("x");
    pty.wait_for("Tunnels 0");
    assert_eq!(ask(local_port), None);

    // The same port, where the program itself is in the way.
    pty.send("\r");
    pty.wait_for(&format!("Port {server_port} is taken"));
    // An enter right away would not count: the dialog opened by itself.
    thread::sleep(Duration::from_millis(1100));
    pty.send("\r");
    pty.wait_for("Tunnels 1");
    pty.wait_for("listening");

    pty.send("q");
    assert!(pty.wait_for_end().success());
    pty.assert_restored();
    let state = world.state();
    assert_eq!(state.tunnels.len(), 1);
    assert_eq!(state.tunnels[0].status, TunnelStatus::Open);
    assert_eq!(ask(state.tunnels[0].local_port).as_deref(), Some("hello"));
}

/// Until it can ask (plan, task 13), it says so and ends the login without an empty password.
#[test]
fn a_question_is_cancelled_with_a_notice() {
    let rig = Rig::start_with("Match all\n  PasswordAuthentication yes");
    let log = rig.dir.join("sshd.log");
    let world = World::with(rig, |config| config.replace("/client_key", "/host_key"));
    let mut pty = open_list(&world.home);
    pty.wait_for("> rig");
    pty.send("\r");
    pty.wait_for("This version cannot ask for");
    wait_until("every ssh is gone", || world.home.masters().is_empty());
    thread::sleep(Duration::from_millis(500));
    let log = std::fs::read_to_string(log).unwrap();
    assert!(!log.contains("Failed password"), "{log}");
    pty.send("q");
    assert!(pty.wait_for_end().success());
}

#[test]
fn a_signal_restores_the_terminal() {
    let home = StateDir::with_config(&not_checked("one"));
    for (name, code) in [("-TERM", 143), ("-HUP", 129), ("-INT", 130)] {
        let mut pty = open_list(&home);
        signal(pty.pid(), name);
        assert_eq!(pty.wait_for_end().code(), Some(code));
        pty.assert_restored();
    }
    let mut pty = open_list(&home);
    pty.send("\u{3}");
    assert!(pty.wait_for_end().success());
    pty.assert_restored();
    assert_eq!(home.daemons().len(), 1);
}

/// Not a test: the program that [`a_panic_restores_the_terminal`] runs in its terminal.
#[test]
#[ignore = "a panic on purpose, for the test below"]
fn child_that_panics() {
    let Some(place) = std::env::var_os("FWD_TEST_PANIC") else {
        return;
    };
    let _screen = app::tui::terminal::Screen::open().unwrap();
    thread::sleep(Duration::from_millis(300));
    if place == "thread" {
        thread::spawn(|| panic!("on purpose"));
        thread::sleep(Duration::from_secs(60));
    }
    panic!("on purpose");
}

#[test]
fn a_panic_restores_the_terminal() {
    for place in ["main", "thread"] {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.env("FWD_TEST_PANIC", place);
        let name = "tui::terminal::child_that_panics";
        command.args([name, "--exact", "--ignored", "--nocapture"]);
        let mut pty = Pty::start(command);
        pty.wait("full screen", |_| pty.is_full_screen());
        assert_eq!(pty.wait_for_end().code(), Some(101));
        pty.assert_restored();
        // On the normal screen, where it stays.
        pty.wait_for("on purpose");
    }
}

#[test]
fn a_new_size_redraws() {
    let home = StateDir::with_config(&not_checked("one two three"));
    let mut pty = open_list(&home);
    for (columns, rows) in [(120, 40), (81, 24), (80, 24)] {
        pty.resize(columns, rows);
        let text = pty.wait_for("q quit, tunnels stay");
        let lines: Vec<_> = text.lines().collect();
        let corner = lines.iter().position(|line| line.ends_with('┘'));
        assert_eq!(corner, Some(usize::from(rows) - 2), "{text}");
        assert!(lines[0].ends_with('┐'), "{text}");
    }
    pty.resize(60, 10);
    let text = pty.wait_for("q quit");
    assert!(!text.contains('┐'), "{text}");
    pty.send("q");
    assert!(pty.wait_for_end().success());
    pty.assert_restored();
}

#[test]
fn nothing_is_drawn_without_a_change() {
    let home = StateDir::with_config(&not_checked("one"));
    let mut pty = open_list(&home);
    thread::sleep(Duration::from_millis(500));
    let before = pty.written();
    // Another client comes and goes, and a key does nothing.
    assert!(home.fwd(&["status"]).output().unwrap().status.success());
    pty.send("zzz");
    thread::sleep(Duration::from_millis(500));
    assert_eq!(pty.written(), before);
}

#[test]
fn ctrl_z_and_fg() {
    let home = StateDir::with_config(&not_checked("one two"));
    let program = home.fwd(&[]);
    let words: Vec<_> = std::iter::once(program.get_program())
        .chain(program.get_args())
        .map(|word| word.to_str().unwrap())
        .collect();
    // A shell without the settings of the person who runs the tests.
    let mut shell = Command::new("/bin/sh");
    shell.arg("-i").env_remove("ENV").env("PS1", "ready> ");
    shell.current_dir("/");
    let mut pty = Pty::start(shell);
    pty.wait_for("ready> ");
    pty.send(&format!("{}\n", words.join(" ")));
    pty.wait_for("* Hosts");
    pty.send("\u{1b}[B");
    pty.wait_for("> two");
    for _ in 0..2 {
        pty.send("\u{1a}");
        pty.wait("the shell", |text| {
            text.contains("ready> ") && !text.contains("Hosts")
        });
        assert!(!pty.is_full_screen());
        pty.send("echo still $((40 + 2))\n");
        pty.wait_for("still 42");
        pty.send("fg\n");
        // The same screen, with the same row.
        pty.wait_for("> two");
        assert!(pty.is_full_screen() && pty.is_raw());
    }
    // A stop from outside cannot restore the terminal, but the way back takes it again.
    signal(home.clients()[0], "-STOP");
    pty.wait_for("Stopped");
    // As a shell with line editing does.
    pty.send("stty sane\n");
    pty.wait("the shell", |_| !pty.is_raw());
    pty.send("fg\n");
    pty.wait("the list", |text| {
        text.contains("> two") && !text.contains("Stopped") && pty.is_raw()
    });
    pty.send("q");
    pty.wait_for("ready> ");
    pty.send("exit\n");
    pty.wait_for_end();
}

#[test]
fn a_lost_daemon_is_started_again_and_an_ended_one_is_not() {
    let home = StateDir::with_config(&not_checked("one two"));
    let mut pty = open_list(&home);
    let first = home.daemons()[0];
    signal(first, "-KILL");
    pty.wait_for("started again");
    // The parent of the first one and the screen both start one, and one of them ends again.
    let mut second = vec![];
    wait_until("there is one", || {
        second = home.daemons();
        second.len() == 1 && home.parents().len() == 1
    });
    assert_ne!(second[0], first);
    signal(second[0], "-TERM");
    pty.wait_for("r start again");
    assert!(!pty.text().contains("> one"), "{}", pty.text());
    wait_until("it has ended", || home.daemons().is_empty());
    thread::sleep(Duration::from_millis(500));
    assert!(home.daemons().is_empty());
    pty.send("r");
    pty.wait_for("> one");
}

#[test]
fn after_a_handover_it_waits_for_the_daemon_of_the_other() {
    let home = StateDir::with_config(&not_checked("one two"));
    let pty = open_list(&home);
    let mut newer = Raw::connect(&home);
    let welcome = newer.hello(PROTOCOL + 1, u64::MAX, true);
    assert_eq!(welcome.verdict, Verdict::HandingOver);
    let text = pty.wait_for("Changing to a newer version");
    assert!(!text.contains("> one"), "{text}");
    wait_until("the old one has ended", || home.daemons().is_empty());
    thread::sleep(Duration::from_secs(1));
    assert!(home.daemons().is_empty(), "it started one");
    assert!(home.fwd(&["status"]).output().unwrap().status.success());
    pty.wait_for("> one");
    assert_eq!(home.daemons().len(), 1);
}

/// `ssh -t` and terminal windows end like this.
#[test]
fn a_closed_terminal_ends_it() {
    let home = StateDir::with_config(&not_checked("one"));
    let pty = open_list(&home);
    let pid = pty.pid();
    let mut child = pty.hang_up();
    let mut status = None;
    wait_until("it has ended", || {
        status = child.try_wait().unwrap();
        status.is_some()
    });
    let status = status.unwrap();
    assert!(
        status.code() == Some(129) || status.code() == Some(1),
        "{pid}: {status}"
    );
    assert_eq!(status.signal(), None);
}

#[test]
fn without_a_terminal_it_only_says_so() {
    let home = StateDir::new();
    let output = home.fwd(&[]).stdout(Stdio::piped()).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("needs a terminal"));
    assert!(home.daemons().is_empty());
}
