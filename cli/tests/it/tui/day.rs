//! A day with the terminal version: ports of this machine on a real server, saved tunnels after a
//! restart, settings, and the way out. Only on Linux, like the other tests with exposes.

use std::thread;
use std::time::Duration;

use app::proto::state::{TunnelStatus, WhoCanConnect};

use super::pty::Pty;
use crate::client::wait_until;
use crate::exposes::{self, PUBLIC, Tool, server_port, who};
use crate::tunnels::{World, ask, program};

fn open(world: &World) -> Pty {
    let pty = Pty::start(world.home.fwd(&[]));
    pty.wait_for("* Hosts");
    pty
}

/// The same, and the list of this machine shows only this port. The other tests open and close
/// hundreds of them, and on a busy machine a list that changes all the time takes the keys of an
/// older picture along.
pub fn open_with_one_port(world: &World, port: u16) -> Pty {
    let here = Tool::new(world.home.dir.join("tool"));
    here.says(&format!("real \"$@\" | grep -E '^State|:{port} '"));
    let path = format!("{}:/usr/bin:/bin", here.folder.join("bin").display());
    let mut fwd = world.home.fwd(&[]);
    fwd.env("PATH", path);
    let pty = Pty::start(fwd);
    pty.wait_for("* Hosts");
    pty
}

/// The host is open, and of the ports of this machine only this one shows, which is picked.
fn open_this_machine(pty: &mut Pty, port: u16) {
    pty.send("\r");
    pty.wait_for("connected,");
    pty.send("2");
    // The list is there. Before that there is nothing to filter, and the digits are keys.
    pty.wait("the ports of this machine", |text| {
        text.contains("[ 2 This machine") && text.contains("/ filter")
    });
    // The scan can be older than the program.
    pty.send(&format!("r/{port}\r"));
    pty.wait_for(&format!("on 127.0.0.1:{port}"));
}

/// Asks for a port of the server until one is free. Returns it, and what the screen shows then.
fn expose(pty: &mut Pty, wanted: &[&str]) -> u16 {
    for _ in 0..5 {
        let port = server_port();
        pty.send("p");
        pty.wait_for("Server port");
        pty.send(&format!("{port}\r"));
        let is_there = |text: &str| wanted.iter().any(|wanted| text.contains(wanted));
        let text = pty.wait("an answer", |text| {
            is_there(text) || text.contains("refused") || text.contains("already used")
        });
        if is_there(&text) {
            return port;
        }
        pty.send("\u{1b}");
    }
    panic!("every free port was taken at once");
}

#[test]
fn an_exposed_port_is_saved_and_starts_again_after_a_restart() {
    let world = exposes::world("");
    let hello = program("hello");
    let mut pty = open_with_one_port(&world, hello);
    open_this_machine(&mut pty, hello);
    let port = expose(&mut pty, &["server only, port"]);
    assert_eq!(ask(port).as_deref(), Some("hello"));

    // Copied as programs on the server need it.
    pty.send("c");
    wait_until("the clipboard", || {
        pty.clipboard().as_deref() == Some(&format!("localhost:{port}"))
    });
    pty.send("st");
    let text = pty.wait("the list of all tunnels", |text| {
        text.contains("* Tunnels, all hosts") && text.contains(", saved")
    });
    assert!(text.contains("Active 1"), "{text}");

    // Enter is no yes.
    pty.send("Q");
    pty.wait_for("Stop 1 tunnel and quit?");
    pty.send("\r");
    pty.wait("no question", |text| !text.contains("and quit?"));
    assert_eq!(ask(port).as_deref(), Some("hello"));
    pty.send("Q");
    pty.wait_for("Stop 1 tunnel and quit?");
    pty.send("y");
    assert!(pty.wait_for_end().success());
    pty.assert_restored();
    assert_eq!(ask(port), None);
    assert!(world.home.masters().is_empty());

    world.home.kill_daemon_and_parent();
    let mut pty = open_with_one_port(&world, hello);
    pty.send("t");
    pty.wait_for("Saved, not running 1");
    pty.send("\r");
    pty.wait_for("server only");
    wait_until("the tunnel", || ask(port).as_deref() == Some("hello"));

    // And is forgotten, after a question.
    pty.send("x");
    pty.wait_for("Saved, not running 1");
    pty.send("s");
    pty.wait_for("Forget this tunnel?");
    pty.send("y");
    pty.wait_for("No tunnels yet");
    pty.send("q");
    assert!(pty.wait_for_end().success());
    assert!(world.state().tunnels.is_empty());
}

#[test]
fn a_port_opens_to_anyone_only_after_y() {
    let world = exposes::world(PUBLIC);
    let hello = program("hello");
    let mut pty = open_with_one_port(&world, hello);
    open_this_machine(&mut pty, hello);
    let port = expose(&mut pty, &["would be open to anyone"]);
    // Too early, and it says so.
    pty.send("y");
    pty.wait_for("came too early");
    assert_eq!(ask(port), None);
    thread::sleep(Duration::from_millis(1100));
    pty.send("y");
    pty.wait_for(&format!("! open to anyone, port {port}"));
    let state = world.state();
    assert_eq!(who(&state.tunnels[0]), WhoCanConnect::Anyone);
    assert_eq!(state.tunnels[0].status, TunnelStatus::Open);
    pty.send("x");
    pty.wait("no tunnel", |text| !text.contains("open to anyone, port"));
    wait_until("the port", || ask(port).is_none());

    // No is no.
    pty.send(&format!("p{port}\r"));
    pty.wait_for("would be open to anyone");
    thread::sleep(Duration::from_millis(1100));
    pty.send("\r");
    pty.wait("no question", |text| {
        !text.contains("would be open to anyone")
    });
    assert!(world.state().tunnels.is_empty());
    assert_eq!(ask(port), None);
    pty.send("q");
    assert!(pty.wait_for_end().success());
}

#[test]
fn settings_and_hidden_hosts_are_kept() {
    let world = exposes::world("");
    let mut pty = open(&world);
    pty.send(",");
    pty.wait_for("every 10 seconds");
    pty.send("\r30\r");
    pty.wait_for("every 30 seconds");
    pty.send("\u{1b}[B\r");
    pty.wait("no reconnect", |text| {
        let mut lines = text.lines();
        lines.any(|line| line.contains("Reconnect dropped") && line.contains(" no "))
    });
    pty.send("\u{1b}");
    pty.wait("no dialog", |text| !text.contains("Reconnect dropped"));
    pty.send("h");
    pty.wait_for("is hidden. To show it again");
    pty.wait_for("All hosts are hidden");
    let state = world.state();
    let settings = &state.settings;
    assert_eq!(
        (settings.scan_every_seconds, settings.auto_reconnect),
        (30, false)
    );

    pty.send(",\u{1b}[B\u{1b}[B\r");
    pty.wait_for("enter show again");
    pty.send("\r");
    pty.wait("the settings again", |text| {
        text.contains("None. Hide a host with h") && text.contains("Hosts 1")
    });
    pty.send("\u{1b}");
    // Together with the next key, esc would be another key.
    pty.wait("no dialog", |text| !text.contains("─ Settings ─"));
    pty.send("q");
    assert!(pty.wait_for_end().success());
}
