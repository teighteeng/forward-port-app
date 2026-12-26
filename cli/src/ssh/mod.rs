//! ssh command lines, config reader, login prompts.

pub mod added;
pub mod changed;
pub mod environment;
pub mod exit;
pub mod hosts;
pub mod master;
pub mod processes;
pub mod question;
pub mod reach;
pub mod run;
pub mod settings;
pub mod way;

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::paths::{Paths, replace_file};
use added::{AddedHost, HostsFile};

/// Whether ssh may ask the user something.
#[derive(Clone, Copy, PartialEq)]
enum Asks {
    /// It fails instead.
    Never,
    /// The same for a login, see [`unasked_command`].
    Nobody,
    /// It starts our helper, see [`login_command`].
    Us,
}

/// The one place an `ssh` command that reads the user's config starts, so the config setting
/// cannot be forgotten. It never asks: see [`own_config`]. `ssh -G` goes this way too, so it
/// prints what a real connection gets.
pub fn command(paths: &Paths) -> io::Result<Command> {
    let file = write_own_config(paths, paths.own_ssh_config(), Asks::Never)?;
    Ok(command_with(&file))
}

/// What one login needs to ask its questions.
pub struct Askpass {
    /// This program: ssh starts it for every question (see [`crate::askpass`]).
    pub program: PathBuf,
    pub socket: PathBuf,
    /// Made for this login, and good for all its questions.
    pub token: String,
}

/// The same for a login that a user started and that may ask. It has a file of its own, because
/// both kinds run at the same time.
fn login_command(paths: &Paths, askpass: &Askpass) -> io::Result<Command> {
    let file = write_own_config(paths, paths.login_ssh_config(), Asks::Us)?;
    let mut command = command_with(&file);
    command
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("SSH_ASKPASS", &askpass.program)
        .env(crate::askpass::SOCKET, &askpass.socket)
        .env(crate::askpass::TOKEN, &askpass.token);
    Ok(command)
}

/// For a jump host to show its key, in seconds, when the user has set nothing. Only for a login
/// that nobody is asked about.
const JUMP_HOST_LIMIT: u32 = 15;

/// The same for a login without questions. Something on this machine can still wait for a person,
/// as the window of a key agent does. To tell that from a server that does not answer, the ssh of
/// each jump host has a time limit and says when it is through, see [`master::Failure::WaitsHere`].
fn unasked_command(paths: &Paths) -> io::Result<Command> {
    let file = write_own_config(paths, paths.unasked_ssh_config(), Asks::Nobody)?;
    Ok(command_with(&file))
}

fn write_own_config(paths: &Paths, file: PathBuf, asks: Asks) -> io::Result<PathBuf> {
    /// So that a file never goes back to hosts that were read before a change.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    // The daemon says when it cannot read the file.
    let added = HostsFile::read(paths).unwrap_or_default().added;
    let text = own_config(paths, &added, asks);
    if !fs::read(&file).is_ok_and(|there| there == text) {
        replace_file(&file, &text)?;
    }
    Ok(file)
}

fn command_with(config: &Path) -> Command {
    let mut command = Command::new("ssh");
    command.arg("-F").arg(config);
    environment::apply(&mut command);
    // Our config does not reach an ssh in a `ProxyCommand` that the user wrote. Without this,
    // that one could open a password window by itself. The empty name is for the notice to touch
    // a security key, which does not care about the first one.
    command.env("SSH_ASKPASS_REQUIRE", "never");
    command.env("SSH_ASKPASS", "");
    command.env_remove("SSH_ASKPASS_PROMPT");
    command
}

/// Our own config with one more host, to see what ssh makes of it before it is added. The file
/// goes when this is dropped.
pub struct Trial(PathBuf);

