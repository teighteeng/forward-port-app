//! Logins that ask something, in a real terminal: from the keys to the server.

use std::fs;
use std::process::Command;
use std::thread;
use std::time::Duration;

use app::proto::{Answer, ClientKind};

use super::pty::Pty;
use crate::client::{is_done, signal, wait_until};
use crate::logins::{self, assert_killed_in_silence, failed_passwords, password_world, trusting};
use crate::rig::{Rig, locked_key, write_private};
use crate::tunnels::World;

/// What the user types.
const TYPED: &str = "typed-marker-7e2a";

fn open(world: &World) -> Pty {
    let pty = Pty::start(world.home.fwd(&[]));
    pty.wait_for("* Hosts");
    pty
}

/// The user reads the question before typing. Sooner, keys do not count.
fn read(pty: &Pty, question: &str) {
    pty.wait_for(question);
    thread::sleep(Duration::from_millis(1100));
}

fn assert_not_asked(pty: &Pty) {
    assert!(
        !pty.text().contains("Nothing shows while"),
        "{}",
        pty.text()
    );
}

/// A host with a key that has a passphrase, and one behind it that needs the same key.
fn locked_world() -> World {
    let rig = Rig::start();
    let key = rig.dir.join("locked");
    locked_key(&key, TYPED);
    trusting(&rig, &key);
    World::with(rig, |config| {
        let config = config.replace("/client_key", "/locked");
        let behind = config.replace("Host rig", "Host behind\n  ProxyJump rig");
        format!("{behind}\n{config}")
    })
}

/// Nothing of it is in a file, in anything the program has written to the terminal, or on the
/// screen.
#[cfg(target_os = "linux")]
fn assert_nowhere(world: &World, pty: &Pty, secret: &str) {
    for folder in [&world.home.dir, &world.rig.dir] {
        assert_eq!(logins::files_with(folder, secret), [""; 0]);
    }
    let output = pty.output();
    let has_it = |text: &[u8]| {
        let mut parts = text.windows(secret.len());
        parts.any(|part| part == secret.as_bytes())
    };
    assert!(!has_it(&output), "it was written to the terminal");
    assert!(!pty.text().contains(secret));
}

/// The rig's server runs without root, so it accepts no password. That a right one is accepted
/// is tested with a passphrase, which takes the same way.
#[test]
fn a_wrong_password_is_asked_again() {
    let world = password_world();
    let mut pty = open(&world);
    pty.send("\r");
    read(&pty, "asks for the password of");
    let before = pty.output().len();
    pty.send(TYPED);
    thread::sleep(Duration::from_millis(200));
    // Not even its length: nothing is written at all.
    assert_eq!(pty.output().len(), before);
    pty.send("\r");
    for number in 1..3 {
        pty.wait("the next question", |text| {
            text.contains("The server did not accept that") && failed_passwords(&world) == number
        });
        read(&pty, "Nothing shows while you type");
        pty.send(TYPED);
        thread::sleep(Duration::from_millis(100));
        // A busy machine can bring the keys together with the question.
        while pty.text().contains("do not count") {
            thread::sleep(Duration::from_millis(1100));
            pty.send(&format!("\u{15}{TYPED}"));
            thread::sleep(Duration::from_millis(100));
        }
        pty.send("\r");
    }
    pty.wait("the refusal, without the dialog", |text| {
        text.contains("rig refused the login") && !text.contains("Your answer is on its way")
    });
    assert_eq!(failed_passwords(&world), 3);
    #[cfg(target_os = "linux")]
    assert_nowhere(&world, &pty, TYPED);
    pty.send("q");
    assert!(pty.wait_for_end().success());
    #[cfg(target_os = "linux")]
    assert_nowhere(&world, &pty, TYPED);
}

