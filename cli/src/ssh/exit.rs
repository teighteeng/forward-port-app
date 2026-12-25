//! Waits for the end of a process that this one has not started, without looking again and again.
//! Only the number is watched here: whose it is has to be checked after [`Exit::of`], and from then
//! on it cannot become another process unnoticed.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

/// Holds on to one process. On Linux a pidfd, on macOS a kqueue with this process in it.
pub struct Exit(OwnedFd);

/// Calls again when a signal came in between.
fn retry(mut call: impl FnMut() -> i32) -> io::Result<i32> {
    loop {
        let result = call();
        if result >= 0 {
            return Ok(result);
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl Exit {
    /// `None` when there is no such process.
    pub fn of(pid: u32) -> io::Result<Option<Self>> {
        // SAFETY: takes two numbers and touches no memory. The new file is close-on-exec.
        match retry(|| unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) } as i32) {
            // SAFETY: the file is new, so nobody else closes it.
            Ok(file) => Ok(Some(Self(unsafe { OwnedFd::from_raw_fd(file) }))),
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Returns when the process has ended.
    pub fn wait(&self) -> io::Result<()> {
        let mut file = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `file` is one entry, as the call is told.
        retry(|| unsafe { libc::poll(&mut file, 1, -1) }).map(drop)
    }
}

/// From Apple's page kqueue(2) and its technical note TN2050: `NOTE_EXIT` also works for a process
/// that is no child, and one that does not exist comes back as an event with `EV_ERROR`.
#[cfg(target_os = "macos")]
impl Exit {
    /// `None` when there is no such process.
    pub fn of(pid: u32) -> io::Result<Option<Self>> {
        // SAFETY: takes nothing. The file is new, so nobody else closes it.
        let queue = unsafe { OwnedFd::from_raw_fd(retry(|| libc::kqueue())?) };
        // Else every ssh that is started meanwhile could get a copy.
        // SAFETY: only sets a flag of our own file.
        retry(|| unsafe { libc::fcntl(queue.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) })?;
        let watch = libc::kevent {
            ident: pid as libc::uintptr_t,
            filter: libc::EVFILT_PROC,
            // The answer to this comes at once, and no other event in its place.
            flags: libc::EV_ADD | libc::EV_RECEIPT,
            fflags: libc::NOTE_EXIT,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        let mut answer = watch;
        let file = queue.as_raw_fd();
        // SAFETY: one event goes in and at most one is written to `answer`.
        retry(|| unsafe { libc::kevent(file, &watch, 1, &mut answer, 1, std::ptr::null()) })?;
        match answer.data as i32 {
            0 => Ok(Some(Self(queue))),
            libc::ESRCH => Ok(None),
            code => Err(io::Error::from_raw_os_error(code)),
        }
    }

    /// Returns when the process has ended.
    pub fn wait(&self) -> io::Result<()> {
        // SAFETY: an all-zero event is valid, and at most one is written into it.
        let mut event: libc::kevent = unsafe { std::mem::zeroed() };
        let file = self.0.as_raw_fd();
        let none = std::ptr::null();
        // SAFETY: as above. Nothing goes in, and there is no time limit.
        retry(|| unsafe { libc::kevent(file, none, 0, &mut event, 1, none.cast()) }).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::mpsc::channel;
    use std::thread;
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_end_of_a_process_is_noticed_and_not_before() {
        let mut child = Command::new("sleep").arg("60").spawn().unwrap();
        let exit = Exit::of(child.id()).unwrap().expect("it runs");
        let (sender, ended) = channel();
        thread::spawn(move || sender.send(exit.wait().is_ok()));
        assert!(ended.recv_timeout(Duration::from_millis(200)).is_err());
        child.kill().unwrap();
        // Before anybody reaps it.
        assert_eq!(ended.recv_timeout(Duration::from_secs(10)), Ok(true));
        let pid = child.id();
        child.wait().unwrap();
        assert!(Exit::of(pid).unwrap().is_none());
    }
}
