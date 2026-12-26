//! The form for a host that is not in the SSH config.

use super::app::Command;
use super::words::ask;
use crate::proto::reply::{Field, ValueProblem};
use crate::proto::{Action, Secret};

/// In the order of the screen.
pub const FIELDS: [Field; 6] = [
    Field::Name,
    Field::Address,
    Field::Port,
    Field::User,
    Field::KeyFile,
    Field::JumpHost,
];

/// The daemon has the same limits, with one more for paths.
const LONGEST: usize = 255;
const LONGEST_PATH: usize = 4000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddForm {
    texts: [String; FIELDS.len()],
    /// The place of the field that gets the keys.
    pub on: usize,
    /// The first digit replaces the usual port.
    port_is_suggested: bool,
    pub problem: Option<String>,
    /// The daemon has it. No key changes it until the reply is here.
    pub is_sent: bool,
}

impl Default for AddForm {
    fn default() -> Self {
        let mut texts = [const { String::new() }; FIELDS.len()];
        texts[2] = "22".into();
        Self {
            texts,
            on: 0,
            port_is_suggested: true,
            problem: None,
            is_sent: false,
        }
    }
}

impl AddForm {
    pub fn text(&self, place: usize) -> &str {
        &self.texts[place]
    }

    /// The action, if this was the key for it and nothing is missing.
    pub fn perform(&mut self, command: Command) -> Option<Action> {
        if self.is_sent {
            return None;
        }
        match command {
            Command::Type(letter) => {
                self.problem = None;
                self.push(letter.0);
            }
            Command::Erase => {
                self.problem = None;
                self.port_is_suggested &= FIELDS[self.on] != Field::Port;
                self.texts[self.on].pop();
            }
            Command::Empty => {
                self.problem = None;
                self.port_is_suggested &= FIELDS[self.on] != Field::Port;
                self.texts[self.on].clear();
            }
            Command::NextField(step) => {
                let next = self.on as isize + step;
                self.on = next.rem_euclid(FIELDS.len() as isize) as usize;
            }
            Command::Submit => return self.submit(),
            _ => {}
        }
        None
    }

    pub fn paste(&mut self, text: &Secret) {
        if self.is_sent {
            return;
        }
        self.problem = None;
        match super::app::one_line(text.reveal()) {
            Some(line) => line.trim().chars().for_each(|c| self.push(c)),
            None => self.problem = Some(ask::SEVERAL_LINES.into()),
        }
    }

    fn push(&mut self, letter: char) {
        let text = &mut self.texts[self.on];
        let longest = match FIELDS[self.on] {
            Field::Port if !letter.is_ascii_digit() => return,
            Field::Port => {
                if std::mem::take(&mut self.port_is_suggested) {
                    text.clear();
                }
                6
            }
            Field::KeyFile => LONGEST_PATH,
            _ => LONGEST,
        };
        if text.len() + letter.len_utf8() <= longest {
            text.push(letter);
        }
    }

    fn submit(&mut self) -> Option<Action> {
        let [name, address, port, user, key_file, jump_host] =
            (self.texts.each_ref()).map(|text| text.trim().to_string());
        for (text, field) in [&name, &address, &port, &user].into_iter().zip(FIELDS) {
            if text.is_empty() {
                self.refused(field, ValueProblem::Empty);
                return None;
            }
        }
        let Some(port) = port.parse().ok().filter(|&port| port > 0) else {
            self.refused(Field::Port, ValueProblem::NotAllowed);
            return None;
        };
        self.is_sent = true;
        let some = |text: String| (!text.is_empty()).then_some(text);
        Some(Action::AddHost {
            name,
            address,
            port,
            user,
            key_file: some(key_file),
            jump_host: some(jump_host),
        })
    }

    /// Goes to the field that has to change.
    pub fn refused(&mut self, field: Field, problem: ValueProblem) {
        self.failed(ask::wrong_field(field, problem));
        if let Some(place) = FIELDS.iter().position(|it| *it == field) {
            self.on = place;
        }
    }

    pub fn failed(&mut self, problem: String) {
        self.is_sent = false;
        self.problem = Some(format!("! {problem}"));
    }
}
