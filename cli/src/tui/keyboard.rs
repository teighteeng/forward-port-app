//! From a key to what it means, by what the screen shows at that moment.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::app::{Command, Letter};
use super::view::View;

pub fn command(view: &View, key: KeyEvent) -> Option<Command> {
    if key.kind == KeyEventKind::Release {
        return None;
    }
    // Shift is part of the letter already.
    if !(key.modifiers - KeyModifiers::SHIFT).is_empty() {
        return match (key.modifiers, key.code) {
            (KeyModifiers::CONTROL, KeyCode::Char('c')) => Some(Command::Quit),
            (KeyModifiers::CONTROL, KeyCode::Char('z')) => Some(Command::Suspend),
            // As in every line of a terminal.
            (KeyModifiers::CONTROL, KeyCode::Char('u')) if view.typing => Some(Command::Empty),
            (KeyModifiers::CONTROL, KeyCode::Char('h')) if view.typing => Some(Command::Erase),
            _ => None,
        };
    }
    let dialog = view.dialog.iter().flat_map(|dialog| &dialog.keys);
    let hints = dialog.chain(&view.keys).flatten();
    let mut keys = hints.flat_map(|hint| &hint.commands).chain(&view.more_keys);
    if let Some((_, command)) = keys.find(|(code, _)| *code == key.code) {
        return Some(command.clone());
    }
    match key.code {
        KeyCode::Char(c) if view.typing && !c.is_control() => Some(Command::Type(Letter(c))),
        KeyCode::Backspace if view.typing => Some(Command::Erase),
        _ => None,
    }
}
