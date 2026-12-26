//! Whether the user can have read a question before they say yes to it. The same rule for a new
//! host key and for every port that opens to anyone.

use std::time::{Duration, Instant};

use super::view::DialogBox;

/// A yes sooner than this was meant for something else.
const TIME_TO_READ: Duration = Duration::from_secs(1);

/// How much of a dialog was on the screen, from its first line on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    /// So many lines, without a gap.
    pub lines: usize,
    /// They are for this width.
    width: usize,
    /// Since when all of it was.
    all: Option<Instant>,
}

impl Seen {
    pub fn drawn(&mut self, dialog: &DialogBox, now: Instant) {
        if self.width != dialog.width {
            *self = Self {
                width: dialog.width,
                ..Self::default()
            };
        }
        if dialog.above <= self.lines {
            self.lines = self.lines.max(dialog.above + dialog.lines.len());
        }
        if dialog.below == 0 && dialog.above <= self.lines {
            self.all.get_or_insert(now);
        }
    }

    pub fn is_all(&self) -> bool {
        self.all.is_some()
    }

    /// Whether a yes counts now. One that is too early was meant for something else, and so are the
    /// ones that follow it without a pause.
    pub fn says_yes(&mut self, now: Instant) -> bool {
        let is_read = self.is_read(now);
        if !is_read && self.is_all() {
            self.all = Some(now);
        }
        is_read
    }

    /// All of it was there, and long enough.
    pub fn is_read(&self, now: Instant) -> bool {
        (self.all).is_some_and(|all| now.duration_since(all) >= TIME_TO_READ)
    }
}
