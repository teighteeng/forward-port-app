//! The daemon's side of one askpass helper: which ssh has started it, and its answer.

use std::io::Write;
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::Duration;

use crate::paths::LOGIN_SSH_CONFIG;
use crate::proto::Secret;
use crate::proto::askpass::AskpassReply;
use crate::proto::frame::to_line;
use crate::ssh::run::run;

/// What ssh asks through a helper.
pub struct Asked {
    pub token: Secret,
    pub text: String,
    /// `SSH_ASKPASS_PROMPT`.
    pub kind: String,
    pub asker: Processes,
}

/// Empty when the helper is already gone.
#[derive(Debug, Default, PartialEq)]
pub struct Processes {
    /// The ssh that asks, then the process that started that one, and so on.
    pub pids: Vec<u32>,
    /// Whether the ssh that asks has our config, which ssh also gives to the ssh of a jump host.
    /// One that the user wrote in a command does not have it.
    pub has_our_config: bool,
}

impl Processes {
    /// How deep the ssh that asks is below `first`, the one that the daemon started. None when it
    /// is not one of the login's own.
    pub fn place_below(&self, first: Option<u32>) -> Option<usize> {
        let place = self.pids.iter().position(|&pid| Some(pid) == first);
        place.filter(|_| self.has_our_config)
    }
}

/// Waits for its answer. Without one, ssh would send an empty password: kill the ssh first, then
/// drop this, which closes the connection.
pub struct Helper(UnixStream);

impl Helper {
    pub fn new(stream: UnixStream) -> Self {
        Self(stream)
    }

    pub fn answer(self, answer: Secret) {
        self.send(&AskpassReply::AskpassAnswer { answer });
    }

    /// Only where ssh does not take silence for an empty password.
    pub fn say_no(self) {
        self.send(&AskpassReply::AskpassCancel);
    }

    /// ssh takes about a thousand characters, which always fit in the socket. A longer answer
    /// must not hold up the daemon, should the helper not read.
    fn send(mut self, reply: &AskpassReply) {
        let _ = self.0.set_write_timeout(Some(Duration::from_secs(1)));
        if let Ok(line) = to_line(reply) {
            let _ = self.0.write_all(&line);
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // The thread that reads from it has a copy, so closing this one is not enough.
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// The parent of the helper at the other end, its parent, and so on.
pub fn processes_behind(stream: &UnixStream) -> Processes {
    let mut command = Command::new("ps");
    command.args(["-A", "-ww", "-o", "pid=", "-o", "ppid=", "-o", "args="]);
    let Some(helper) = peer(stream) else {
        return Processes::default();
    };
    let Ok(output) = run(command, b"", Duration::from_secs(5)) else {
        return Processes::default();
    };
    parents(helper, &String::from_utf8_lossy(&output.stdout))
}

fn parents(of: u32, ps: &str) -> Processes {
    let row = |pid: u32| {
        ps.lines().find_map(|line| {
            let (number, rest) = line.trim_start().split_once(' ')?;
            let (parent, args) = rest.trim_start().split_once(' ')?;
            (number.parse() == Ok(pid)).then_some((parent.parse().ok()?, args))
        })
    };
    let mut pids: Vec<u32> = Vec::new();
    let mut last = of;
    while let Some((next, _)) = row(last).filter(|(next, _)| *next > 1 && !pids.contains(next)) {
        pids.push(next);
        last = next;
    }
    // Only the name: ps can write another character for one of the folder.
    let ours = format!("/{LOGIN_SSH_CONFIG}");
    let asks = pids.first().and_then(|&pid| row(pid));
    Processes {
        has_our_config: asks.is_some_and(|(_, args)| args.contains(&ours)),
        pids,
    }
}

/// The process at the other end.
#[cfg(target_os = "macos")]
fn peer(stream: &UnixStream) -> Option<u32> {
    let mut pid: libc::pid_t = 0;
    socket_option(stream, libc::SOL_LOCAL, libc::LOCAL_PEERPID, &mut pid)?;
    u32::try_from(pid).ok()
}

#[cfg(not(target_os = "macos"))]
fn peer(stream: &UnixStream) -> Option<u32> {
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    socket_option(stream, libc::SOL_SOCKET, libc::SO_PEERCRED, &mut peer)?;
    u32::try_from(peer.pid).ok()
}

fn socket_option<T: Copy>(stream: &UnixStream, level: i32, name: i32, value: &mut T) -> Option<()> {
    let mut size = size_of::<T>() as libc::socklen_t;
    // SAFETY: the socket is open, and the call writes at most `size` bytes into `value`, which is
    // made of plain numbers.
    let result = unsafe {
        let value = std::ptr::from_mut(value).cast();
        libc::getsockopt(stream.as_raw_fd(), level, name, value, &mut size)
    };
    (result == 0).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parents_come_from_ps() {
        let ps = "    1     0 init\n   10     1 fwd daemon\n\
                  \x20  11    10 ssh -F /x/ssh_config_login rig\n\
                  \x20  12    11 ssh -F /x/ssh_config_login -W [b]:22 a\n\
                  \x20  13    12 fwd text\n   14    11 ssh a\n   15    14 fwd text\n  bad line\n";
        let own = parents(13, ps);
        assert_eq!(own.pids, [12, 11, 10]);
        assert_eq!(own.place_below(Some(11)), Some(1));
        assert_eq!(own.place_below(Some(99)), None);
        assert_eq!(own.place_below(None), None);
        // As deep as the one for a jump host, but from a command of the user.
        let other = parents(15, ps);
        assert_eq!(other.pids, [14, 11, 10]);
        assert_eq!(other.place_below(Some(11)), None);
        assert_eq!(parents(10, ps), Processes::default());
        assert_eq!(parents(99, ps), Processes::default());
        // Never without end.
        assert_eq!(parents(5, "5 6 a\n6 5 b\n").pids, [6, 5]);
    }

    #[test]
    fn the_process_at_the_other_end_is_known() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        assert_eq!(peer(&ours), Some(std::process::id()));
        // SAFETY: takes nothing and cannot fail.
        let parent = unsafe { libc::getppid() } as u32;
        assert_eq!(processes_behind(&ours).pids.first(), Some(&parent));
    }
}