/// Two questions in a row, and a wrong answer before the right one.
#[test]
fn a_locked_key_opens_two_hosts() {
    let world = locked_world();
    let mut pty = open(&world);
    pty.wait_for("> behind");
    pty.send("\r");
    read(&pty, "This login is needed on the way to");
    pty.send("a mistake\r");
    read(&pty, "That did not unlock the key");
    // The keys after the enter are not for the next question.
    pty.send(&format!("{TYPED}\rand more\r"));
    pty.wait("the second question", |text| {
        text.contains("Enter the passphrase") && !text.contains("on the way to")
    });
    thread::sleep(Duration::from_millis(1100));
    assert!(!pty.text().contains("did not unlock"), "{}", pty.text());
    pty.send(&format!("{TYPED}\r"));
    pty.wait_for("connected,");
    assert_not_asked(&pty);
    #[cfg(target_os = "linux")]
    assert_nowhere(&world, &pty, TYPED);
}

#[test]
fn keys_typed_ahead_are_no_answer() {
    let world = password_world();
    let mut pty = open(&world);
    // All at once, before there is a question.
    pty.send("\r");
    pty.wait_for("asks for the password of");
    pty.send("early\r");
    pty.wait_for("Keys from before this question do not count");
    thread::sleep(Duration::from_millis(1100));
    assert_eq!(failed_passwords(&world), 0);
    // And in the same piece as the answer to the first question.
    pty.send("wrong\rahead\rahead\r");
    pty.wait_for("The server did not accept that");
    thread::sleep(Duration::from_millis(2500));
    assert_eq!(failed_passwords(&world), 1);
    pty.wait_for("asks for the password of");
}

#[test]
fn a_paste_with_a_line_break_does_not_send() {
    let world = password_world();
    let mut pty = open(&world);
    pty.send("\r");
    read(&pty, "asks for the password of");
    pty.send("\u{1b}[200~first\rsecond\r\u{1b}[201~");
    pty.wait_for("The pasted text has a line break");
    pty.send("\r");
    pty.wait_for("Nothing was typed yet");
    pty.send(&format!("\u{1b}[200~{TYPED}\r\u{1b}[201~"));
    thread::sleep(Duration::from_secs(1));
    assert_eq!(failed_passwords(&world), 0);
    pty.wait_for("asks for the password of");
    pty.send("\r");
    pty.wait_for("The server did not accept that");
    assert_eq!(failed_passwords(&world), 1);
    #[cfg(target_os = "linux")]
    assert_nowhere(&world, &pty, TYPED);
}

/// However the user leaves, no password goes to the server, and nothing of the login stays.
#[test]
fn leaving_during_a_question_ends_the_login() {
    let leave: [fn(Pty); 4] = [
        |mut pty| {
            pty.send("\u{1b}");
            pty.wait_for("Connect to see which ports");
            assert_not_asked(&pty);
        },
        |mut pty| {
            pty.send("\u{3}");
            assert!(pty.wait_for_end().success());
            pty.assert_restored();
        },
        |mut pty| {
            signal(pty.pid(), "-TERM");
            assert_eq!(pty.wait_for_end().code(), Some(143));
            pty.assert_restored();
        },
        |pty| {
            let mut child = pty.hang_up();
            wait_until("it has ended", || child.try_wait().unwrap().is_some());
        },
    ];
    thread::scope(|scope| {
        for leave in leave {
            scope.spawn(move || {
                let world = password_world();
                let mut pty = open(&world);
                pty.send("\r");
                read(&pty, "asks for the password of");
                pty.send("half");
                leave(pty);
                assert_killed_in_silence(&world);
            });
        }
    });
}

#[test]
fn a_daemon_that_goes_takes_its_question_along() {
    let world = password_world();
    let mut pty = open(&world);
    pty.send("\r");
    read(&pty, "asks for the password of");
    pty.send("half");
    signal(world.home.daemons()[0], "-KILL");
    pty.wait_for("enter continue");
    assert_not_asked(&pty);
    // The rest of the password, with a "q" and an "x", and the enter after it.
    pty.send("qx rest\r");
    pty.wait("the list", |text| {
        text.contains("q quit") && !text.contains("enter continue")
    });
    assert_killed_in_silence(&world);
    // It asks again when the user wants it.
    pty.wait_for("Connect to see which ports");
    pty.send("\r");
    pty.wait_for("asks for the password of");
}

