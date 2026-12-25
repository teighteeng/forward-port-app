//! The helper that ssh starts for every question of a login. It hands the question to the daemon,
//! prints the answer for ssh, and keeps nothing.
//!
//! When it says nothing, ssh sends an empty password and asks again. So a daemon that cancels a
//! login kills ssh and this helper with it. Should the daemon be gone, or not know the login, the
//! helper ends its ssh itself.

use std::env;
use std::ffi::OsString;
use std::io::{self, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;

use crate::proto::Secret;
use crate::proto::askpass::{AskpassReply, AskpassRequest};
use crate::proto::frame::{LineReader, to_line};

/// The variables that tell the helper its role. ssh passes them on to it and to the ssh of a jump
/// host. The names begin with nothing that a `SendEnv` usually has, so no server gets them.
pub const TOKEN: &str = "FORWARD_PORT_LOGIN_TOKEN";
pub const SOCKET: &str = "FORWARD_PORT_LOGIN_SOCKET";

/// `None` when ssh has not started this program with a question.
pub fn run(args: &[OsString]) -> Option<ExitCode> {
    let token = env::var(TOKEN).ok()?;
    let socket = env::var_os(SOCKET)?;
    let [text] = args else { return None };
    let started_by = parent();
    let kind = env::var("SSH_ASKPASS_PROMPT").unwrap_or_default();
    let is_password = !matches!(kind.as_str(), "none" | "confirm");
    let request = AskpassRequest::Askpass {
        token: Secret::new(token),
        text: text.to_string_lossy().into_owned(),
        kind,
    };
    Some(match ask(Path::new(&socket), &request) {
        Ok(AskpassReply::AskpassAnswer { answer }) => {
            let mut stdout = io::stdout();
            let written = (stdout.write_all(answer.reveal().as_bytes()))
                .and_then(|()| stdout.write_all(b"\n"))
                .and_then(|()| stdout.flush());
            match written {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            }
        }
        Ok(AskpassReply::AskpassCancel) => ExitCode::FAILURE,
        // Without a daemon, or with another one than the one that started the login. For the other two kinds ssh sends nothing when it hears nothing.
        Err(()) => {
            if is_password {
                end_ssh(started_by);
            }
            ExitCode::FAILURE
        }
    })
}

fn ask(socket: &Path, request: &AskpassRequest) -> Result<AskpassReply, ()> {
    let mut stream = UnixStream::connect(socket).map_err(drop)?;
    stream
        .write_all(&to_line(request).map_err(drop)?)
        .map_err(drop)?;
    // As long as the user needs. The daemon has the time limit.
    match LineReader::new(BufReader::new(stream)).read() {
        Ok(Some(reply)) => Ok(reply),
        _ => Err(()),
    }
}

fn parent() -> i32 {
    // SAFETY: takes nothing and cannot fail.
    unsafe { libc::getppid() }
}

/// The one that asks. The ssh before it only sees a closed connection then.
fn end_ssh(started_by: i32) {
    // SAFETY: none of these touches memory. The daemon starts every ssh in a group of its own, so
    // a parent in our group is that ssh, or one it started. Once it is gone, the parent is
    // another process, which has another group.
    unsafe {
        if started_by > 1 && parent() == started_by && libc::getpgid(started_by) == libc::getpgrp()
        {
            libc::kill(started_by, libc::SIGKILL);
        }
    }
}
