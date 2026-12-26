//! The ssh processes that a daemon before this one may have left behind, and how they end.
//!
//! A process number can belong to another program at any moment, so nothing is ever ended by its
//! number alone: the list of processes is read right before every signal, and only a process with
//! the command line of ours gets one.
//!
//! Every ssh that a daemon starts leads a group of its own, with all that it starts in turn: the
//! ssh of a jump host, a `ProxyCommand`. So the group says what belongs together.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use super::run::run;

const LIST_LIMIT: Duration = Duration::from_secs(2);

/// For the system to clean up after a kill.
const KILL_LIMIT: Duration = Duration::from_secs(1);

/// One process of this user.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub pid: u32,
    pub group: u32,
    parent: u32,
    args: String,
}

/// `None` when nobody can tell.
pub fn list() -> Option<Vec<Row>> {
    let mut command = Command::new("ps");
    command.args(["-A", "-ww", "-o", "pid=", "-o", "pgid=", "-o", "ppid="]);
    command.args(["-o", "uid=", "-o", "args="]);
    let output = run(command, b"", LIST_LIMIT).ok()?;
    // SAFETY: takes nothing and cannot fail.
    let user = unsafe { libc::getuid() };
    let rows = rows(&String::from_utf8_lossy(&output.stdout), user);
    // At least this process itself is there.
    let own = std::process::id();
    rows.iter().any(|row| row.pid == own).then_some(rows)
}

fn rows(ps: &str, user: u32) -> Vec<Row> {
    let row = |line: &str| {
        let (pid, rest) = line.trim_start().split_once(' ')?;
        let (group, rest) = rest.trim_start().split_once(' ')?;
        let (parent, rest) = rest.trim_start().split_once(' ')?;
        let (owner, args) = rest.trim_start().split_once(' ')?;
        let is_ours = owner.parse() == Ok(user);
        is_ours.then_some(Row {
            pid: pid.parse().ok()?,
            group: group.parse().ok()?,
            parent: parent.parse().ok()?,
            args: args.trim_start().to_string(),
        })
    };
    ps.lines().filter_map(row).collect()
}

/// A text to find in a command line. `ps` can write other characters for the ones that are not
/// ASCII, so only the pieces between them have to be the same.
struct Needle(Vec<Vec<u8>>);

impl Needle {
    fn new(text: &[u8]) -> Self {
        let pieces = text.split(|byte| !byte.is_ascii());
        Self(pieces.filter(|p| !p.is_empty()).map(Vec::from).collect())
    }

    /// What comes after it.
    fn find<'a>(&self, args: &'a [u8]) -> Option<&'a [u8]> {
        let (first, others) = self.0.split_first()?;
        (0..args.len()).find_map(|start| {
            let mut rest = args[start..].strip_prefix(first.as_slice())?;
            for piece in others {
                let is_other = |byte: &u8| *byte == b'?' || !byte.is_ascii();
                let skipped = rest.iter().take_while(|byte| is_other(byte)).count();
                rest = rest[skipped..].strip_prefix(piece.as_slice())?;
            }
            Some(rest)
        })
    }
}

/// Whose processes are meant: those with this state folder in their command line.
pub struct Folder {
    /// Of our config, of the log, or of a socket.
    anything: Needle,
    socket: Needle,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    Group(u32),
    One(u32),
}

impl Folder {
    pub fn new(state_dir: &Path) -> Self {
        let mut folder = state_dir.as_os_str().as_bytes().to_vec();
        folder.push(b'/');
        let mut socket = b" -S ".to_vec();
        socket.extend(super::socket_argument(Path::new(OsStr::from_bytes(&folder))).as_bytes());
        socket.extend(b"s/");
        Self {
            anything: Needle::new(&folder),
            socket: Needle::new(&socket),
        }
    }

    fn names(&self, row: &Row) -> bool {
        is_ssh(row) && self.anything.find(row.args.as_bytes()).is_some()
    }

