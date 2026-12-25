use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::rig::{Rig, free_port};

#[test]
fn logs_in_and_runs_one_command() {
    let rig = Rig::start();
    // -v makes ssh name every file it tries.
    let output = rig
        .ssh()
        .args(["-v", "echo from-the-rig"])
        .output()
        .expect("run ssh");
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{log}");
    assert!(!log.contains("/.ssh"), "ssh looked outside the rig:\n{log}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "from-the-rig"
    );
}

#[test]
fn a_busy_first_port_is_tried_again() {
    let busy = TcpListener::bind("127.0.0.1:0").unwrap();
    let busy_port = busy.local_addr().unwrap().port();
    let mut tried = Vec::new();
    let rig = Rig::start_on(|| {
        tried.push(if tried.is_empty() {
            busy_port
        } else {
            free_port()
        });
        *tried.last().unwrap()
    });
    assert!(tried.len() > 1);
    assert_ne!(rig.port, busy_port);
    let status = rig.ssh().arg("true").status().expect("run ssh");
    assert!(status.success());
}

#[test]
fn stopping_leaves_nothing_behind() {
    let rig = Rig::start();
    let (port, dir) = (rig.port, rig.dir.clone());
    // A session that is still open when the rig stops.
    let mut session = rig
        .ssh()
        .arg("echo up; sleep 60")
        .stdout(Stdio::piped())
        .spawn()
        .expect("run ssh");
    let mut line = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(session.stdout.take().unwrap()),
        &mut line,
    )
    .unwrap();
    assert_eq!(line.trim(), "up");

    drop(rig);

    let deadline = Instant::now() + Duration::from_secs(5);
    while session.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            let _ = session.kill();
            panic!("the session outlived the rig");
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    assert!(!dir.exists());
    let ps = Command::new("ps")
        .args(["-A", "-o", "args="])
        .output()
        .unwrap();
    let left = String::from_utf8_lossy(&ps.stdout);
    assert!(!left.contains(dir.to_str().unwrap()), "{left}");
}
