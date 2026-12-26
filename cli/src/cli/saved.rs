//! The saved tunnels and the settings.
//!
//! Start at login is only shown: only the menu bar app starts the daemon at login.

use serde::Serialize;

use super::session::{Failure, Session};
use super::{print_json, say, status, tunnels};
use crate::NAME;
use crate::proto::action::Action;
use crate::proto::reply::Error;
use crate::proto::state::{FileProblem, Settings, Tunnel, Warning};

#[derive(Serialize)]
struct Saved<'a> {
    tunnels: Vec<&'a Tunnel>,
    /// Why saved ones can be missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<FileProblem>,
}

pub fn print(session: &Session, json: bool) {
    let state = &session.state;
    let is_newer = (state.warnings.iter())
        .any(|warning| matches!(warning, Warning::SavedTunnelsNeedNewerBuild));
    let newer = is_newer.then_some(FileProblem::NeedsNewerBuild);
    let problem = newer.or(state.saved_file_problem);
    let tunnels = state.tunnels.iter().filter(|tunnel| tunnel.saved);
    let tunnels: Vec<_> = tunnels.collect();
    if json {
        return print_json(&Saved { tunnels, problem });
    }
    if tunnels.is_empty() {
        say("no saved tunnels");
    }
    for tunnel in tunnels {
        let mut line = format!("{}  {}", tunnel.id.0, status::line(session, tunnel));
        if tunnel.start_at_login {
            line += ", starts at login";
        }
        if !tunnel.auto_reconnect {
            line += ", no automatic reconnect";
        }
        say(&line);
    }
    match problem {
        None => {}
        Some(FileProblem::NeedsNewerBuild) => say(&format!(
            "The list is from a newer {NAME} and is left as it is. Use that one to see it."
        )),
        Some(FileProblem::Damaged) => {
            say("The list from before could not be read. A copy of it is kept when you save one.");
        }
    }
}

fn change(session: &mut Session, tunnel: &Tunnel, saved: bool) -> Result<(), Failure> {
    session.act(Action::ChangeTunnel {
        tunnel_id: tunnel.id.clone(),
        saved: Some(saved),
        auto_reconnect: None,
        start_at_login: None,
    })?;
    Ok(())
}

pub fn save(session: &mut Session, which: &str, json: bool) -> Result<(), Failure> {
    let tunnel = tunnels::find(session, which, |tunnel| !tunnel.saved)?;
    change(session, &tunnel, true)?;
    let mut all = session.state.tunnels.iter();
    // Another client can be faster and remove it again.
    let saved = all.find(|it| it.id == tunnel.id).unwrap_or(&tunnel);
    match json {
        true => print_json(saved),
        false => say(&format!("saved  {}", status::line(session, saved))),
    }
    Ok(())
}

pub fn forget(session: &mut Session, which: &str, json: bool) -> Result<(), Failure> {
    let tunnel = tunnels::find(session, which, |tunnel| tunnel.saved)?;
    if !tunnel.saved {
        let text = "this tunnel is not saved, so there is nothing to forget".into();
        return Err(Failure::Known(Error::NotPossible, text));
    }
    change(session, &tunnel, false)?;
    let is_left = session.state.tunnels.iter().any(|it| it.id == tunnel.id);
    let text = match is_left {
        true => "not saved any more, it leaves the list when it is stopped",
        false => "removed",
    };
    tunnels::say_done(json, text);
    Ok(())
}

#[derive(Serialize)]
struct Shown<'a> {
    #[serde(flatten)]
    settings: &'a Settings,
    /// Why they are the defaults.
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<FileProblem>,
}

pub fn settings(
    session: &mut Session,
    scan_every_seconds: Option<u32>,
    auto_reconnect: Option<bool>,
    json: bool,
) -> Result<(), Failure> {
    if scan_every_seconds.is_some() || auto_reconnect.is_some() {
        session.act(Action::ChangeSettings {
            scan_every_seconds,
            auto_reconnect,
        })?;
    }
    let settings = &session.state.settings;
    let problem = session.state.settings_file_problem;
    if json {
        print_json(&Shown { settings, problem });
        return Ok(());
    }
    say(&format!(
        "scan-every      {} seconds",
        settings.scan_every_seconds
    ));
    let reconnect = match settings.auto_reconnect {
        true => "on",
        false => "off",
    };
    say(&format!("auto-reconnect  {reconnect}, for new tunnels"));
    match problem {
        None => {}
        Some(FileProblem::NeedsNewerBuild) => say(&format!(
            "The settings are from a newer {NAME}, so these are the defaults."
        )),
        Some(FileProblem::Damaged) => {
            say("The settings from before could not be read when the daemon started.");
        }
    }
    Ok(())
}
