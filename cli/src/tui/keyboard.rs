//! From a key to what it means, by what the screen shows at that moment.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::app::Command;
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
        KeyCode::Char(c) => typed(view, c),
        KeyCode::Backspace if view.typing => Some(Command::Erase),
        _ => None,
    }
}

/// A letter that is text, also a pasted one.
pub fn typed(view: &View, c: char) -> Option<Command> {
    (view.typing && !c.is_control()).then_some(Command::Type(c))
}
