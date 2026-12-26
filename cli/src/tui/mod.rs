//! The terminal screen, in three layers that know nothing of each other's work:
//!
//! 1. [`app`] holds what the screen knows and says what a key or a message changes. Pure.
//! 2. [`view`] turns that into what is on the screen: words, rows, and the keys that work. Pure.
//! 3. [`draw`] puts it into cells, and [`keyboard`] finds the command of a key in the view.
//!
//! This file ties them to the terminal and the daemon.

pub mod add_host;
pub mod app;
pub mod draw;
pub mod form;
pub mod keyboard;
mod link;
pub mod lists;
pub mod login;
pub mod seen;
pub mod settings;
pub mod subject;
pub mod terminal;
pub mod text;
pub mod view;
pub mod words;

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Instant;

use crossterm::event::Event as Input;
use signal_hook::consts::{SIGCONT, SIGHUP, SIGINT, SIGTERM, SIGWINCH};
use signal_hook::iterator::Signals;

use crate::NAME;
use crate::client::Writer;
use crate::paths::Paths;
use crate::proto::{ClientId, DaemonMessage, Secret};
use app::{App, Effect};
use draw::Colors;
use terminal::Screen;
use view::View;
use words::Down;

/// From the threads that wait: for keys, for the daemon, and for signals.
enum Event {
    Input(Input),
    /// The terminal is gone.
    InputEnded,
    Connected(Writer, ClientId),
    Daemon(DaemonMessage),
    Down(Down),
    Signal(i32),
}

