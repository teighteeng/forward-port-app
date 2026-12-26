//! One question of a login, with what the user has typed so far.
//!
//! The typed text is only here, in a [`Secret`]. It leaves in the [`Answer`], or it is
//! overwritten: when the question changes or closes, when the program is stopped, and when the
//! question is not on the screen any more. The view never sees it, not even how long it is.

use std::time::{Duration, Instant};

use super::app::Command;
use super::words::ask;
use crate::proto::prompt::Question;
use crate::proto::{Answer, Prompt, Secret};

/// Keys this soon after a question has come up were meant for what was there before, and so are
/// the ones that follow them without a pause of this length.
const PAUSE: Duration = Duration::from_millis(500);

/// The same for an answer of one key.
const TOO_SOON: Duration = Duration::from_secs(1);

/// In bytes. ssh reads 1023 of an answer and leaves the rest out without a word.
const LONGEST: usize = 1000;

#[derive(Debug, PartialEq)]
pub struct LoginForm {
    pub prompt: Prompt,
    typed: Secret,
    /// Since when it is on the screen.
    shown: Option<Instant>,
    /// The last key that did not count. Missing as soon as one has.
    early: Option<Instant>,
    pub problem: Option<&'static str>,
    /// The answer is on its way. The dialog stays, so that no key gets to what is behind it.
    pub is_sent: bool,
}

impl LoginForm {
    pub fn new(prompt: Prompt) -> Self {
        Self {
            prompt,
            typed: Secret::default(),
            shown: None,
            early: None,
            problem: None,
            is_sent: false,
        }
    }

    pub fn is_new_host_key(&self) -> bool {
        matches!(self.prompt.question, Question::NewHostKey { .. })
    }

    /// It is on the screen now.
    pub fn is_drawn(&mut self, now: Instant) {
        if self.shown.is_none() {
            self.shown = Some(now);
            self.early = Some(now);
        }
    }

    /// The user cannot see the question for a while.
    pub fn is_hidden(&mut self) {
        self.shown = None;
        if !self.typed.is_empty() {
            self.typed = Secret::default();
            self.problem = Some(ask::FORGOTTEN);
        }
    }

    /// Whether the user can have meant this question.
    fn counts(&mut self, now: Instant) -> bool {
        if self.shown.is_none() {
            return false;
        }
        if let Some(early) = &mut self.early {
            if now.duration_since(*early) < PAUSE {
                *early = now;
                self.problem = Some(ask::TOO_EARLY);
                return false;
            }
            self.early = None;
        }
        true
    }

    /// The answer, if this was the key for it.
    pub fn perform(&mut self, command: Command, now: Instant) -> Option<Answer> {
        if self.is_sent || !self.counts(now) {
            return None;
        }
        self.problem = None;
        let is_text = !self.is_new_host_key();
        let is_too_soon = self
            .shown
            .is_none_or(|shown| now.duration_since(shown) < TOO_SOON);
        match command {
            Command::Type(letter) if is_text => {
                match self.typed.reveal().len() + letter.0.len_utf8() > LONGEST {
                    true => self.problem = Some(ask::TOO_LONG),
                    false => self.typed.push(letter.0),
                }
            }
            Command::Erase => self.typed.pop(),
            Command::Submit if is_text => return self.submit(is_too_soon),
            Command::Trust if !is_text => match is_too_soon {
                true => self.problem = Some(ask::TOO_EARLY),
                false => {
                    self.is_sent = true;
                    return Some(Answer::TrustHostKey);
                }
            },
            Command::Cancel => return Some(Answer::Cancel),
            _ => {}
        }
        None
    }

    /// All of it or nothing: nobody sees what is missing. It never sends the answer.
    pub fn paste(&mut self, text: &Secret, now: Instant) {
        if self.is_sent || self.is_new_host_key() || !self.counts(now) {
            return;
        }
        self.problem = None;
        match super::app::one_line(text.reveal()) {
            None => self.problem = Some(ask::SEVERAL_LINES),
            Some(line) if self.typed.reveal().len() + line.len() > LONGEST => {
                self.problem = Some(ask::TOO_LONG);
            }
            Some(line) => line.chars().for_each(|c| self.typed.push(c)),
        }
    }

    fn submit(&mut self, is_too_soon: bool) -> Option<Answer> {
        if self.typed.is_empty() {
            // Only a server can want an empty line, for "press enter to continue".
            let may_be_empty = matches!(self.prompt.question, Question::ServerSays { .. });
            if !may_be_empty || is_too_soon {
                self.problem = Some(match may_be_empty {
                    true => ask::TOO_EARLY,
                    false => ask::NOTHING_TYPED,
                });
                return None;
            }
        }
        self.is_sent = true;
        let text = std::mem::take(&mut self.typed);
        Some(Answer::Text { text })
    }
}