#[test]
fn a_new_host_key_is_trusted_only_with_y() {
    let rig = Rig::start();
    let known = rig.dir.join("new_known_hosts");
    let world = World::with(rig, |config| {
        config
            .replace("/known_hosts", "/new_known_hosts")
            .replace("StrictHostKeyChecking yes", "StrictHostKeyChecking ask")
    });
    let mut pty = open(&world);
    pty.send("\r");
    read(&pty, "Is this really rig?");
    let fingerprint = Command::new("ssh-keygen")
        .arg("-lf")
        .arg(world.rig.dir.join("host_key.pub"))
        .output()
        .unwrap();
    let fingerprint = String::from_utf8(fingerprint.stdout).unwrap();
    pty.wait_for(fingerprint.split(' ').nth(1).unwrap());
    pty.send("\r\ryes\r");
    // The "y" of "yes" is the key. Everything before it was not.
    pty.wait_for("connected,");
    assert!(known.exists());
}

#[test]
fn enter_never_trusts_a_host_key() {
    let rig = Rig::start();
    let known = rig.dir.join("new_known_hosts");
    let world = World::with(rig, |config| {
        config
            .replace("/known_hosts", "/new_known_hosts")
            .replace("StrictHostKeyChecking yes", "StrictHostKeyChecking ask")
    });
    let mut pty = open(&world);
    pty.send("\r");
    read(&pty, "Is this really rig?");
    pty.send("\r\r\r");
    thread::sleep(Duration::from_millis(500));
    pty.wait_for("Is this really rig?");
    pty.send("\u{1b}");
    pty.wait_for("Connect to see which ports");
    assert!(!known.exists());
}

#[test]
fn a_changed_host_key_is_shown_and_never_accepted() {
    let rig = Rig::start();
    let known = rig.dir.join("known_hosts");
    let other = fs::read_to_string(rig.dir.join("client_key.pub")).unwrap();
    let wrong = format!("[127.0.0.1]:{} {other}", rig.port);
    write_private(&known, &wrong);
    let world = World::with(rig, |config| config);
    let mut pty = open(&world);
    pty.send("\r");
    pty.wait_for("! The host key of rig changed");
    let text = pty.wait_for("Fingerprint now");
    assert_eq!(text.matches("SHA256:").count(), 2, "{text}");
    pty.send("\r\ry\r");
    thread::sleep(Duration::from_millis(500));
    pty.wait_for("Fingerprint now");
    pty.send("c");
    pty.wait_for("sent to the clipboard");
    // As every terminal reads it.
    let decoded = Command::new("/bin/sh")
        .args(["-c", "printf %s \"$0\" | openssl base64 -d -A"])
        .arg(pty.clipboard().unwrap())
        .output()
        .unwrap();
    let command = String::from_utf8(decoded.stdout).unwrap();
    assert!(command.starts_with("ssh-keygen "), "{command}");
    assert_eq!(fs::read_to_string(&known).unwrap(), wrong);
    pty.send("\u{1b}");
    pty.wait_for("enter see what changed");
    assert!(world.home.masters().is_empty());

    // The command does what it says, and then it is a new key.
    let removed = Command::new("/bin/sh").args(["-c", &command]).output();
    assert!(removed.unwrap().status.success());
    assert!(!fs::read_to_string(&known).unwrap().contains(&other));
}

/// A question still works in a terminal that is too small for the lists.
#[test]
fn a_question_fits_a_small_terminal() {
    let world = locked_world();
    let mut pty = open(&world);
    pty.wait_for("> behind");
    pty.send("\u{1b}[B\r");
    pty.wait_for("> rig");
    pty.wait_for("Enter the passphrase");
    pty.resize(40, 8);
    pty.wait_for("pgup/pgdn scroll");
    let text = pty.wait_for("Passphrase ");
    assert!(text.contains("esc cancel"), "{text}");
    // Without any room, nothing is typed anywhere.
    pty.resize(30, 6);
    pty.wait_for("Terminal too small");
    pty.send("q\r");
    pty.resize(80, 12);
    read(&pty, "Enter the passphrase");
    pty.send(&format!("{TYPED}\r"));
    pty.wait_for("Terminal too small");
    pty.resize(80, 24);
    pty.wait_for("connected,");
}

