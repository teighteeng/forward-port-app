//! ssh command lines, config reader, login prompts.

pub mod hosts;
pub mod master;
pub mod run;

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::paths::Paths;

/// The one place an `ssh` command that reads the user's config starts, so the config setting
/// cannot be forgotten. It never asks: see [`own_config`].
///
/// For `ssh -G` (plan, task 6) use this too: it prints what a real connection gets. For a login
/// with prompts (task 7) it needs a second file without `BatchMode`, under another name, because
/// both kinds run at the same time.
pub fn command(paths: &Paths) -> io::Result<Command> {
    write_own_config(paths)?;
    let mut command = Command::new("ssh");
    command.arg("-F").arg(paths.own_ssh_config());
    // Our config does not reach an ssh in a `ProxyCommand` that the user wrote. Without this,
    // that one could open a password window by itself.
    command.env("SSH_ASKPASS_REQUIRE", "never");
    Ok(command)
}

/// Our settings, then the user's. ssh takes the first value it finds, so the user's config
/// cannot undo ours.
///
/// This is a file and not only options because of `ProxyJump`: the ssh it starts for the jump
/// host gets the same `-F`, but no `-o`. Without `BatchMode` it sends empty passwords, and
/// servers block an address for that. An ssh in a `ProxyCommand` that the user wrote gets
/// neither.
fn own_config(paths: &Paths) -> Vec<u8> {
    let mut text = b"BatchMode yes\n".to_vec();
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

/// Replaced as a whole, because another ssh can be reading it.
fn write_own_config(paths: &Paths) -> io::Result<()> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let (file, text) = (paths.own_ssh_config(), own_config(paths));
    if fs::read(&file).is_ok_and(|there| there == text) {
        return Ok(());
    }
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let new = file.with_extension(format!("{}.{number}", std::process::id()));
    let written = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)
        .and_then(|mut new| io::Write::write_all(&mut new, &text))
        .and_then(|()| fs::rename(&new, &file));
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}

/// Talks to a running master through its socket, for scans and `-O`. If the master is gone it
/// fails at once instead of making a connection of its own, and it never reads `~/.ssh`.
pub fn control(socket: &Path) -> Command {
    let mut command = Command::new("ssh");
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
