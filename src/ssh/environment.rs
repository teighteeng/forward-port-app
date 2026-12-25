//! `PATH` and the key agent for every ssh that is started here: the ones the user's login shell
//! has, whichever client started the daemon. `ssh -G`, the check for `Match exec` and the
//! connections all take them from here, so they always agree.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::proto::state::LoginShellProblem;

/// For the shell to read its profile.
const LIMIT: Duration = Duration::from_secs(10);

/// A profile can print a lot, but not without end.
const MAX_OUTPUT: usize = 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Values {
    pub path: Option<String>,
    pub ssh_auth_sock: Option<String>,
}

struct Known {
    /// The shell is being asked right now.
    looks: bool,
    has_looked: bool,
    /// What it said. None while nobody has asked it, and after it failed.
    shell: Option<Values>,
    /// From the client that connected last, for what the shell does not have.
    client: Option<Values>,
}

static KNOWN: Mutex<Known> = Mutex::new(Known {
    looks: false,
    has_looked: false,
    shell: None,
    client: None,
});
static LOOKED: Condvar = Condvar::new();

fn known() -> MutexGuard<'static, Known> {
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The best values there are, the shell's first. What is missing stays as this process has it.
fn best(all: [Option<Values>; 2]) -> Values {
    let all = || all.iter().flatten();
    let agents: Vec<_> = all().filter_map(|v| v.ssh_auth_sock.as_ref()).collect();
    // Only whether somebody is there. Nothing is asked.
    let answers = |agent: &&&String| UnixStream::connect(agent).is_ok();
    Values {
        path: all().find_map(|values| values.path.clone()),
        ssh_auth_sock: (agents.iter().find(answers).or(agents.first()))
            .map(|agent| agent.to_string()),
    }
}

fn best_known() -> Values {
    let all = {
        let known = known();
        [known.shell.clone(), known.client.clone()]
    };
    best(all)
}

/// Asks the shell in a thread of its own, unless that is going on already. `done` gets what went
/// wrong, and whether the values are others than the last time.
pub fn look_up(done: impl FnOnce(Option<LoginShellProblem>, bool) + Send + 'static) {
    {
        let mut known = known();
        if known.looks {
            return;
        }
        known.looks = true;
    }
    let finish = |result: Result<Values, LoginShellProblem>| {
        let mut known = known();
        let problem = result.as_ref().err().copied();
        let shell = result.ok();
        let changed = known.has_looked && known.shell != shell;
        known.shell = shell;
        (known.looks, known.has_looked) = (false, true);
        drop(known);
        LOOKED.notify_all();
        (problem, changed)
    };
    let work = move || {
        let asked = std::panic::catch_unwind(|| ask(&shell(), LIMIT));
        let (problem, changed) = finish(asked.unwrap_or(Err(LoginShellProblem::Failed)));
        done(problem, changed);
    };
    if thread::Builder::new().spawn(work).is_err() {
        // Asked again with the next connect that fails.
        finish(Err(LoginShellProblem::Failed));
    }
}

/// Waits until the shell has answered. Never longer than [`LIMIT`], and never on the daemon's
/// own thread.
pub fn wait() {
    drop(LOOKED.wait_while(known(), |known| known.looks));
}

/// The values of a client that connects now, or of the first one there is.
pub fn use_client(values: Values, connects: bool) {
    let mut known = known();
    if connects || known.client.is_none() {
        known.client = Some(values);
    }
}

/// Gives a command the values. Waits for the shell first.
pub fn apply(command: &mut Command) {
    wait();
    apply_known(command);
}

/// The same without waiting: for an ssh that only talks to one of our own, which must not be
/// held up by a slow shell.
pub fn apply_known(command: &mut Command) {
    let values = best_known();
    if let Some(path) = values.path {
        command.env("PATH", path);
    }
    if let Some(agent) = values.ssh_auth_sock {
        command.env("SSH_AUTH_SOCK", agent);
    }
}

/// What a variable has for ssh.
pub fn variable(name: &str) -> Option<String> {
    let ours = match name {
        "PATH" => best_known().path,
        "SSH_AUTH_SOCK" => best_known().ssh_auth_sock,
        _ => None,
    };
    ours.or_else(|| std::env::var(name).ok())
}

/// The shell that a new terminal starts.
fn shell() -> PathBuf {
    let from_environment = std::env::var_os("SHELL").map(PathBuf::from);
    let candidates = [from_environment, account().map(|account| account.shell)];
    (candidates.into_iter().flatten())
        .find(|shell| shell.is_absolute() && shell.exists())
        .unwrap_or_else(|| PathBuf::from("/bin/sh"))
}