/// `fwd` without a command.
pub fn run(paths: &Paths) -> ExitCode {
    if !terminal::is_usable() {
        let text = "the terminal screen needs a terminal, for a script there are commands:";
        let _ = writeln!(io::stderr(), "{NAME}: {text} {NAME} --help");
        return ExitCode::FAILURE;
    }
    // https://no-color.org: set and not empty.
    let colors = match std::env::var_os("NO_COLOR") {
        Some(value) if !value.is_empty() => Colors::Off,
        _ => Colors::On,
    };
    crate::wipe::forbid_core_files();
    match open(paths, colors) {
        Ok(code) => code,
        Err(e) => {
            // `eprintln` panics when the terminal is gone.
            let _ = writeln!(io::stderr(), "{NAME}: cannot use the terminal: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The screen is closed when this returns.
fn open(paths: &Paths, colors: Colors) -> io::Result<ExitCode> {
    let (sender, events) = channel();
    // Before the terminal changes, so that no signal finds it changed and nobody to restore it.
    watch_signals(sender.clone())?;
    let screen = Screen::open()?;
    watch_keys(sender.clone())?;
    let mut program = Program {
        paths: paths.clone(),
        colors,
        size: screen.size()?,
        screen,
        sender,
        app: App::default(),
        writer: None,
        shown: None,
    };
    program.connect()?;
    program.handle_events(&events)
}

fn watch_signals(events: Sender<Event>) -> io::Result<()> {
    let mut signals = Signals::new([SIGTERM, SIGHUP, SIGINT, SIGCONT, SIGWINCH])?;
    let wait = move || {
        for signal in signals.forever() {
            if events.send(Event::Signal(signal)).is_err() {
                return;
            }
        }
    };
    thread::Builder::new().spawn(wait).map(drop)
}

fn watch_keys(events: Sender<Event>) -> io::Result<()> {
    let wait = move || {
        while let Ok(input) = crossterm::event::read() {
            if events.send(Event::Input(input)).is_err() {
                return;
            }
        }
        let _ = events.send(Event::InputEnded);
    };
    thread::Builder::new().spawn(wait).map(drop)
}

struct Program {
    paths: Paths,
    colors: Colors,
    screen: Screen,
    size: (u16, u16),
    /// For the threads that connect.
    sender: Sender<Event>,
    app: App,
    /// While there is a connection.
    writer: Option<Writer>,
    /// What the user sees. Keys mean what it says.
    shown: Option<View>,
}

impl Program {
    fn connect(&mut self) -> io::Result<()> {
        let (paths, sender) = (self.paths.clone(), self.sender.clone());
        let connect = move || link::run(&paths, &sender);
        thread::Builder::new().spawn(connect).map(drop)
    }

    /// Until the user or a signal ends it.
    fn handle_events(&mut self, events: &Receiver<Event>) -> io::Result<ExitCode> {
        loop {
            self.draw()?;
            // Everything that is there already changes the screen once. Only a key draws right
            // away, so that the next one meets what this one has changed.
            let first = events.recv().expect("this struct holds a sender");
            for event in std::iter::once(first).chain(events.try_iter()) {
                if let Some(code) = self.handle(event)? {
                    return Ok(code);
                }
            }
        }
    }

    /// Only when something on the screen changes.
    fn draw(&mut self) -> io::Result<()> {
        let view = view::build(&self.app, self.size);
        if self.shown.as_ref() != Some(&view) {
            self.screen.draw(&view, self.colors)?;
            self.shown = Some(view);
        }
        if let Some(view) = &self.shown {
            self.app.drawn(view, Instant::now());
        }
        Ok(())
    }

    fn handle(&mut self, event: Event) -> io::Result<Option<ExitCode>> {
        let effects = match event {
            Event::Input(input) => return self.input(input),
            Event::InputEnded => return Ok(Some(ExitCode::FAILURE)),
            Event::Signal(SIGCONT) => {
                // Also after our own stop, where it only draws once more.
                self.app.stopped();
                self.screen.take_again()?;
                self.size = self.screen.size()?;
                self.shown = None;
                // The next event can be a key already, which means nothing without a screen.
                self.draw()?;
                vec![]
            }
            Event::Signal(SIGWINCH) => {
                self.size = self.screen.size()?;
                vec![]
            }
            // What a shell reports for a program that a signal has ended.
            Event::Signal(signal) => return Ok(Some(ExitCode::from(128 + signal as u8))),
            Event::Connected(writer, client_id) => {
                self.writer = Some(writer);
                self.app.connected(client_id);
                vec![]
            }
            Event::Down(down) => {
                self.writer = None;
                self.app.went_down(down);
                vec![]
            }
            Event::Daemon(message) => match message {
                DaemonMessage::State(state) => self.app.new_state(state),
                DaemonMessage::Reply { id, outcome } => {
                    self.app.reply(&id, outcome, Instant::now())
                }
                DaemonMessage::Prompt(prompt) => {
                    self.app.prompt(prompt);
                    vec![]
                }
                // The other thread keeps the second one to itself.
                DaemonMessage::Welcome(_) | DaemonMessage::Closing { .. } => vec![],
            },
        };
        self.carry_out(effects)
    }

    fn input(&mut self, input: Input) -> io::Result<Option<ExitCode>> {
        let shown = self.shown.as_ref();
        let command = match input {
            Input::Key(key) => shown.and_then(|view| keyboard::command(view, key)),
            Input::Paste(text) => {
                let text = Secret::new(text);
                if shown.is_some_and(|view| view.typing) {
                    self.app.paste(&text, Instant::now());
                }
                None
            }
            // The signal tells it, also while a key is only half there.
            Input::Resize(..) => None,
            Input::FocusGained | Input::FocusLost | Input::Mouse(_) => None,
        };
        let Some(command) = command else {
            return Ok(None);
        };
        let effects = self.app.perform(command, Instant::now());
        let end = self.carry_out(effects)?;
        if end.is_none() {
            self.draw()?;
        }
        Ok(end)
    }

    fn carry_out(&mut self, effects: Vec<Effect>) -> io::Result<Option<ExitCode>> {
        for effect in effects {
            match effect {
                Effect::Quit => return Ok(Some(ExitCode::SUCCESS)),
                Effect::Suspend => {
                    self.screen.suspend()?;
                    self.size = self.screen.size()?;
                    self.shown = None;
                }
                Effect::Connect => self.connect()?,
                Effect::Copy(text) => terminal::copy(&text)?,
                Effect::OpenUrl(url) => {
                    if terminal::open_url(&url).is_err() {
                        self.app.cannot_open(&url);
                    }
                }
                // An error shows up as an end when reading.
                Effect::Send(action) => {
                    let writer = self.writer.as_mut();
                    if let Some(Ok(id)) = writer.map(|writer| writer.act(action.clone())) {
                        self.app.sent(id, action);
                    }
                }
                Effect::Answer(prompt_id, answer) => {
                    if let Some(writer) = &mut self.writer {
                        let _ = writer.answer(prompt_id, answer);
                    }
                }
            }
        }
        Ok(None)
    }
}
