//! Commands and their `--json` output.

mod self_check;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::NAME;
use crate::paths::Paths;

fn usage() -> String {
    format!(
        "usage: {NAME} [option]

  --self-check   check that this machine is ready
  --version      version and build number
  -h, --help     this help

The terminal screen and the commands are not built yet.

exit 0 ok, 1 error, 2 wrong usage
"
    )
}

fn wrong_usage(message: &str) -> ExitCode {
    eprint!("{NAME}: {message}\n\n{}", usage());
    ExitCode::from(2)
}

/// `--ssh-config` and `--state-dir` are internal (tests and the daemon start), so the
/// help leaves them out.
pub fn run(args: Vec<OsString>) -> ExitCode {
    let (mut ssh_config, mut state_dir) = (None, None);
    let mut check = false;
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
            Some("--self-check") => check = true,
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
    let paths = match Paths::new(ssh_config, state_dir) {
        Ok(paths) => paths,
        Err(message) => {
            eprintln!("{NAME}: {message}");
            return ExitCode::FAILURE;
        }
    };
    if check {
        return self_check::run(&paths);
    }
    eprintln!("{NAME}: the terminal screen is not built yet, see `{NAME} --help`");
    ExitCode::FAILURE
}
