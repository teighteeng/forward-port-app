//! `fwd status`: what the daemon has open. Starts the daemon if none runs.

use std::process::ExitCode;

use crate::NAME;
use crate::client;
use crate::paths::Paths;
use crate::proto::state::{Connection, TunnelStatus};
use crate::proto::{ClientKind, DaemonMessage, State};

pub fn run(paths: &Paths, json: bool) -> ExitCode {
    let state = match read_state(paths) {
        Ok(state) => state,
        Err(message) => {
            eprintln!("{NAME}: {message}");
            return ExitCode::FAILURE;
        }
    };
    if json {
        let text = serde_json::to_string(&state).expect("a state is always valid JSON");
        println!("{text}");
    } else {
        println!("{}", summary(&state));
    }
    ExitCode::SUCCESS
}

fn read_state(paths: &Paths) -> Result<State, String> {
    let mut connection = client::connect(paths, ClientKind::Command).map_err(|e| match e {
        client::Error::UpdateNeeded { daemon_is_older } => update_needed(daemon_is_older),
        client::Error::Failed(message) => message,
    })?;
    loop {
        match connection.read() {
            Ok(Some(DaemonMessage::State(state))) => return Ok(state),
            Ok(Some(DaemonMessage::Closing { .. }) | None) => {
                return Err("the daemon ended, try again".into());
            }
            Ok(Some(_)) => {}
            Err(e) => return Err(format!("cannot talk to the daemon: {e}")),
        }
    }
}

fn update_needed(daemon_is_older: bool) -> String {
    let (older, what_to_do) = if !daemon_is_older {
        (
            format!("this {NAME} is older than the running daemon"),
            format!("Use the newer {NAME}."),
        )
    } else if cfg!(target_os = "macos") {
        (
            format!("the running daemon is older than this {NAME}"),
            format!("Run {NAME}-install-app to update the menu bar app."),
        )
    } else {
        (
            format!("the running daemon is older than this {NAME}"),
            format!("Only a build made by bin/{NAME} can replace it."),
        )
    };
    format!("Update needed: {older}. {what_to_do}")
}

fn summary(state: &State) -> String {
    let count = |number: usize, what: &str| match number {
        1 => format!("1 {what}"),
        _ => format!("{number} {what}s"),
    };
    let connected = (state.hosts.iter())
        .filter(|host| matches!(host.connection, Connection::Connected { .. }))
        .count();
    let open = (state.tunnels.iter())
        .filter(|tunnel| tunnel.status == TunnelStatus::Open)
        .count();
    format!(
        "{} connected, {} open",
        count(connected, "host"),
        count(open, "tunnel")
    )
}
