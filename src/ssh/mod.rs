//! ssh command lines, config reader, login prompts.

pub mod hosts;
pub mod master;
pub mod run;

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::process::Command;

use crate::paths::Paths;

/// The one place an `ssh` command that reads the user's config starts, so the config setting
/// cannot be forgotten.
pub fn command(paths: &Paths) -> Command {
    let mut command = Command::new("ssh");
    if let Some(config) = &paths.ssh_config {
        command.arg("-F").arg(config);
    }
    // The ssh that a `ProxyJump` starts does not get our `BatchMode`: without this it opens a
    // password window by itself (tested).
    command.env("SSH_ASKPASS_REQUIRE", "never");
    command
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