impl Trial {
    pub fn new(paths: &Paths, host: &AddedHost) -> io::Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let mut added = HostsFile::read(paths).unwrap_or_default().added;
        added.push(host.clone());
        let file = paths.state_dir.join(format!("ssh_config_trial_{number}"));
        replace_file(&file, &own_config(paths, &added, Asks::Never))?;
        Ok(Self(file))
    }

    pub fn command(&self) -> Command {
        command_with(&self.0)
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Our settings, the hosts added by hand, then the user's config. ssh takes the first value it
/// finds, so the user's config cannot undo ours, and a `Host *` there only fills in what an added
/// host leaves open.
///
/// This is a file and not only options because of `ProxyJump`: the ssh it starts for the jump
/// host gets the same `-F`, but no `-o`. Without `BatchMode` it sends empty passwords, and
/// servers block an address for that. An ssh in a `ProxyCommand` that the user wrote gets
/// neither.
///
/// For a login that asks, all of its ssh have to wait for the user: the time for a connection is
/// up to the daemon then, which stops the clock while a question is open (0 is no limit; for ssh,
/// "none" is as if the line were not there). A picture of the host key has no place in a question.
fn own_config(paths: &Paths, added: &[AddedHost], asks: Asks) -> Vec<u8> {
    let mut text = match asks {
        Asks::Never => b"BatchMode yes\n".to_vec(),
        Asks::Nobody => b"BatchMode yes\nLogLevel VERBOSE\n".to_vec(),
        Asks::Us => b"BatchMode no\nConnectTimeout 0\nVisualHostKey no\n".to_vec(),
    };
    for host in added {
        text.extend(host.block().bytes());
    }
    // Ends the last block: what follows is for every host again.
    text.extend(b"Host *\n");
    match &paths.ssh_config {
        Some(config) => {
            text.extend(b"Include ");
            text.extend(include_argument(config));
            text.push(b'\n');
        }
        // What ssh reads without `-F`. A relative `Include` in the user's file still starts at
        // `~/.ssh` (tested); one in the system's file does so too, instead of at `/etc/ssh`.
        None => text.extend(b"Include ~/.ssh/config\nInclude /etc/ssh/ssh_config\n"),
    }
    if asks == Asks::Nobody {
        text.extend(format!("ConnectTimeout {JUMP_HOST_LIMIT}\n").bytes());
    }
    text
}

/// In quotes, and without the special meaning of `*`, `?`, `[` and `%`.
fn include_argument(path: &Path) -> Vec<u8> {
    let mut quoted = vec![b'"'];
    for &byte in path.as_os_str().as_bytes() {
        match byte {
            b'"' => quoted.push(b'\\'),
            b'*' | b'?' | b'[' => quoted.extend(b"\\\\"),
            b'%' => quoted.push(b'%'),
            _ => {}
        }
        quoted.push(byte);
    }
    quoted.push(b'"');
    quoted
}

/// Talks to a running master through its socket, for scans and `-O`. If the master is gone it
/// fails at once instead of making a connection of its own, and it never reads `~/.ssh`.
pub fn control(socket: &Path) -> Command {
    let mut command = Command::new("ssh");
    environment::apply_known(&mut command);
    command.args(["-F", "/dev/null", "-S"]);
    command.arg(socket_argument(socket));
    for option in [
        "ProxyCommand=false",
        "BatchMode=yes",
        "IdentityFile=none",
        "IdentityAgent=none",
        "UserKnownHostsFile=/dev/null",
        "GlobalKnownHostsFile=/dev/null",
    ] {
        command.args(["-o", option]);
    }
    command
}

/// ssh needs a host name even where it does not use it.
pub const ANY_HOST: [&str; 2] = ["--", "master"];

/// ssh replaces `%` and a letter in this path.
fn socket_argument(socket: &Path) -> OsString {
    let mut escaped = Vec::new();
    for &byte in socket.as_os_str().as_bytes() {
        escaped.push(byte);
        if byte == b'%' {
            escaped.push(byte);
        }
    }
    OsString::from_vec(escaped)
}