#[test]
fn a_stop_forgets_what_was_typed_and_keeps_the_question() {
    let world = locked_world();
    let program = world.home.fwd(&[]);
    let words: Vec<_> = std::iter::once(program.get_program())
        .chain(program.get_args())
        .map(|word| word.to_str().unwrap())
        .collect();
    let mut shell = Command::new("/bin/sh");
    shell.arg("-i").env_remove("ENV").env("PS1", "ready> ");
    shell.current_dir("/");
    let mut pty = Pty::start(shell);
    pty.wait_for("ready> ");
    pty.send(&format!("{}\n", words.join(" ")));
    pty.wait_for("> behind");
    pty.send("\u{1b}[B\r");
    read(&pty, "Enter the passphrase");
    pty.send("half");
    pty.send("\u{1a}");
    pty.wait("the shell", |text| {
        text.contains("ready> ") && !text.contains("Hosts")
    });
    pty.send("fg\n");
    read(&pty, "What you had typed was thrown away");
    pty.send(&format!("{TYPED}\r"));
    pty.wait_for("connected,");
}

#[test]
fn a_login_of_the_menu_bar_app_asks_nothing_here() {
    let world = password_world();
    let mut menu = logins::screen(&world.home, ClientKind::MenuBar);
    let question = logins::ask(&mut menu, "rig");
    let mut pty = open(&world);
    pty.send("\r");
    pty.wait_for("Logging in from the menu bar");
    thread::sleep(Duration::from_millis(500));
    assert_not_asked(&pty);
    // Enter did not start one of its own.
    assert_eq!(world.home.masters().len(), 1);
    logins::answer(&mut menu, &question, Answer::Cancel);
    assert!(!is_done(&menu.wait_for("a1")));
    pty.wait_for("Connect to see which ports");
}

#[test]
fn a_host_is_added_and_removed_by_keys() {
    let world = World::new();
    let mut pty = open(&world);
    pty.send("a");
    pty.wait_for("Add a host");
    // Its port answers nobody, on this machine only.
    let port = crate::rig::free_port();
    pty.send(&format!("rig\t127.0.0.1\t{port}\tnobody\r"));
    pty.wait_for("Another host already has this name");
    pty.send("-two\r");
    pty.wait("the form closes", |text| !text.contains("Add a host"));
    pty.wait_for("> rig-two");
    let file = fs::read_to_string(world.home.paths().hosts_file()).unwrap();
    assert!(file.contains("rig-two") && file.contains(&port.to_string()));
    pty.send("x");
    pty.wait_for("Remove rig-two?");
    pty.send("\r");
    pty.wait("it closes", |text| !text.contains("Remove rig-two?"));
    pty.send("x");
    pty.wait_for("Remove rig-two?");
    pty.send("y");
    pty.wait("it is gone", |text| !text.contains("rig-two"));
}

/// Takes two minutes: `cargo test -- --ignored`.
#[test]
#[ignore = "takes two minutes"]
fn a_question_nobody_answers_says_so() {
    let world = password_world();
    let mut pty = open(&world);
    pty.send("\r");
    read(&pty, "asks for the password of");
    pty.send("half");
    thread::sleep(Duration::from_secs(110));
    pty.wait_for("The login took almost 2 minutes");
    assert_not_asked(&pty);
    pty.send("qx rest\r");
    pty.wait("the list", |text| !text.contains("enter continue"));
    assert_killed_in_silence(&world);
}

/// How a text is found in the memory of a process.
#[cfg(target_os = "linux")]
#[derive(Debug, Default, PartialEq)]
struct Traces {
    as_text: bool,
    /// Its letters, all with the same distance, as in a list of keys.
    spread: bool,
}