pub struct Account {
    /// Where ssh looks for `~`, whatever `HOME` says.
    pub home: PathBuf,
    shell: PathBuf,
}

/// The entry of this user in the system's list.
pub fn account() -> Option<Account> {
    use std::ffi::CStr;
    use std::os::unix::ffi::OsStrExt;

    let mut buffer = vec![0; 16 * 1024];
    // SAFETY: an all-zero `passwd` is valid, `getpwuid_r` fills it in with pointers into
    // `buffer`, and both texts are copied before that is dropped.
    unsafe {
        let mut entry: libc::passwd = std::mem::zeroed();
        let mut found = std::ptr::null_mut();
        let result = libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        );
        if result != 0 || found.is_null() || entry.pw_dir.is_null() || entry.pw_shell.is_null() {
            return None;
        }
        let path = |text| PathBuf::from(OsStr::from_bytes(CStr::from_ptr(text).to_bytes()));
        Some(Account {
            home: path(entry.pw_dir),
            shell: path(entry.pw_shell),
        })
    }
}

/// 32 characters that nobody can guess.
pub fn random_text() -> io::Result<String> {
    let mut bytes = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Starts the shell as a terminal does, so that it reads the whole profile.
fn ask(shell: &Path, limit: Duration) -> Result<Values, LoginShellProblem> {
    let failed = |_| LoginShellProblem::Failed;
    let deadline = Instant::now() + limit;
    let mark = random_text().map_err(failed)?;
    // Whatever the profile prints comes before the first mark. `;` works in every shell.
    let script = format!(
        "echo {mark}-1; /usr/bin/printenv PATH; echo {mark}-2; \
         /usr/bin/printenv SSH_AUTH_SOCK; echo {mark}-3"
    );
    let mut command = Command::new(shell);
    match shell.file_name().and_then(OsStr::to_str) {
        // These take `-l` only alone.
        Some("csh" | "tcsh") => command.arg("-ic"),
        _ => command.args(["-l", "-i", "-c"]),
    };
    command
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(home) = std::env::var_os("HOME").filter(|home| Path::new(home).is_dir()) {
        command.current_dir(home);
    }
    // SAFETY: `setsid` may be called between fork and exec. A session of its own: the shell
    // cannot take over a terminal, and it can be ended with what it started.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = command.spawn().map_err(failed)?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let (sender, parts) = channel();
    let reader = thread::Builder::new().spawn(move || {
        let mut part = [0; 4096];
        while let Ok(count @ 1..) = stdout.read(&mut part) {
            if sender.send(part[..count].to_vec()).is_err() {
                return;
            }
        }
    });
    let result = match reader {
        Ok(_) => read_until_mark(&parts, &mark, deadline),
        Err(_) => Err(LoginShellProblem::Failed),
    };
    match result {
        // What the profile left running, an agent for example, stays: only the shell is waited
        // for.
        Ok(_) => {
            let _ = thread::Builder::new().spawn(move || end(child, deadline));
        }
        Err(_) => end(child, Instant::now()),
    }
    result
}

fn read_until_mark(
    parts: &Receiver<Vec<u8>>,
    mark: &str,
    deadline: Instant,
) -> Result<Values, LoginShellProblem> {
    use std::sync::mpsc::RecvTimeoutError::{Disconnected, Timeout};
    let last = format!("{mark}-3\n");
    let mut text = Vec::new();
    while !text.ends_with(last.as_bytes()) {
        let left = deadline.saturating_duration_since(Instant::now());
        match parts.recv_timeout(left) {
            Ok(part) => text.extend(part),
            Err(Timeout) => return Err(LoginShellProblem::TimedOut),
            Err(Disconnected) => break,
        }
        if text.len() > MAX_OUTPUT {
            return Err(LoginShellProblem::Failed);
        }
    }
    between_marks(&String::from_utf8_lossy(&text), mark).ok_or(LoginShellProblem::Failed)
}

fn between_marks(text: &str, mark: &str) -> Option<Values> {
    let (_, rest) = text.split_once(&format!("{mark}-1\n"))?;
    let (path, rest) = rest.split_once(&format!("{mark}-2\n"))?;
    let (agent, _) = rest.split_once(&format!("{mark}-3\n"))?;
    let value = |text: &str| {
        let text = text.trim_end_matches('\n');
        (!text.is_empty()).then(|| text.to_string())
    };
    Some(Values {
        // A shell always has one, so without it something went wrong.
        path: Some(value(path)?),
        ssh_auth_sock: value(agent),
    })
}

/// Waits for the shell until the deadline, then kills it and what it started.
fn end(mut child: Child, deadline: Instant) {
    while Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    // SAFETY: touches no memory. The process is not reaped, so the group is its own.
    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A made-up shell. It gets the script as its last argument, after `-l -i -c`.
    struct Shell(PathBuf);

    impl Shell {
        fn new(name: &str, profile: &str) -> Self {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("target/shell-test.{}.{name}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            let shell = dir.join("shell");
            let text = format!(
                "#!/bin/sh\n[ \"$1 $2 $3\" = '-l -i -c' ] || exit 9\ncd '{}'\n{profile}\neval \"$4\"\n",
                dir.display()
            );
            fs::write(&shell, text).unwrap();
            fs::set_permissions(&shell, fs::Permissions::from_mode(0o700)).unwrap();
            Self(dir)
        }

        fn ask(&self, limit: Duration) -> Result<Values, LoginShellProblem> {
            ask(&self.0.join("shell"), limit)
        }
    }

    impl Drop for Shell {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn the_values_are_read_between_the_noise_of_a_profile() {
        let shell = Shell::new(
            "noise",
            "echo Welcome; printf 'no newline'; echo oops >&2\n\
             PATH='/made up/bin:/usr/bin:/bin'; SSH_AUTH_SOCK=/made/up.sock\n\
             export PATH SSH_AUTH_SOCK\n\
             trap 'echo Bye' EXIT",
        );
        let expected = Values {
            path: Some("/made up/bin:/usr/bin:/bin".into()),
            ssh_auth_sock: Some("/made/up.sock".into()),
        };
        assert_eq!(shell.ask(LONG), Ok(expected));

        let shell = Shell::new("no-agent", "unset SSH_AUTH_SOCK; PATH=/x; export PATH");
        let expected = Values {
            path: Some("/x".into()),
            ssh_auth_sock: None,
        };
        assert_eq!(shell.ask(LONG), Ok(expected));
    }

    /// An agent that a profile starts must live on, and it must not hold up the answer.
    #[test]
    fn what_a_profile_starts_is_left_alone() {
        let shell = Shell::new("agent", "sleep 60 & echo $! >pid");
        let started = Instant::now();
        assert!(shell.ask(LONG).is_ok());
        assert!(started.elapsed() < LONG / 2);
        thread::sleep(Duration::from_millis(100));
        let pid = fs::read_to_string(shell.0.join("pid")).unwrap();
        let pid: i32 = pid.trim().parse().unwrap();
        // SAFETY: touches no memory; the process is the one this test started.
        assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    }

    #[test]
    fn a_shell_that_hangs_is_ended_with_all_it_started() {
        let shell = Shell::new("hangs", "echo $$ >pid; sleep 61 & sleep 60");
        let started = Instant::now();
        let result = shell.ask(Duration::from_millis(500));
        assert_eq!(result, Err(LoginShellProblem::TimedOut));
        assert!(started.elapsed() < Duration::from_secs(10));
        let group = fs::read_to_string(shell.0.join("pid")).unwrap();
        let group: i32 = group.trim().parse().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        // SAFETY: signal 0 only asks whether the group is there.
        while unsafe { libc::kill(-group, 0) } == 0 {
            assert!(Instant::now() < deadline, "something of it still runs");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_shell_that_fails_or_never_stops_talking_is_a_failure() {
        for profile in [
            "exit 3",
            "exec cat /dev/zero",
            "PATH=; export PATH",
            "unset PATH",
        ] {
            let shell = Shell::new("fails", profile);
            let result = shell.ask(LONG);
            assert_eq!(result, Err(LoginShellProblem::Failed), "{profile}");
        }
        let missing = ask(Path::new("/no/such/shell"), LONG);
        assert_eq!(missing, Err(LoginShellProblem::Failed));
    }

    #[test]
    fn an_agent_that_does_not_answer_is_not_used() {
        let dir = Shell::new("sockets", "");
        let dead = dir.0.join("dead").display().to_string();
        // Short, because of the limit for a socket path.
        let alive = format!("/tmp/fwd-rig.{}.agent", std::process::id());
        let _listener = std::os::unix::net::UnixListener::bind(&alive).unwrap();
        let values = |path: &str, agent: &str| {
            Some(Values {
                path: Some(path.into()),
                ssh_auth_sock: Some(agent.into()),
            })
        };
        let chosen = |shell, client| best([shell, client]);
        let result = chosen(values("/shell", &dead), values("/client", &alive));
        assert_eq!(Some(result), values("/shell", &alive));
        let result = chosen(None, values("/client", &dead));
        assert_eq!(Some(result), values("/client", &dead));
        assert_eq!(chosen(None, None), Values::default());
        let _ = fs::remove_file(alive);
    }
}
