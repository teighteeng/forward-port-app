//! Runs one short command with a time limit and an output limit.

use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

/// For each of stdout and stderr. More than a full port list of a very busy server.
pub const MAX_OUTPUT: usize = 4 * 1024 * 1024;

#[derive(Debug)]
pub struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Debug)]
pub enum RunError {
    CannotRun(io::Error),
    TimedOut,
    TooMuchOutput,
}

/// `input` has to fit in a pipe (16 KB on macOS), because nothing waits for it to be read.
/// The command is dead when this returns, and after an error also what it started.
pub fn run(mut command: Command, input: &[u8], limit: Duration) -> Result<Output, RunError> {
    let deadline = Instant::now() + limit;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(RunError::CannotRun)?;
    let result = collect(&mut child, input, deadline);
    if result.is_err() {
        // SAFETY: touches no memory. The process is not reaped, so the group is its own.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
        let _ = child.wait();
    }
    result
}

fn collect(child: &mut Child, input: &[u8], deadline: Instant) -> Result<Output, RunError> {
    if let Some(mut stdin) = child.stdin.take() {
        // A command that ends without reading it is not an error here.
        let _ = stdin.write_all(input);
    }
    let (sender, receiver) = channel();
    let stdout: Box<dyn Read + Send> = Box::new(child.stdout.take().expect("stdout is piped"));
    let stderr: Box<dyn Read + Send> = Box::new(child.stderr.take().expect("stderr is piped"));
    for (place, pipe) in [stdout, stderr].into_iter().enumerate() {
        let sender = sender.clone();
        let read = move || {
            let mut bytes = Vec::new();
            let result = pipe.take(MAX_OUTPUT as u64 + 1).read_to_end(&mut bytes);
            let _ = sender.send((place, result.map(|_| bytes)));
        };
        thread::Builder::new()
            .spawn(read)
            .map_err(RunError::CannotRun)?;
    }
    drop(sender);
    let mut texts = [Vec::new(), Vec::new()];
    for _ in 0..2 {
        let left = deadline.saturating_duration_since(Instant::now());
        let (place, bytes) = receiver.recv_timeout(left).map_err(|e| match e {
            RecvTimeoutError::Timeout => RunError::TimedOut,
            RecvTimeoutError::Disconnected => RunError::CannotRun(io::ErrorKind::Other.into()),
        })?;
        texts[place] = bytes.map_err(RunError::CannotRun)?;
        if texts[place].len() > MAX_OUTPUT {
            return Err(RunError::TooMuchOutput);
        }
    }
    // Both pipes are closed, so it is about to end.
    let status = loop {
        if let Some(status) = child.try_wait().map_err(RunError::CannotRun)? {
            break status;
        }
        if Instant::now() > deadline {
            return Err(RunError::TimedOut);
        }
        thread::sleep(Duration::from_millis(2));
    };
    let [stdout, stderr] = texts;
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str, input: &[u8], limit: Duration) -> Result<Output, RunError> {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        run(command, input, limit)
    }

    #[test]
    fn collects_both_outputs_and_the_status() {
        let limit = Duration::from_secs(10);
        let output = sh("cat; echo problem >&2; exit 3", b"text", limit).unwrap();
        assert_eq!(output.stdout, b"text");
        assert_eq!(output.stderr, b"problem\n");
        assert_eq!(output.status.code(), Some(3));
        // It does not read its input.
        assert!(sh("exit 0", &[b'a'; 10_000], limit).is_ok());
    }

    #[test]
    fn a_command_that_hangs_or_never_stops_talking_is_ended() {
        let started = Instant::now();
        let limit = Duration::from_millis(300);
        // The second one closes its output and stays.
        for script in ["exec sleep 60", "exec sleep 60 >&- 2>&-"] {
            assert!(matches!(sh(script, b"", limit), Err(RunError::TimedOut)));
        }
        let endless = sh("exec cat /dev/zero", b"", Duration::from_secs(30));
        assert!(matches!(endless, Err(RunError::TooMuchOutput)));
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_missing_command_is_an_error() {
        let result = run(Command::new("/no/such"), b"", Duration::from_secs(1));
        assert!(matches!(result, Err(RunError::CannotRun(_))));
    }
}
