//! Commands and their `--json` output.

mod self_check;
mod session;
mod status;
mod tunnels;

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use serde::Serialize;

use crate::NAME;
use crate::paths::Paths;
use crate::proto::Outcome;
use session::{Failure, Session};

fn usage() -> String {
    format!(
        "usage: {NAME} <command> [--json]

  status                             what is connected and open
  scan <host>                        the ports that programs on the server listen on
  forward <host> <port> [<local>]    a port of the server on this machine, under the
                                     same number or the local one; only for programs here
  stop <local port | tunnel id>      close one tunnel
  stop --all                         close all tunnels and connections

  --json         one JSON object: the state, the host, the tunnel, or how it ended
  --self-check   check that this machine is ready
  --version      version and build number
  -h, --help     this help

A host is a name from the SSH config. The commands start the background daemon if none runs,
and connect with a key, never with a question. The terminal screen and `expose` are not built
yet.

exit 0 ok, 1 error, 2 wrong usage
"
    )
}

fn wrong_usage(message: &str) -> ExitCode {
    eprint!("{NAME}: {message}\n\n{}", usage());
    ExitCode::from(2)
}

enum Command {
    SelfCheck,
    Daemon,
    Status,
    Scan {
        host: String,
    },
    Forward {
        host: String,
        server: u16,
        local: u16,
    },
    Stop {
        which: String,
    },
    StopAll,
}

impl Command {
    /// From the words that are not options.
    fn from_words(words: &[String], all: bool) -> Result<Self, String> {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let command = match words[..] {
            ["daemon"] => Self::Daemon,
            ["status"] => Self::Status,
            ["scan", host] => Self::Scan { host: host.into() },
            ["forward", host, server] => Self::Forward {
                host: host.into(),
                server: port(server)?,
                local: port(server)?,
            },
            ["forward", host, server, local] => Self::Forward {
                host: host.into(),
                server: port(server)?,
                local: port(local)?,
            },
            ["stop"] if all => return Ok(Self::StopAll),
            ["stop", which] => Self::Stop {
                which: which.into(),
            },
            ["expose", ..] => return Err("expose is not built yet".into()),
            ["status" | "scan" | "forward" | "stop" | "daemon", ..] => {
                return Err(format!("wrong number of words after {}", words[0]));
            }
            _ => return Err(format!("unknown command {}", words[0])),
        };
        if all {
            return Err("--all belongs to stop, without a port".into());
        }
        Ok(command)
    }
}

fn port(text: &str) -> Result<u16, String> {
    let port = text.parse().ok().filter(|&port| port > 0);
    port.ok_or_else(|| format!("{text} is not a port, which is 1 to 65535"))
}

/// `daemon`, `--ssh-config` and `--state-dir` are internal (tests and the daemon start), so
/// the help leaves them out.
pub fn run(args: Vec<OsString>) -> ExitCode {
    let (mut ssh_config, mut state_dir) = (None, None);
    let (mut self_check, mut json, mut all) = (false, false, false);
    let mut words = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => {
                print!("{}", usage());
                return ExitCode::SUCCESS;
            }
            Some("--version") => {
                println!(
                    "{NAME} {} (build {})",
                    env!("CARGO_PKG_VERSION"),
                    crate::build_number()
                );
                return ExitCode::SUCCESS;
            }
            Some("--json") => json = true,
            Some("--all") => all = true,
            Some("--self-check") => self_check = true,
            Some(flag @ ("--ssh-config" | "--state-dir")) => {
                let Some(value) = args.next() else {
                    return wrong_usage(&format!("{flag} needs a path"));
                };
                let slot = if flag == "--ssh-config" {
                    &mut ssh_config
                } else {
                    &mut state_dir
                };
                *slot = Some(PathBuf::from(value));
            }
            Some(word) if !word.starts_with('-') => words.push(word.to_string()),
            _ => return wrong_usage(&format!("unknown argument {}", arg.to_string_lossy())),
        }
    }
    let command = match (self_check, words.is_empty()) {
        (true, true) if !all => Command::SelfCheck,
        (true, _) => return wrong_usage("--self-check stands alone"),
        (false, true) if json || all => return wrong_usage("a command is missing"),
        (false, true) => {
            eprintln!("{NAME}: the terminal screen is not built yet, see `{NAME} --help`");
            return ExitCode::FAILURE;
        }
        (false, false) => match Command::from_words(&words, all) {
            Ok(command) => command,
            Err(message) => return wrong_usage(&message),
        },
    };
    if json && matches!(command, Command::SelfCheck | Command::Daemon) {
        return wrong_usage("--json needs a command that has it");
    }
    let paths = match Paths::new(ssh_config, state_dir) {
        Ok(paths) => paths,
        Err(message) => return fail(&message),
    };
    match command {
        Command::SelfCheck => self_check::run(&paths),
        Command::Daemon => crate::daemon::run(&paths),
        command => talk(&paths, command, json),
    }
}

/// The commands that the daemon answers.
fn talk(paths: &Paths, command: Command, json: bool) -> ExitCode {
    let mut session = match Session::start(paths) {
        Ok(session) => session,
        Err(message) => return fail(&message),
    };
    let result = match &command {
        Command::Scan { host } => tunnels::scan(&mut session, host, json),
        Command::Forward {
            host,
            server,
            local,
        } => tunnels::forward(&mut session, host, *server, *local, json),
        Command::Stop { which } => tunnels::stop(&mut session, which, json),
        Command::StopAll => tunnels::stop_all(&mut session, json),
        Command::Status | Command::SelfCheck | Command::Daemon => {
            status::print(&session, json);
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Other(message)) => fail(&message),
        Err(Failure::Outcome(error, ssh_text)) => {
            let message = session.explain(&error);
            let said = ssh_text.lines().iter().map(|line| format!("\nssh: {line}"));
            let message = message + &said.collect::<String>();
            if json {
                print_json(&Outcome::Failed { error, ssh_text });
            }
            fail(&message)
        }
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("{NAME}: {message}");
    ExitCode::FAILURE
}

/// A closed pipe, as with `| head`, is no reason to crash.
fn say(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn print_json<T: Serialize>(value: &T) {
    say(&serde_json::to_string(value).expect("a message is always valid JSON"));
}
