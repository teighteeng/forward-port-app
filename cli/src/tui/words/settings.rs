//! What the settings say, and what hides a host.

use super::label;
use crate::proto::state::{Host, Settings};

pub const TITLE: &str = "Settings";

pub const SCAN: &str = "Scan for ports";
pub const RECONNECT: &str = "Reconnect dropped tunnels";
pub const HIDDEN: &str = "Hidden hosts";

pub const NEW_TIME: &str = "Scan for ports, seconds";
pub const TIMES: &str = "From 5 to 3600 seconds.";
pub const WRONG_TIME: &str = "! Type a number of seconds from 5 to 3600.";

/// `room` is for the name of the row too.
pub fn scan_time(settings: &Settings, room: usize) -> String {
    let seconds = settings.scan_every_seconds;
    let long = format!("every {seconds} seconds");
    // The sign, and a blank.
    match 3 + SCAN.len() + long.len() <= room {
        true => long,
        false => format!("every {seconds} s"),
    }
}

pub fn reconnect(settings: &Settings) -> &'static str {
    if settings.auto_reconnect { "yes" } else { "no" }
}

pub const FOR_NEW_ONES: &str = "For new tunnels. A saved tunnel keeps its own setting.";

pub const NONE_HIDDEN: &str = "None. Hide a host with h in the list of hosts.";

pub fn hidden(host: &Host, still_shows: bool) -> String {
    let name = label(&host.name);
    match still_shows {
        true => format!("{name} is hidden as soon as its tunnels have stopped."),
        false => format!(
            "{name} is hidden. To show it again, press , in the list of hosts and pick Hidden \
             hosts."
        ),
    }
}
