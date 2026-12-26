//! The settings. What they are is in the state; here is only what the user is changing. Every row
//! sends its own field, so a change of another client is never taken back.

use super::form::{Edit, Number};
use super::words::settings as words;
use crate::proto::state::Settings;
use crate::proto::{Action, HostId};

/// The daemon takes the same.
const SCAN_TIMES: std::ops::RangeInclusive<u32> = 5..=3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    ScanTime,
    Reconnect,
    HiddenHosts,
}

impl Row {
    pub const ALL: [Self; 3] = [Self::ScanTime, Self::Reconnect, Self::HiddenHosts];
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingsForm {
    pub on: Row,
    /// The new time between two scans, while it is typed.
    pub time: Option<Number>,
    /// The time is on its way.
    pub is_sent: bool,
    pub problem: Option<String>,
}

impl SettingsForm {
    pub fn new(on: Row) -> Self {
        Self {
            on,
            time: None,
            is_sent: false,
            problem: None,
        }
    }

    pub fn move_by(&mut self, step: isize) {
        let here = Row::ALL.iter().position(|row| *row == self.on);
        let next = here.unwrap_or(0).saturating_add_signed(step);
        self.on = Row::ALL[next.min(Row::ALL.len() - 1)];
        self.problem = None;
    }

    pub fn change_time(&mut self, settings: &Settings) {
        self.time = Some(Number::suggest(settings.scan_every_seconds));
        self.problem = None;
    }

    pub fn is_typing(&self) -> bool {
        self.time.is_some() && !self.is_sent
    }

    pub fn edit(&mut self, edit: Edit) {
        if let Some(time) = self.time.as_mut().filter(|_| !self.is_sent) {
            time.edit(edit);
            self.problem = None;
        }
    }

    /// The action, when the user has typed a time that is allowed.
    pub fn submit(&mut self) -> Option<Action> {
        let time = self.time.as_ref().filter(|_| !self.is_sent)?;
        if time.suggested {
            self.time = None;
            return None;
        }
        let seconds = time.text.parse().ok();
        let Some(seconds) = seconds.filter(|seconds| SCAN_TIMES.contains(seconds)) else {
            self.problem = Some(words::WRONG_TIME.into());
            return None;
        };
        self.is_sent = true;
        Some(Action::ChangeSettings {
            scan_every_seconds: Some(seconds),
            auto_reconnect: None,
        })
    }

    /// The daemon has answered a change.
    pub fn answered(&mut self, action: &Action, problem: Option<String>) {
        if let Action::ChangeSettings {
            scan_every_seconds: Some(_),
            ..
        } = action
        {
            self.is_sent = false;
            if problem.is_none() {
                self.time = None;
            }
        }
        self.problem = problem.map(|problem| format!("! {problem}"));
    }
}

pub fn show_again(host_id: HostId) -> Action {
    Action::HideHost {
        host_id,
        hidden: false,
    }
}
