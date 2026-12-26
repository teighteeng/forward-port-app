//! Commands and their `--json` output.

mod saved;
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
use crate::proto::action::OpenTo;
use crate::proto::reply::{Error, is_closed_until_a_crash, own_words};
use crate::proto::{ForeignText, Outcome};
use session::{Failure, Session};

/// The groups of the help: each command with its lines.
const COMMANDS: &[&[(&str, &str)]] = &[
    &[
        (
            "status",
            "  status                             what is connected and open",
        ),
        (
            "scan",
            "  scan <host>                        the ports that programs on the server listen on",
        ),
        (
            "forward",
            "  forward <host> <port> [<local>]    a port of the server on this machine, under the
                                     same number or the local one; only for programs here",
        ),
        (
            "expose",
            "  expose <host> <port> [<server>]    a port of this machine on the server, under the same
                                     number or the server's one; only for programs there",
        ),
        (
            "stop",
            "  stop <local port | tunnel id>      close one tunnel
  stop --all                         close all tunnels and connections",
        ),
    ],
    &[
        (
            "saved",
            "  saved                              the saved tunnels, which stay in the list when closed",
        ),
        (
            "save",
            "  save <local port | tunnel id>      save a tunnel",
        ),
        (
            "start",
            "  start <local port | tunnel id>     open one that is not open",
        ),
        (
            "forget",
            "  forget <local port | tunnel id>    do not save it any more; an open one stays open",
        ),
    ],
    &[(
        "settings",
        "  settings                           the settings
  settings scan-every <seconds>      how often the ports are read, 5 to 3600
  settings auto-reconnect <on|off>   whether new tunnels open again after a lost connection",
    )],
];

