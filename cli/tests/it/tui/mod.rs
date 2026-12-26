//! The terminal screen: against the design, against the fixtures the design does not have, by
//! keys, and in a real terminal.

mod ask;
#[cfg(target_os = "linux")]
mod day;
mod design;
mod keys;
#[cfg(target_os = "linux")]
mod live;
mod login;
mod odd_data;
mod pty;
mod review;
mod screens;
mod session;
mod sizes;
mod surprises;
mod terminal;
mod tunnels;

use std::time::{Duration, Instant};

use app::client;
use app::proto::{Action, ActionId, ClientId, DaemonMessage, Outcome, State};
use app::tui::app::{App, Effect};
use app::tui::draw::{Colors, draw};
use app::tui::keyboard;
use app::tui::view::{self, View};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;

/// Only to make sure that both halves can go to their own thread.
const _: fn() = || {
    fn goes_to_a_thread<T: Send + 'static>() {}
    goes_to_a_thread::<client::Reader>();
    goes_to_a_thread::<client::Writer>();
};

/// What the daemon sends in this file of `fixtures/`.
pub fn message(name: &str) -> DaemonMessage {
    let path = crate::fixtures::dir().join(format!("{name}.json"));
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

pub fn fixture(name: &str) -> State {
    match message(name) {
        DaemonMessage::State(state) => state,
        other => panic!("{name} is not a state: {other:?}"),
    }
}

/// The screen without a terminal and a daemon: keys go in, the picture and effects come out.
pub struct Screen {
    pub app: App,
    pub size: (u16, u16),
    pub effects: Vec<Effect>,
    /// Stands still unless the test moves it.
    pub now: Instant,
}

impl Screen {
    /// Just connected as this client, with the first state. The daemon has been told that the
    /// list shows.
    pub fn new(state: State) -> Screen {
        let mut screen = Screen {
            app: App::default(),
            size: (80, 24),
            effects: vec![],
            now: Instant::now(),
        };
        screen.app.connected(ClientId::from("me"));
        screen.state(state);
        let told = Action::ShowHost {
            host_id: None,
            shows_list: Some(true),
        };
        assert_eq!(screen.take_effects(), [Effect::Send(told)]);
        screen
    }

    pub fn of(fixture_name: &str) -> Screen {
        Self::new(fixture(fixture_name))
    }

    pub fn state(&mut self, state: State) {
        let effects = self.app.new_state(state);
        self.effects.extend(effects);
    }

    pub fn change(&mut self, change: impl FnOnce(&mut State)) {
        let mut state = self.app.state.clone().unwrap();
        change(&mut state);
        self.state(state);
    }

    /// The daemon refuses the tunnel that the last key asked for.
    pub fn refuse(&mut self, reply: &str) {
        let DaemonMessage::Reply { outcome, .. } = message(reply) else {
            panic!("{reply} is not a reply");
        };
        let effect = self.take_effects().pop();
        let Some(Effect::Send(action @ (Action::Forward { .. } | Action::Expose { .. }))) = effect
        else {
            panic!("no tunnel but {effect:?}");
        };
        self.answer(action, outcome);
    }

    /// What the daemon says to an action that has left.
    pub fn answer(&mut self, action: Action, outcome: Outcome) {
        self.app.sent(ActionId::from("a1"), action);
        let effects = (self.app).reply(&ActionId::from("a1"), outcome, self.now);
        self.effects.extend(effects);
    }

    pub fn wait(&mut self, time: Duration) {
        self.now += time;
    }

    /// A question of a login, long enough on the screen for keys to count.
    pub fn prompt(&mut self, name: &str) -> &mut Self {
        let DaemonMessage::Prompt(prompt) = message(name) else {
            panic!("{name} is not a prompt");
        };
        self.app.prompt(prompt);
        self.view();
        self.wait(Duration::from_secs(2));
        self
    }

    /// In any size, also one that the program does not draw yet.
    pub fn view(&mut self) -> View {
        let view = view::build(&self.app, self.size);
        self.app.drawn(&view, self.now);
        view
    }

    pub fn press(&mut self, code: KeyCode) {
        let view = self.view();
        self.press_on(&view, code);
    }

    /// While the user still sees this view.
    pub fn press_on(&mut self, view: &View, code: KeyCode) {
        self.press_key(view, KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn press_key(&mut self, view: &View, key: KeyEvent) {
        if let Some(command) = keyboard::command(view, key) {
            let effects = self.app.perform(command, self.now);
            self.effects.extend(effects);
        }
    }

    /// Words: a key by its name on the screen, or "8080!" for the letters 8080. "down*8" is
    /// eight times.
    pub fn keys(&mut self, keys: &str) -> &mut Self {
        for word in keys.split_whitespace() {
            if let Some(letters) = word.strip_suffix('!') {
                letters.chars().for_each(|c| self.press(KeyCode::Char(c)));
                continue;
            }
            if let Some(letter) = word.strip_prefix("ctrl-") {
                let code = KeyCode::Char(letter.parse().unwrap());
                let view = self.view();
                self.press_key(&view, KeyEvent::new(code, KeyModifiers::CONTROL));
                continue;
            }
            let (word, times) = word.split_once('*').unwrap_or((word, "1"));
            let code = match word {
                "up" => KeyCode::Up,
                "down" => KeyCode::Down,
                "enter" => KeyCode::Enter,
                "esc" => KeyCode::Esc,
                "tab" => KeyCode::Tab,
                "backtab" => KeyCode::BackTab,
                "backspace" => KeyCode::Backspace,
                "end" => KeyCode::End,
                "pageup" => KeyCode::PageUp,
                "pagedown" => KeyCode::PageDown,
                "home" => KeyCode::Home,
                _ => KeyCode::Char(word.parse().unwrap_or_else(|_| panic!("no key {word}"))),
            };
            (0..times.parse().unwrap()).for_each(|_| self.press(code));
        }
        self
    }

    pub fn buffer(&mut self, colors: Colors) -> Buffer {
        let view = self.view();
        paint(&view, colors)
    }

    pub fn lines(&mut self) -> Vec<String> {
        lines(&self.buffer(Colors::On))
    }

    pub fn text(&mut self) -> String {
        self.lines().join("\n")
    }

    /// The words from this column on, without lines, for a text that is wrapped.
    pub fn words_from(&mut self, column: usize) -> String {
        let cut = |line: String| line.chars().skip(column).collect::<String>();
        let lines: Vec<_> = self.lines().into_iter().map(cut).collect();
        let text = lines.join(" ").replace(['│', '─'], " ");
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The words in the dialog, without lines.
    pub fn dialog_words(&mut self) -> String {
        use app::tui::view::DialogLine;
        let dialog = self.view().dialog.expect("no dialog");
        let mut words = vec![dialog.title];
        for line in dialog.lines {
            words.push(match line {
                DialogLine::Help { left, right } => format!("{left:?} {right:?}"),
                DialogLine::Blank => continue,
                DialogLine::Text(text) | DialogLine::Strong(text) | DialogLine::Problem(text) => {
                    text
                }
                DialogLine::Row { text, value, .. } => format!("{text} {value}"),
                DialogLine::Field { label, value, .. } => format!("{label} {value}"),
            });
        }
        let words = words.join(" ");
        words.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// What the last keys made the program do.
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }
}

pub fn paint(view: &View, colors: Colors) -> Buffer {
    let backend = TestBackend::new(view.width, view.height);
    let mut terminal = Terminal::new(backend).unwrap();
    (terminal.draw(|frame| draw(view, colors, frame.buffer_mut()))).unwrap();
    terminal.backend().buffer().clone()
}

/// As text, where a wide letter counts once and still takes two cells.
pub fn lines(buffer: &Buffer) -> Vec<String> {
    let area = buffer.area;
    let row = |y| {
        let mut line = String::new();
        let mut x = 0;
        while x < area.width {
            let symbol = buffer[(x, y)].symbol();
            line.push_str(symbol);
            x += app::tui::text::width(symbol).max(1) as u16;
        }
        line
    };
    (0..area.height).map(row).collect()
}
