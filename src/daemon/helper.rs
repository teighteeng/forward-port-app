//! The daemon's side of one askpass helper: which ssh has started it, and its answer.

use std::io::Write;
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::Duration;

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
    /// The ssh that asks, then the process that started that one, and so on.
    pub processes: Vec<u32>,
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

/// The parent of the helper at the other end, its parent, and so on. Empty when the helper is
/// already gone.
pub fn processes_behind(stream: &UnixStream) -> Vec<u32> {
    let mut command = Command::new("ps");
    command.args(["-A", "-o", "pid=", "-o", "ppid="]);
    let Some(helper) = peer(stream) else {
        return vec![];
    };
    let Ok(output) = run(command, b"", Duration::from_secs(5)) else {
        return vec![];
    };
    parents(helper, &String::from_utf8_lossy(&output.stdout))
}

fn parents(of: u32, ps: &str) -> Vec<u32> {
    let parent = |pid: u32| {
        ps.lines().find_map(|line| {
            let mut numbers = line.split_whitespace().map(str::parse);
            match (numbers.next()?, numbers.next()?) {
                (Ok(number), Ok(parent)) if number == pid => Some(parent),
                _ => None,
            }
        })
    };
    let mut found = Vec::new();
    let mut last = of;
    while let Some(next) = parent(last).filter(|&next| next > 1 && !found.contains(&next)) {
        found.push(next);
        last = next;
    }
    found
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
        let ps = "    1     0\n   10     1\n   11    10\n   12    11\n   13    12\n  bad line\n";
        assert_eq!(parents(13, ps), [12, 11, 10]);
        assert!(parents(10, ps).is_empty());
        assert!(parents(99, ps).is_empty());
        // Never without end.
        assert_eq!(parents(5, "5 6\n6 5\n"), [6, 5]);
    }

    #[test]
    fn the_process_at_the_other_end_is_known() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        assert_eq!(peer(&ours), Some(std::process::id()));
        // SAFETY: takes nothing and cannot fail.
        let parent = unsafe { libc::getppid() } as u32;
        assert_eq!(processes_behind(&ours).first(), Some(&parent));
    }
}