/// Of everything, or of one command.
fn usage(command: Option<&str>) -> String {
    let group = |group: &&[(&str, &'static str)]| {
        let named = group.iter();
        let named = named.filter(|(name, _)| command.is_none_or(|command| command == *name));
        named.map(|(_, lines)| *lines).collect::<Vec<_>>()
    };
    let groups = COMMANDS.iter().map(group);
    let groups = groups.filter(|lines| !lines.is_empty());
    let commands = groups.map(|lines| lines.join("\n")).collect::<Vec<_>>();
    let mut text = match command {
        None => format!("usage: {NAME}                     open the terminal screen\n       "),
        Some(_) => "usage: ".into(),
    };
    text += &format!(
        "{NAME} {} [--json]\n\n{}\n\n",
        command.unwrap_or("<command>"),
        commands.join("\n\n")
    );
    if matches!(command, None | Some("expose" | "start")) {
        text += "  --anyone --yes with expose: open it to anyone who can reach the server, also when nobody
                 can tell who that is. Only for the program that has the port now, which is
                 named first. With start: the same, for a tunnel that was closed because of
                 that, or because another program has its port
";
    }
    text += "  --json         one JSON object: the state, the host, the tunnel, the list or settings, or
                 how it ended. When it fails, the words go to stderr
";
    if command.is_none() {
        text += "  --self-check   check that this machine is ready
  --version      version and build number
  -h, --help     this help, or the one of a command

A host is a name from the SSH config. The commands start the background daemon if none runs,
and connect with a key, never with a question.
";
    }
    text + "\nexit 0 ok, 1 error, 2 wrong usage\n"
}

/// The first word, when it is a command that the help knows.
fn known(words: &[String]) -> Option<&str> {
    let first = words.first()?;
    let mut all = COMMANDS.iter().copied().flatten();
    all.any(|(name, _)| name == first).then_some(first)
}

/// `eprintln` panics when nobody reads it any more.
fn complain(text: &str) {
    let _ = write!(std::io::stderr(), "{NAME}: {text}");
}

fn wrong_usage(message: &str) -> ExitCode {
    wrong_usage_of(&[], message)
}

fn wrong_usage_of(words: &[String], message: &str) -> ExitCode {
    complain(&format!("{message}\n\n{}", usage(known(words))));
    ExitCode::from(2)
}

enum Command {
    Screen,
    SelfCheck,
    Daemon,
    /// Only the daemon starts it.
    Worker,
    Status,
    Scan {
        host: String,
    },
    Forward {
        host: String,
        server: u16,
        local: u16,
    },
    Expose {
        host: String,
        local: u16,
        server: u16,
        open_to: OpenTo,
    },
    Stop {
        which: String,
    },
    StopAll,
    Saved,
    Save {
        which: String,
    },
    Forget {
        which: String,
    },
    Start {
        which: String,
        open_to: OpenTo,
    },
    /// What is missing stays as it is.
    Settings {
        scan_every: Option<u32>,
        auto_reconnect: Option<bool>,
    },
}

/// The options that belong to one command.
#[derive(Default, PartialEq)]
struct Flags {
    all: bool,
    anyone: bool,
    yes: bool,
}

impl Command {
    /// From the words that are not options.
    fn from_words(words: &[String], flags: &Flags) -> Result<Self, String> {
        let open_to = match (flags.anyone, flags.yes) {
            (true, true) => OpenTo::Anyone,
            (false, false) => OpenTo::ServerOnly,
            (true, false) => {
                return Err(
                    "--anyone opens the port to anyone who can reach the server: \
                            add --yes if you want that"
                        .into(),
                );
            }
            (false, true) => return Err("--yes belongs to --anyone".into()),
        };
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let command = match words[..] {
            ["daemon"] => Self::Daemon,
            ["worker"] => Self::Worker,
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
            ["expose", host, local] => Self::Expose {
                host: host.into(),
                local: port(local)?,
                server: port(local)?,
                open_to,
            },
            ["expose", host, local, server] => Self::Expose {
                host: host.into(),
                local: port(local)?,
                server: port(server)?,
                open_to,
            },
            ["stop"] if flags.all && !flags.anyone => return Ok(Self::StopAll),
            ["stop", which] => Self::Stop {
                which: which.into(),
            },
            ["saved"] => Self::Saved,
            ["save", which] => Self::Save {
                which: which.into(),
            },
            ["forget", which] => Self::Forget {
                which: which.into(),
            },
            ["start", which] => Self::Start {
                which: which.into(),
                open_to,
            },
            ["settings"] => Self::Settings {
                scan_every: None,
                auto_reconnect: None,
            },
            ["settings", "scan-every", seconds] => Self::Settings {
                scan_every: Some(
                    (seconds.parse())
                        .map_err(|_| format!("{seconds} is not a number of seconds"))?,
                ),
                auto_reconnect: None,
            },
            ["settings", "auto-reconnect", value @ ("on" | "off")] => Self::Settings {
                scan_every: None,
                auto_reconnect: Some(value == "on"),
            },
            ["settings", ..] => {
                return Err(
                    "settings takes scan-every <seconds> or auto-reconnect <on|off>".into(),
                );
            }
            [
                "status" | "scan" | "forward" | "expose" | "stop" | "saved" | "save" | "forget"
                | "start" | "daemon" | "worker",
                ..,
            ] => {
                return Err(format!("wrong number of words after {}", words[0]));
            }
            _ => return Err(format!("unknown command {}", words[0])),
        };
        if flags.all {
            return Err("--all belongs to stop, without a port".into());
        }
        if flags.anyone && !matches!(command, Self::Expose { .. } | Self::Start { .. }) {
            return Err("--anyone belongs to expose or start".into());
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
    let (mut self_check, mut json) = (false, false);
    let mut flags = Flags::default();
    let mut words = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => {
                say(usage(known(&words)).trim_end());
                return ExitCode::SUCCESS;
            }
            Some("--version") => {
                let version = env!("CARGO_PKG_VERSION");
                say(&format!(
                    "{NAME} {version} (build {})",
                    crate::build_number()
                ));
                return ExitCode::SUCCESS;
            }
            Some("--json") => json = true,
            Some("--all") => flags.all = true,
            Some("--anyone") => flags.anyone = true,
            Some("--yes") => flags.yes = true,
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
    let has_flags = flags != Flags::default();
    let command = match (self_check, words.is_empty()) {
        (true, true) if !has_flags => Command::SelfCheck,
        (true, _) => return wrong_usage("--self-check stands alone"),
        (false, true) if json || has_flags => return wrong_usage("a command is missing"),
        (false, true) => Command::Screen,
        (false, false) => match Command::from_words(&words, &flags) {
            Ok(command) => command,
            Err(message) => return wrong_usage_of(&words, &message),
        },
    };
    if json
        && matches!(
            command,
            Command::SelfCheck | Command::Daemon | Command::Worker
        )
    {
        return wrong_usage("--json needs a command that has it");
    }
    let paths = match Paths::new(ssh_config, state_dir) {
        Ok(paths) => paths,
        Err(message) => return fail(&message),
    };
    match command {
        Command::Screen => crate::tui::run(&paths),
        Command::SelfCheck => self_check::run(&paths),
        Command::Daemon => crate::daemon::parent::run(&paths),
        Command::Worker => crate::daemon::run(&paths),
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
        Command::Expose {
            host,
            local,
            server,
            open_to,
        } => tunnels::expose(&mut session, host, *local, *server, *open_to, json),
        Command::Stop { which } => tunnels::stop(&mut session, which, json),
        Command::StopAll => tunnels::stop_all(&mut session, json),
        Command::Saved => {
            saved::print(&session, json);
            Ok(())
        }
        Command::Save { which } => saved::save(&mut session, which, json),
        Command::Forget { which } => saved::forget(&mut session, which, json),
        Command::Start { which, open_to } => tunnels::start(&mut session, which, *open_to, json),
        Command::Settings {
            scan_every,
            auto_reconnect,
        } => saved::settings(&mut session, *scan_every, *auto_reconnect, json),
        Command::Status
        | Command::Screen
        | Command::SelfCheck
        | Command::Daemon
        | Command::Worker => {
            status::print(&session, json);
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Other(message)) => fail(&message),
        Err(Failure::Known(error, message)) => {
            if json {
                print_json(&Outcome::Failed {
                    error,
                    ssh_text: ForeignText::default(),
                });
            }
            fail(&message)
        }
        Err(Failure::Outcome(error, ssh_text)) => {
            let own_words = match &error {
                Error::Refused { reason, .. } => own_words(reason, &ssh_text),
                _ => None,
            };
            let said = ssh_text.lines().iter().map(|line| format!("\nssh: {line}"));
            let message = match own_words {
                Some(text) => format!("{text} Try again."),
                None if is_closed_until_a_crash(&error, &ssh_text) => {
                    let text = ssh_text.lines().join(" ");
                    format!("{text} Check that the disk has room and that the folder is writable.")
                }
                None => session.explain(&error) + &said.collect::<String>(),
            };
            if json {
                print_json(&Outcome::Failed { error, ssh_text });
            }
            fail(&message)
        }
    }
}

fn fail(message: &str) -> ExitCode {
    complain(&format!("{message}\n"));
    ExitCode::FAILURE
}

/// A closed pipe, as with `| head`, is no reason to crash.
fn say(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn print_json<T: Serialize>(value: &T) {
    say(&serde_json::to_string(value).expect("a message is always valid JSON"));
}
