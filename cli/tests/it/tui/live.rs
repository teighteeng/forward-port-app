//! Whole sessions on a real screen with a real sshd, written by a reviewer: what must never open,
//! and what the screen says then.

use std::thread;
use std::time::{Duration, Instant};

use app::proto::state::{TunnelStatus, WhoCanConnect};

use super::pty::Pty;
use crate::client::signal;
use crate::exposes::{self, PUBLIC, Program, named, server_port, who};
use crate::tunnels::{World, ask, program};

fn open(world: &World) -> Pty {
    let pty = Pty::start(world.home.fwd(&[]));
    pty.wait_for("* Hosts");
    pty
}

/// As long as the screen gets: a busy machine takes several seconds to open a port.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + super::pty::LIMIT;
    while !done() {
        assert!(Instant::now() < deadline, "never: {what}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// The list of this machine's ports, with only this one.
fn machine(pty: &mut Pty, port: u16) {
    pty.send("\r");
    pty.wait_for("connected,");
    pty.send("2");
    // The list is there. Before that there is nothing to filter, and the digits are keys.
    pty.wait("the ports of this machine", |text| {
        text.contains("[ 2 This machine") && text.contains("/ filter")
    });
    pty.send(&format!("r/{port}\r"));
    pty.wait_for(&format!("on 127.0.0.1:{port}"));
}

/// Longer than a question must be there before a yes counts.
fn read() {
    thread::sleep(Duration::from_millis(1300));
}

/// The question is about `alpha`, and `beta` has the port by the time of the yes. No scan has
/// seen it: the next one comes in an hour.
#[test]
fn a_yes_opens_nothing_for_a_program_that_no_scan_has_seen() {
    let world = exposes::world(PUBLIC);
    let local = server_port();
    let alpha = Program::start(&world, "alpha", local);
    let mut pty = open(&world);
    pty.send(",\r3600\r");
    pty.wait_for("every 3600 seconds");
    pty.send("\u{1b}");
    pty.wait("no dialog", |text| !text.contains("every 3600 seconds"));
    machine(&mut pty, local);
    let server = server_port();
    pty.send(&format!("p{server}\r"));
    let text = pty.wait_for("would be open to anyone");
    assert!(text.contains("alpha on port"), "{text}");
    drop(alpha);
    let _beta = Program::start(&world, "beta", local);
    read();
    pty.send("y");
    pty.wait_for("is not the same any more");
    assert_eq!(ask(server), None);
    assert!(world.state().tunnels.is_empty());

    // The list has the new one at once, and a yes for that one counts.
    pty.wait_for(&format!("{local}  beta"));
    // It is another row, so it has to be picked again.
    pty.send("\u{1b}[B");
    pty.wait_for(&format!("beta on 127.0.0.1:{local}"));
    pty.send(&format!("p{server}\r"));
    let text = pty.wait_for("would be open to anyone");
    assert!(text.contains("beta on"), "{text}");
    read();
    pty.send("y");
    pty.wait_for("! open to anyone, port");
    assert_eq!(world.state().tunnels[0].program, named("beta"));
}

/// Another program behind a public port, another port for it, and a connection that goes.
#[test]
fn a_day_of_a_public_port() {
    let world = exposes::world(PUBLIC);
    let local = server_port();
    let alpha = Program::start(&world, "alpha", local);
    let mut pty = open(&world);
    machine(&mut pty, local);
    let server = server_port();
    pty.send(&format!("p{server}\r"));
    pty.wait_for("would be open to anyone");
    read();
    pty.send("y");
    pty.wait_for(&format!("! open to anyone, port {server}"));
    pty.send("s");
    wait_until("saved", || world.state().tunnels[0].saved);

    drop(alpha);
    let beta = Program::start(&world, "beta", local);
    pty.wait_for("! closed");
    assert_eq!(ask(server), None);
    pty.send("t");
    pty.wait_for("Needs a look 1");
    // Enter is no choice for a closed one.
    pty.send("\r\r");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(ask(server), None);
    pty.send("e");
    pty.wait_for("to anyone?");
    pty.send("y");
    pty.wait_for("came too early");
    assert_eq!(ask(server), None);
    read();
    pty.send("y");
    wait_until("beta", || ask(server).as_deref() == Some("beta"));
    pty.wait_for("x stop");
    pty.send("x");
    pty.wait_for("Saved, not running 1");
    pty.wait_for("enter start, open to anyone");
    wait_until("closed", || ask(server).is_none());

    let other = server_port();
    let question = format!("Open port {other} to anyone?");
    for yes in [false, true] {
        pty.send("p");
        pty.wait_for("Another port for");
        pty.send(&format!("{other}\r"));
        pty.wait_for(&question);
        read();
        assert_eq!(ask(other), None);
        pty.send(if yes { "y" } else { "\r" });
        pty.wait("no question", |text| !text.contains(&question));
        if !yes {
            thread::sleep(Duration::from_millis(500));
            assert_eq!(ask(other), None);
            assert_eq!(world.state().tunnels[0].server_port, server);
        }
    }
    wait_until("beta", || ask(other).as_deref() == Some("beta"));
    assert_eq!(ask(server), None);

    // The connection goes, and it does not come back by itself.
    pty.wait_for("a auto reconnect");
    pty.send("a");
    wait_until("the setting", || !world.state().tunnels[0].auto_reconnect);
    signal(world.master(), "-KILL");
    let text = pty.wait_for("enter start, open to anyone");
    let sentence = format!("Starting it opens port {other}");
    assert!(text.contains(&sentence), "{text}");
    wait_until("closed", || ask(other).is_none());
    pty.send("\r");
    wait_until("beta", || ask(other).as_deref() == Some("beta"));
    drop(beta);
}

/// `Q` while the daemon hangs and then dies: the screen stays, and the next `Q` still works.
#[test]
fn a_quit_that_fails_can_be_done_again() {
    let world = exposes::world("");
    let hello = program("hello");
    let mut pty = open(&world);
    machine(&mut pty, hello);
    let server = server_port();
    pty.send(&format!("p{server}\r"));
    pty.wait_for("server only, port");
    let daemon = world.home.daemons();
    signal(daemon[0], "-STOP");
    pty.send("Q");
    pty.wait_for("Stop 1 tunnel and quit?");
    pty.send("y");
    pty.wait_for("Stopping everything");
    signal(daemon[0], "-KILL");
    pty.wait("the question is gone", |text| {
        !text.contains("Stopping everything")
    });
    // What came in its place counts no keys until enter.
    pty.wait_for("enter");
    pty.send("\r");
    wait_until("the end", || {
        pty.send("Q");
        thread::sleep(Duration::from_millis(500));
        pty.text().contains("and quit?")
    });
    pty.send("y");
    assert!(pty.wait_for_end().success());
    assert_eq!(ask(server), None);
    assert!(world.home.masters().is_empty());
}

/// A yes counts only after the end of the question was there, also when a window gets small.
#[test]
fn a_small_window_shows_the_whole_question_before_a_yes() {
    let world = exposes::world(PUBLIC);
    let local = server_port();
    let _alpha = Program::start(&world, "alpha", local);
    let mut pty = open(&world);
    machine(&mut pty, local);
    let server = server_port();
    pty.send(&format!("p{server}\r"));
    pty.wait_for("would be open to anyone");
    pty.resize(39, 8);
    pty.wait_for("too small");
    pty.resize(40, 8);
    pty.wait_for("open to anyone?");
    read();
    for _ in 0..8 {
        assert_eq!(ask(server), None);
        if !pty.text().contains("more below") {
            break;
        }
        // The first one only scrolls.
        pty.send("y");
        thread::sleep(Duration::from_millis(300));
    }
    read();
    pty.send("y");
    wait_until("alpha", || ask(server).as_deref() == Some("alpha"));
    wait_until("the check", || {
        let state = world.state();
        let tunnel = &state.tunnels[0];
        tunnel.status == TunnelStatus::Open && who(tunnel) == WhoCanConnect::Anyone
    });
}