    /// The name of the socket that an ssh of ours makes or talks to.
    fn socket_of<'a>(&self, row: &'a Row) -> Option<&'a [u8]> {
        let rest = self.socket.find(row.args.as_bytes())?;
        let name = rest.split(|byte| *byte == b' ').next();
        name.filter(|_| is_ssh(row))
    }

    /// Whether this process is the master with this socket.
    pub fn is_master(&self, rows: &[Row], pid: u32, socket: &str) -> bool {
        rows.iter().any(|row| {
            row.pid == pid
                && row.group == pid
                && row.args.contains(" ControlMaster=yes ")
                && self.socket_of(row) == Some(socket.as_bytes())
        })
    }

    /// Whether the group is still the one of this master. After its end, what it has started can
    /// still be there, and as long as that is so, nobody else gets its number.
    fn is_group(&self, rows: &[Row], pid: u32, socket: &str) -> bool {
        match rows.iter().any(|row| row.pid == pid) {
            true => self.is_master(rows, pid, socket),
            false => rows.iter().any(|row| row.group == pid),
        }
    }

    /// Signals to a master that this daemon has not started, and to all that it has.
    pub fn signal(&self, pid: u32, socket: &str, signals: &[i32]) {
        // Without a list: it was there a moment ago, see `Master::watch_adopted`.
        if list().is_none_or(|rows| self.is_group(&rows, pid, socket)) {
            signals.iter().for_each(|&it| send(Target::Group(pid), it));
        }
    }

    /// Every ssh of ours outside of the groups in `kept` and of those that this process has
    /// started itself.
    fn left_behind(&self, rows: &[Row], kept: &[u32]) -> Vec<Target> {
        let own = std::process::id();
        let is_own = |group| (rows.iter()).any(|row| row.pid == group && row.parent == own);
        let mut found = Vec::new();
        for row in rows {
            if kept.contains(&row.group) || is_own(row.group) {
                continue;
            }
            // The short check of a jump host has no socket.
            let is_ours = || {
                self.socket_of(row).is_some() || self.names(row) && row.args.contains(" -S none ")
            };
            if row.pid == row.group {
                if is_ours() {
                    found.push(Target::Group(row.pid));
                }
            } else if self.names(row) && !rows.iter().any(|leader| leader.pid == row.group) {
                // Its master is gone. With a leader that is not ours, it is an ssh that the user
                // has started with our config, together with who knows what.
                found.push(Target::One(row.pid));
            }
        }
        found
    }

    /// Ends every ssh of an earlier daemon, except the masters in `kept` with their groups.
    /// Whether none is left for certain. Can be called again at any time.
    ///
    /// Any of them can be in the middle of a login, where an ssh that loses its question sends an
    /// empty password. So they are all stopped before they are all killed.
    pub fn end_others(&self, kept: &[u32]) -> bool {
        let deadline = Instant::now() + KILL_LIMIT;
        loop {
            let Some(rows) = list() else { return false };
            let found = self.left_behind(&rows, kept);
            if found.is_empty() {
                return true;
            }
            found.iter().for_each(|&it| send(it, libc::SIGSTOP));
            found.iter().for_each(|&it| send(it, libc::SIGKILL));
            if Instant::now() > deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn is_ssh(row: &Row) -> bool {
    let program = row.args.split(' ').next().unwrap_or("");
    program.rsplit('/').next() == Some("ssh")
}

fn send(target: Target, signal: i32) {
    let number = match target {
        Target::Group(pid) => -(pid as i32),
        Target::One(pid) => pid as i32,
    };
    // Never everybody (-1) and never our own group (0).
    if !(-1..=1).contains(&number) {
        // SAFETY: touches no memory.
        unsafe { libc::kill(number, signal) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = "/home/me/.local/state/fwd";

    fn folder() -> Folder {
        Folder::new(Path::new(DIR))
    }

    fn master(pid: u32, id: &str) -> Row {
        let args = format!(
            "ssh -F {DIR}/ssh_config -N -T -S {DIR}/s/{id} -o ControlMaster=yes -o x=y -E \
             {DIR}/log/ssh-{id}.log -- rig"
        );
        row(pid, pid, &args)
    }

    fn row(pid: u32, group: u32, args: &str) -> Row {
        Row {
            pid,
            group,
            parent: 1,
            args: args.into(),
        }
    }

    #[test]
    fn only_processes_of_the_user_are_listed() {
        let ps = "    1     1     0     0 init\n   10    10     1  1000 ssh a  b\n\
                  \x20  11    10     1  1000 x\n   12    12     1  1001 ssh\n bad\n";
        assert_eq!(rows(ps, 1000), [row(10, 10, "ssh a  b"), row(11, 10, "x")]);
        // The real one has at least this test.
        assert!(list().is_some_and(|rows| rows.iter().any(|row| row.pid == std::process::id())));
    }

    #[test]
    fn a_number_alone_is_no_master() {
        let ours = folder();
        let other = row(
            12,
            12,
            &master(12, "aa").args.replace(DIR, "/home/me/other"),
        );
        let rows = [master(10, "aa"), row(11, 10, "ssh -W"), other];
        assert!(ours.is_master(&rows, 10, "aa"));
        for (pid, id) in [(10, "bb"), (10, "a"), (11, "aa"), (12, "aa"), (13, "aa")] {
            assert!(!ours.is_master(&rows, pid, id), "{pid} {id}");
        }
        // Its master has ended, and what it started has not.
        assert!(ours.is_group(&rows[1..], 10, "aa"));
        assert!(!ours.is_group(&rows[2..], 10, "aa"));
        // Another program has the number.
        let taken = [row(10, 10, "vim"), row(11, 10, "sleep")];
        assert!(!ours.is_group(&taken, 10, "aa"));
    }

    #[test]
    fn everything_outside_of_a_kept_group_goes_and_nothing_else() {
        let jump = |pid, group| {
            row(
                pid,
                group,
                &format!("/usr/bin/ssh -F {DIR}/ssh_config_login -W [b]:22 a"),
            )
        };
        let rows = [
            master(10, "aa"),
            jump(11, 10),
            row(12, 10, "sh -c proxy"),
            master(20, "bb"),
            jump(21, 20),
            // A scan that was running, also through a kept master.
            row(
                30,
                30,
                &format!("ssh -F /dev/null -S {DIR}/s/aa -o x=y -T -- master /bin/sh"),
            ),
            // The short check of a jump host, with a jump host of its own.
            row(
                40,
                40,
                &format!("ssh -F {DIR}/ssh_config -N -T -S none -l me -- edge"),
            ),
            jump(41, 40),
            // Its master is gone.
            jump(51, 50),
            // By the user: alone, and in a script.
            row(60, 60, &format!("ssh -F {DIR}/ssh_config rig")),
            row(70, 70, "sh script"),
            row(71, 70, &format!("ssh -F {DIR}/ssh_config rig")),
            row(80, 80, &format!("vim {DIR}/ssh_config")),
            row(90, 90, &format!("fwd --state-dir {DIR} daemon")),
            row(
                95,
                95,
                &format!("ssh -S {DIR}2/s/aa -o ControlMaster=yes -- x"),
            ),
        ];
        use Target::*;
        let found = folder().left_behind(&rows, &[10]);
        assert_eq!(found, [Group(20), Group(30), Group(40), One(51)]);
    }

    #[test]
    fn what_this_process_has_started_is_not_left_behind() {
        let own = Row {
            parent: std::process::id(),
            ..master(20, "aa")
        };
        let jump = format!("ssh -F {DIR}/ssh_config_login -W [b]:22 a");
        let rows = [master(10, "aa"), own, row(21, 20, &jump)];
        assert_eq!(folder().left_behind(&rows, &[]), [Target::Group(10)]);
    }

    #[test]
    fn a_folder_is_found_as_ps_writes_it() {
        let odd = Folder::new(Path::new("/home/zoë/ü 100%/fwd"));
        for folder in [
            "/home/zoë/ü 100%%/fwd",
            "/home/zo??/?? 100%%/fwd",
            "/home/zo?/? 100%%/fwd",
        ] {
            let args = format!("ssh -S {folder}/s/aa -o ControlMaster=yes -- x");
            assert!(odd.is_master(&[row(10, 10, &args)], 10, "aa"), "{folder}");
        }
        let args = "ssh -S /home/zoe/u 100%%/fwd/s/aa -o ControlMaster=yes -- x";
        assert!(!odd.is_master(&[row(10, 10, args)], 10, "aa"));
    }
}
