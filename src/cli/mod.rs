//! Commands and their `--json` output.

mod self_check;
mod status;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::NAME;
use crate::paths::Paths;

fn usage() -> String {
    format!(
        "usage: {NAME} [option]
       {NAME} status [--json]

  status         what is connected and open; starts the daemon if none runs
    --json       the whole state as one JSON object

  --self-check   check that this machine is ready
  --version      version and build number
  -h, --help     this help

The terminal screen and the other commands are not built yet.

exit 0 ok, 1 error, 2 wrong usage
"
    )
}

fn wrong_usage(message: &str) -> ExitCode {
    eprint!("{NAME}: {message}\n\n{}", usage());
    ExitCode::from(2)
}

#[derive(PartialEq)]
enum Role {
    SelfCheck,
    Status,
    Daemon,
}

/// `daemon`, `--ssh-config` and `--state-dir` are internal (tests and the daemon start), so
/// the help leaves them out.
pub fn run(args: Vec<OsString>) -> ExitCode {
    let (mut ssh_config, mut state_dir) = (None, None);
    let (mut role, mut json) = (None, false);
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
            Some(name @ ("--self-check" | "status" | "daemon")) => {
                if role.is_some() {
                    return wrong_usage("only one command at a time");
                }
                role = Some(match name {
                    "status" => Role::Status,
                    "daemon" => Role::Daemon,
                    _ => Role::SelfCheck,
                });
            }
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
            _ => return wrong_usage(&format!("unknown argument {}", arg.to_string_lossy())),
        }
    }
    if json && role != Some(Role::Status) {
        return wrong_usage("--json needs a command that has it");
    }
    let paths = match Paths::new(ssh_config, state_dir) {
        Ok(paths) => paths,
        Err(message) => {
            eprintln!("{NAME}: {message}");
            return ExitCode::FAILURE;
        }
    };
    match role {
        Some(Role::SelfCheck) => self_check::run(&paths),
        Some(Role::Status) => status::run(&paths, json),
        Some(Role::Daemon) => crate::daemon::run(&paths),
        None => {
            eprintln!("{NAME}: the terminal screen is not built yet, see `{NAME} --help`");
            ExitCode::FAILURE
        }
    }
}