/// In all memory that this process can write to. `None` when the system does not let us read it.
#[cfg(target_os = "linux")]
fn traces_in(pid: u32, wanted: &str) -> Option<Traces> {
    use std::io::{Read, Seek, SeekFrom};
    let maps = fs::read_to_string(format!("/proc/{pid}/maps")).unwrap();
    let mut memory = fs::File::open(format!("/proc/{pid}/mem")).ok()?;
    let letters: Vec<_> = wanted.chars().map(|c| (c as u32).to_ne_bytes()).collect();
    let mut traces = Traces::default();
    for line in maps.lines() {
        let mut words = line.split(' ');
        let (range, rights) = (words.next().unwrap(), words.next().unwrap());
        if !rights.starts_with("rw") {
            continue;
        }
        let (start, end) = range.split_once('-').unwrap();
        let number = |text| u64::from_str_radix(text, 16).unwrap();
        let mut bytes = vec![0; (number(end) - number(start)) as usize];
        memory.seek(SeekFrom::Start(number(start))).unwrap();
        // Some special places cannot be read.
        if memory.read_exact(&mut bytes).is_err() {
            continue;
        }
        // SAFETY: both places are ours and have this size.
        let found = unsafe {
            let (place, size) = (bytes.as_ptr().cast(), bytes.len());
            libc::memmem(place, size, wanted.as_ptr().cast(), wanted.len())
        };
        traces.as_text |= !found.is_null();
        let words = bytes.as_chunks::<4>().0;
        traces.spread |= (words.iter().enumerate())
            .filter(|(_, word)| **word == letters[0])
            .any(|(place, _)| {
                (1..=16).any(|step| {
                    let mut there = (0..).map(|n| words.get(place + n * step));
                    letters
                        .iter()
                        .all(|letter| there.next().unwrap() == Some(letter))
                })
            });
    }
    Some(traces)
}

/// As soon as ssh has a typed answer, the daemon has no trace of it, and the screen has it nowhere as
/// a text. The keys themselves are still in the queue of crossterm, see `wipe.rs`: this test says
/// whether it finds them. Only what is started here can be looked at, so it starts the daemon.
#[cfg(target_os = "linux")]
#[test]
fn a_typed_answer_is_not_kept_as_a_text() {
    let world = locked_world();
    let log = world.rig.dir.join("daemon-output");
    let file = fs::File::create(log).unwrap();
    let mut daemon = (world.home.fwd(&["daemon"])).stdout(file).spawn().unwrap();
    wait_until("the daemon is there", || {
        std::os::unix::net::UnixStream::connect(world.home.paths().socket()).is_ok()
    });
    let mut pty = open(&world);
    pty.wait_for("> behind");
    pty.send("\u{1b}[B\r");
    read(&pty, "Enter the passphrase");
    // Key by key, as a person does.
    for letter in TYPED.chars() {
        pty.send(&letter.to_string());
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(Duration::from_millis(200));
    match traces_in(pty.pid(), TYPED) {
        Some(traces) => assert!(traces.as_text, "this test would find nothing"),
        None => {
            eprintln!("NOT TESTED: this system lets nobody read the memory of a process");
            let _ = daemon.kill();
            let _ = daemon.wait();
            return;
        }
    }
    pty.send("\r");
    pty.wait_for("connected,");
    let screen = traces_in(pty.pid(), TYPED).unwrap();
    assert!(!screen.as_text);
    eprintln!(
        "the keys are still in the screen's memory: {}",
        screen.spread
    );
    let worker = world.home.daemons()[0];
    assert_eq!(traces_in(worker, TYPED), Some(Traces::default()));
    let limits = fs::read_to_string(format!("/proc/{}/limits", pty.pid())).unwrap();
    let core = limits.lines().find(|l| l.starts_with("Max core file size"));
    let numbers: Vec<_> = core.unwrap().split_whitespace().skip(4).take(2).collect();
    assert_eq!(numbers, ["0", "0"]);
    // Else it would start the daemon again.
    pty.send("q");
    pty.wait_for_end();
    world.home.kill_daemon_and_parent();
    let _ = daemon.wait();
}
