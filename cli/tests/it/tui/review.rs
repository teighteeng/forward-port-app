//! Random keys, questions, replies and sizes, thousands of them: no answer may go out that the
//! user did not mean, and no action for something that was not on the screen.
//! `cargo test --test it ra_random -- --ignored`, about 30 seconds.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use app::proto::action::{OpenTo, ShownProgram};
use app::proto::prompt::Question;
use app::proto::reply::Error;
use app::proto::state::{
    ClosedReason, Connection, Direction, PortUser, Refusal, Scan, Tunnel, TunnelStatus,
};
use app::proto::*;
use app::tui::app::{Command, Dialog, Effect};
use app::tui::draw::Colors;
use app::tui::keyboard;
use app::tui::lists;
use app::tui::view::{self, Body, DialogBox, DialogLine, View};
use app::tui::words::Down;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{Screen, message};

fn prompt(name: &str) -> Prompt {
    match message(name) {
        DaemonMessage::Prompt(p) => p,
        o => panic!("{o:?}"),
    }
}

struct Dice(u64);
impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn roll(&mut self, n: u64) -> u64 {
        (self.next() >> 11) % n
    }
}

struct Typed {
    letter: char,
    on: Option<String>,
    since: Duration,
    at: u32,
}

/// Like `Program` in tui/mod.rs.
struct Sim {
    s: Screen,
    shown: View,
    /// The question on the screen, since when, and whether its fingerprint was ever in sight.
    visible: Option<(String, std::time::Instant, bool)>,
    typed: Vec<Typed>,
    /// Where the user took letters back.
    erased: Option<String>,
    pending: Vec<ActionId>,
    actions: u32,
    prompts: u32,
    keys: u32,
    counts: BTreeMap<&'static str, u32>,
    log: Vec<String>,
}

impl Sim {
    fn draw(&mut self) {
        self.shown = view::build(&self.s.app, self.s.size);
        let now = self.s.now;
        self.s.app.drawn(&self.shown, now);
        let dialog = self.shown.dialog.as_ref();
        self.visible = match (&self.s.app.dialog, dialog) {
            (Some(Dialog::Login(form)), Some(seen)) if !form.is_sent => {
                let id = form.prompt.id.0.clone();
                let finger = seen
                    .lines
                    .iter()
                    .any(|l| matches!(l, DialogLine::Strong(t) if t.starts_with("SHA256")));
                match self.visible.take() {
                    Some((old, since, f)) if old == id => Some((id, since, f || finger)),
                    _ => Some((id, now, finger)),
                }
            }
            _ => None,
        };
    }
    fn effects(&mut self, effects: Vec<Effect>, key: Option<KeyCode>) {
        let is_login = self.visible.is_some() && key.is_some();
        for e in effects {
            match e {
                Effect::Answer(id, answer) => {
                    let (seen, since, finger) = self
                        .visible
                        .clone()
                        .unwrap_or_else(|| panic!("an answer without a question {}", self.tail()));
                    assert_eq!(seen, id.0, "{}", self.tail());
                    let old = self.s.now - since;
                    match answer {
                        Answer::TrustHostKey => {
                            assert_eq!(key, Some(KeyCode::Char('y')));
                            assert!(old >= Duration::from_secs(1), "{old:?} {}", self.tail());
                            *self.counts.entry("trust").or_default() += 1;
                            assert!(
                                finger,
                                "trust without seeing the fingerprint {}",
                                self.tail()
                            );
                        }
                        Answer::Cancel => {
                            assert_eq!(key, Some(KeyCode::Esc));
                            *self.counts.entry("cancel").or_default() += 1;
                        }
                        Answer::Text { text } => {
                            assert_eq!(key, Some(KeyCode::Enter));
                            let mut last = 0;
                            for c in text.reveal().chars().filter(|c| *c >= '\u{4e00}') {
                                let t = self.typed.iter().find(|t| t.letter == c).unwrap();
                                assert_eq!(
                                    t.on.as_deref(),
                                    Some(id.0.as_str()),
                                    "{c} was for another {}",
                                    self.tail()
                                );
                                assert!(
                                    t.since >= Duration::from_millis(500),
                                    "too early {:?}",
                                    t.since
                                );
                                assert!(t.at > last);
                                last = t.at;
                            }
                            *self.counts.entry("text").or_default() += 1;
                            let all = self
                                .typed
                                .iter()
                                .filter(|t| t.on.as_deref() == Some(id.0.as_str()))
                                .count();
                            let sent = text.reveal().chars().filter(|c| *c >= '\u{4e00}').count();
                            if sent < all && sent > 0 && self.erased.as_ref() != Some(&id.0) {
                                let told = format!("{:?}", self.shown.dialog).contains('!');
                                assert!(told, "a part is missing, not told {}", self.tail());
                                *self.counts.entry("a part missing, told").or_default() += 1;
                            }
                        }
                    }
                }
                Effect::Send(action) => {
                    assert!(
                        !is_login,
                        "{action:?} from a key for a question {}",
                        self.tail()
                    );
                    if matches!(action, Action::Connect { .. }) {
                        self.actions += 1;
                        let id = ActionId(format!("a{}", self.actions));
                        self.s.app.sent(id.clone(), action);
                        self.pending.push(id);
                        *self.counts.entry("connect").or_default() += 1;
                    } else {
                        *self.counts.entry("other action").or_default() += 1;
                    }
                }
                Effect::Quit
                | Effect::Suspend
                | Effect::Connect
                | Effect::Copy(_)
                | Effect::OpenUrl(_) => {
                    assert!(!is_login, "{}", self.tail())
                }
            }
        }
    }
    fn tail(&self) -> String {
        self.log[self.log.len().saturating_sub(25)..].join("\n")
    }
    fn key(&mut self, code: KeyCode) {
        self.keys += 1;
        if code == KeyCode::Backspace {
            self.erased = self.visible.as_ref().map(|(id, ..)| id.clone());
        }
        if let KeyCode::Char(c) = code
            && c >= '\u{4e00}'
        {
            let (on, since) = match &self.visible {
                Some((id, since, _)) => (Some(id.clone()), self.s.now - *since),
                None => (None, Duration::ZERO),
            };
            self.typed.push(Typed {
                letter: c,
                on,
                since,
                at: self.keys,
            });
        }
        if let Some(command) =
            keyboard::command(&self.shown, KeyEvent::new(code, KeyModifiers::NONE))
        {
            if matches!(command, Command::Quit) {
                return;
            }
            let now = self.s.now;
            let effects = self.s.app.perform(command, now);
            self.effects(effects, Some(code));
            self.draw();
        }
        // Never somewhere else.
        let text = format!(
            "{:?}{:?}{:?}{:?}{:?}",
            self.s.app.dialog,
            self.s.app.host_filter,
            self.s.app.port_filter,
            self.s.app.local_filter,
            self.s.app.all_filter
        );
        for t in self.typed.iter().rev().take(5) {
            assert!(
                t.on.is_none() || !text.contains(t.letter),
                "{text} {}",
                self.tail()
            );
        }
    }
}

fn random(seed: u64) -> BTreeMap<&'static str, u32> {
    let mut d = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut s = Screen::of("state-login-in-terminal");
    s.app.client_id = Some(ClientId::from("c2"));
    let shown = s.view();
    let mut sim = Sim {
        s,
        shown,
        visible: None,
        typed: vec![],
        erased: None,
        pending: vec![],
        actions: 0,
        prompts: 0,
        keys: 0,
        counts: BTreeMap::new(),
        log: vec![format!("seed {seed}")],
    };
    let names = [
        "prompt-key-passphrase",
        "prompt-password",
        "prompt-code",
        "prompt-new-host-key",
        "prompt-proxy-command",
    ];
    let names: Vec<_> = names
        .into_iter()
        .filter(|n| crate::fixtures::dir().join(format!("{n}.json")).exists())
        .collect();
    for _ in 0..600 {
        // A batch: everything before the next drawing.
        for _ in 0..1 + d.roll(3) {
            let what = d.roll(100);
            sim.log.push(format!(
                "{what} visible {:?} at {:?}",
                sim.visible.as_ref().map(|v| &v.0),
                sim.keys
            ));
            match what {
                0..=9 => {
                    if sim.pending.is_empty() || (d.roll(3) == 0 && sim.pending.len() < 3) {
                        sim.actions += 1;
                        let id = ActionId(format!("a{}", sim.actions));
                        let host_id = HostId::from(format!("h{}", 1 + d.roll(3)).as_str());
                        sim.s.app.sent(id.clone(), Action::Connect { host_id });
                        sim.pending.push(id);
                    }
                    let action = sim.pending[d.roll(sim.pending.len() as u64) as usize].clone();
                    sim.prompts += 1;
                    let p = Prompt {
                        id: PromptId(format!("p{}", sim.prompts)),
                        action_id: action,
                        wrong_answer: d.roll(2) == 0,
                        ..prompt(names[d.roll(names.len() as u64) as usize])
                    };
                    sim.log.push(format!(
                        "  prompt {:?} of {:?} new key {}",
                        p.id,
                        p.action_id,
                        matches!(p.question, Question::NewHostKey { .. })
                    ));
                    sim.s.app.prompt(p);
                }
                10..=13 if !sim.pending.is_empty() => {
                    let at = d.roll(sim.pending.len() as u64) as usize;
                    let id = sim.pending.remove(at);
                    let outcome = match d.roll(3) {
                        0 => Outcome::Done {
                            host_id: None,
                            tunnel_id: None,
                        },
                        1 => Outcome::Failed {
                            error: Error::LoginCancelled {
                                timed_out: Some(true),
                            },
                            ssh_text: ForeignText::default(),
                        },
                        _ => Outcome::Failed {
                            error: Error::NotPossible,
                            ssh_text: ForeignText::default(),
                        },
                    };
                    let now = sim.s.now;
                    sim.s.app.reply(&id, outcome, now);
                }
                14 => {
                    sim.s.app.went_down(Down::Lost);
                    sim.pending.clear();
                }
                15..=16 => {
                    sim.s.app.connected(ClientId::from("c2"));
                    let e = sim
                        .s
                        .app
                        .new_state(super::fixture("state-login-in-terminal"));
                    sim.effects(e, None);
                }
                17..=18 => {
                    sim.s.app.stopped();
                    sim.visible = None;
                }
                19..=22 => {
                    sim.s.size = match d.roll(8) {
                        0 => (30, 6),
                        _ => size(&mut d),
                    }
                }
                23..=24 => {
                    let letters: String = (0..5)
                        .map(|i| char::from_u32(0x4e00 + sim.typed.len() as u32 + i).unwrap())
                        .collect();
                    let is = sim.shown.typing;
                    for c in letters.chars() {
                        sim.keys += 1;
                        let (on, since) = match &sim.visible {
                            Some((id, since, _)) => (Some(id.clone()), sim.s.now - *since),
                            None => (None, Duration::ZERO),
                        };
                        let at = sim.keys;
                        sim.typed.push(Typed {
                            letter: c,
                            on,
                            since,
                            at,
                        });
                    }
                    if is {
                        let now = sim.s.now;
                        sim.s.app.paste(&Secret::new(letters), now);
                        sim.draw();
                    }
                }
                _ => {
                    let code = match d.roll(24) {
                        0..=2 => KeyCode::Enter,
                        3 => KeyCode::Esc,
                        4 => KeyCode::Backspace,
                        5 => KeyCode::Tab,
                        6 => KeyCode::PageDown,
                        7 => KeyCode::PageUp,
                        8..=9 => KeyCode::Char('y'),
                        10 => {
                            KeyCode::Char(['/', 'a', 'd', 'x', 'r', 'c', 'n'][d.roll(7) as usize])
                        }
                        _ => {
                            KeyCode::Char(char::from_u32(0x4e00 + sim.typed.len() as u32).unwrap())
                        }
                    };
                    sim.log.push(format!("  key {code:?}"));
                    sim.key(code);
                    let pause = [30, 80, 150, 300, 520, 700, 1100][d.roll(7) as usize];
                    sim.s.wait(Duration::from_millis(pause));
                }
            }
        }
        sim.draw();
    }
    sim.counts
}

#[test]
#[ignore = "takes 30 seconds"]
fn ra_random() {
    let mut all: BTreeMap<&'static str, u32> = BTreeMap::new();
    let from: u64 = std::env::var("FROM").map_or(1, |f| f.parse().unwrap());
    for seed in from..from + 400 {
        for (k, n) in random(seed) {
            *all.entry(k).or_default() += n;
        }
    }
    println!("ok {all:?}");
}

/// Tunnels, port lists, settings: the state changes all the time, and keys come at any moment.
struct Lists {
    s: Screen,
    shown: View,
    /// What the user has in front of them: its text, and the state it was drawn from.
    text: String,
    /// The dialog with all of its text.
    whole: String,
    state: Option<State>,
    /// The dialog as it was asked, and since when all of it has been on the screen.
    asked: Option<(String, Option<Instant>)>,
    /// How far down the user has seen it without a gap.
    seen: usize,
    seen_width: usize,
    waiting: Vec<(ActionId, Action)>,
    number: u32,
    counts: BTreeMap<&'static str, u32>,
    log: Vec<String>,
}

fn about(tunnel: &Tunnel) -> String {
    let (ports, program) = ((tunnel.local_port, tunnel.server_port), &tunnel.program);
    format!("{ports:?} {program:?}")
}

fn program_on(state: &State, port: u16) -> Option<Option<Label>> {
    let row = lists::behind(&state.local_scan, port);
    row.map(|row| row.program.clone())
}

impl Lists {
    fn new(fixture: &str, seed: u64) -> Self {
        let mut s = Screen::of(fixture);
        let shown = s.view();
        let mut it = Self {
            s,
            shown,
            text: String::new(),
            whole: String::new(),
            state: None,
            asked: None,
            seen: 0,
            seen_width: 0,
            waiting: vec![],
            number: 0,
            counts: BTreeMap::new(),
            log: vec![format!("seed {seed}, {fixture}")],
        };
        it.draw();
        it
    }

    fn tail(&self) -> String {
        let log = self.log[self.log.len().saturating_sub(25)..].join("\n");
        format!("{log}\n{}", self.text)
    }

    fn draw(&mut self) {
        self.shown = view::build(&self.s.app, self.s.size);
        self.s.app.drawn(&self.shown, self.s.now);
        self.text = super::lines(&super::paint(&self.shown, Colors::Off)).join("\n");
        self.state = self.s.app.state.clone();
        self.whole = String::new();
        if self.s.app.dialog.is_some() {
            let dialog = view::build(&self.s.app, (120, 60)).dialog;
            self.whole = dialog.map_or_else(String::new, |dialog| format!("{dialog:?}"));
        }
        let (app, size) = (&self.s.app, self.s.size);
        if let Err(what) = super::sizes::says_enough(app, &self.shown, &self.text, size) {
            panic!("{what}\n{}", self.tail());
        }
        let question = match &self.s.app.dialog {
            Some(dialog @ Dialog::Anyone(_)) => Some(format!("{dialog:?}")),
            _ => None,
        };
        let is_same = self.asked.as_ref().map(|(text, _)| text) == question.as_ref();
        let width = self.shown.dialog.as_ref().map_or(0, |dialog| dialog.width);
        if !is_same || self.seen_width != width {
            self.asked = question.map(|text| (text, None));
            (self.seen, self.seen_width) = (0, width);
        }
        if let (Some((_, since)), Some(dialog)) = (&mut self.asked, &self.shown.dialog)
            && dialog.above <= self.seen
        {
            self.seen = self.seen.max(dialog.above + dialog.lines.len());
            if dialog.below == 0 {
                since.get_or_insert(self.s.now);
            }
        }
        let is_shown = matches!(self.shown.body, Body::Panes { .. } | Body::All(_))
            || self.shown.dialog.is_some();
        if is_shown && !self.s.app.interrupted {
            assert_eq!(self.shown.typing, self.s.app.is_typing(), "{}", self.tail());
        }
    }

    /// The rows that the user has picked, and the text of the dialog.
    fn picked(&self) -> String {
        let dialog = self.shown.dialog.iter().flat_map(|dialog| {
            let lines = dialog.lines.iter().map(|line| format!("{line:?}"));
            lines.chain([dialog.title.clone()])
        });
        let is_marked = |line: &&str| line.contains("│>");
        let marked = self.text.lines().filter(is_marked).map(str::to_string);
        dialog.chain(marked).collect::<Vec<_>>().join("\n")
    }

    /// The program that the daemon will compare is the one in the question.
    fn names(&self, program: Option<&ShownProgram>) {
        let dialog = self.shown.dialog.as_ref();
        if let Some(name) = program.and_then(|program| program.name.as_ref())
            && dialog.is_some_and(|dialog| dialog.above == 0)
        {
            assert!(self.picked().contains(name.as_str()), "{}", self.tail());
        }
    }

    /// The new rule: what an action is about was there when the key came.
    fn check(&mut self, code: KeyCode, action: &Action) {
        let picked = self.picked();
        let state = self.state.clone().expect("an action without a state");
        let tail = || format!("{action:?} by {code:?}\npicked: {picked}\n{}", self.tail());
        let has = |text: &str| assert!(picked.contains(text), "{text} was not there\n{}", tail());
        let host = |id: &HostId| {
            let host = lists::host(&state, id);
            let host = host.unwrap_or_else(|| panic!("no such host\n{}", tail()));
            let is_there = |text: &str| text.contains(host.name.as_str());
            // Of a dialog that does not fit, the part above was there before.
            let is_cut = |dialog: &DialogBox| dialog.above + dialog.below > 0;
            let was_there = self.shown.dialog.as_ref().is_some_and(is_cut) && is_there(&self.whole);
            assert!(is_there(&self.text) || was_there, "{}", tail());
        };
        let tunnel = |id: &TunnelId| {
            let tunnel = state.tunnels.iter().find(|tunnel| tunnel.id == *id);
            tunnel.unwrap_or_else(|| panic!("no such tunnel\n{}", tail()))
        };
        // Whether it can open a port to anyone, and the program that it opens.
        let mut to_anyone = None;
        let what = match action {
            Action::Stop { tunnel_id } => {
                has(&tunnel(tunnel_id).local_port.to_string());
                "stop"
            }
            Action::Start { tunnel_id } => {
                has(&tunnel(tunnel_id).local_port.to_string());
                "start"
            }
            Action::ChangeTunnel { tunnel_id, .. } => {
                has(&tunnel(tunnel_id).local_port.to_string());
                "change a tunnel"
            }
            Action::ChangePort { tunnel_id, port } => {
                let shown = tunnel(tunnel_id);
                has(&port.to_string());
                if let Direction::Expose { asked_for, .. } = shown.direction
                    && asked_for == OpenTo::Anyone
                {
                    to_anyone = Some(about(shown));
                }
                "change a port"
            }
            Action::AllowAnyone { tunnel_id, program } => {
                self.names(program.as_ref());
                let shown = tunnel(tunnel_id);
                has(&shown.server_port.to_string());
                // Above the edge it was read before, see `to_anyone` below.
                let is_whole = self.shown.dialog.as_ref().is_some_and(|it| it.above == 0);
                if let (Some(program), true) = (&shown.program, is_whole) {
                    has(program.as_str());
                }
                to_anyone = Some(about(shown));
                "allow anyone"
            }
            Action::Expose {
                host_id,
                local_port,
                server_port,
                open_to,
                program,
            } => {
                self.names(program.as_ref());
                host(host_id);
                has(&server_port.to_string());
                if *open_to == OpenTo::Anyone {
                    let live = self.s.app.state.as_ref().unwrap();
                    let same = program_on(&state, *local_port) == program_on(live, *local_port);
                    assert!(same, "another program {}", tail());
                    to_anyone = Some(String::new());
                }
                match open_to {
                    OpenTo::Anyone => "expose to anyone",
                    OpenTo::ServerOnly => "expose",
                }
            }
            Action::Forward {
                host_id,
                server_port,
                local_port,
            } => {
                host(host_id);
                has(&local_port.to_string());
                if self.shown.dialog.is_none() {
                    has(&server_port.to_string());
                }
                "forward"
            }
            Action::Connect { host_id }
            | Action::Disconnect { host_id }
            | Action::RemoveHost { host_id }
            | Action::HideHost { host_id, .. } => {
                host(host_id);
                "host"
            }
            Action::ChangeSettings { .. } => {
                has("Settings");
                "settings"
            }
            Action::StopAll => {
                let has_none = lists::active_by_host(&state).is_empty();
                assert!(has_none || picked.contains("and quit?"), "{}", tail());
                "stop all"
            }
            Action::Scan { .. } => "scan",
            // The user filled one field after the other, so some can be above the edge by now.
            Action::AddHost { .. } => {
                has("Add a host");
                "add a host"
            }
            Action::ShowHost { .. } => return,
            other => panic!("{other:?}\n{}", tail()),
        };
        if let Some(shown) = to_anyone {
            assert_eq!(code, KeyCode::Char('y'), "{}", tail());
            let since = self.asked.as_ref().and_then(|(_, since)| *since);
            let since = since.unwrap_or_else(|| panic!("not all of it was read\n{}", tail()));
            assert!(self.s.now - since >= Duration::from_secs(1), "{}", tail());
            if let Action::AllowAnyone { tunnel_id, .. } | Action::ChangePort { tunnel_id, .. } =
                action
            {
                let live = self.s.app.state.as_ref().unwrap();
                let live = live.tunnels.iter().find(|tunnel| tunnel.id == *tunnel_id);
                assert_eq!(live.map(about), Some(shown), "{}", tail());
            }
        }
        *self.counts.entry(what).or_default() += 1;
    }

    fn effects(&mut self, effects: Vec<Effect>, key: Option<KeyCode>) {
        for effect in effects {
            match effect {
                Effect::Send(action) => {
                    let is_show = matches!(action, Action::ShowHost { .. });
                    match key {
                        Some(code) => self.check(code, &action),
                        None => assert!(is_show, "{action:?} by itself {}", self.tail()),
                    }
                    self.number += 1;
                    let id = ActionId(format!("a{}", self.number));
                    self.s.app.sent(id.clone(), action.clone());
                    self.waiting.push((id, action));
                }
                Effect::Copy(text) | Effect::OpenUrl(text) => {
                    assert!(key.is_some());
                    let port = text.rsplit(':').next().unwrap();
                    assert!(self.picked().contains(port), "{text} {}", self.tail());
                    *self.counts.entry("copy or open").or_default() += 1;
                }
                Effect::Answer(..) => assert!(key.is_some()),
                Effect::Quit | Effect::Suspend | Effect::Connect => {}
            }
        }
    }

    fn key(&mut self, code: KeyCode) {
        let key = KeyEvent::new(code, KeyModifiers::NONE);
        let Some(command) = keyboard::command(&self.shown, key) else {
            return;
        };
        if command == Command::Quit {
            return;
        }
        let was_interrupted = self.s.app.interrupted;
        let effects = self.s.app.perform(command, self.s.now);
        assert!(!was_interrupted || effects.is_empty(), "{}", self.tail());
        self.effects(effects, Some(code));
        self.draw();
    }

    /// Something that is not a key. No dialog opens over another one.
    fn by_itself(&mut self, happens: impl FnOnce(&mut Self)) {
        let kind = |it: &Self| it.s.app.dialog.as_ref().map(std::mem::discriminant);
        let is_list = matches!(self.s.app.dialog, Some(Dialog::HiddenHosts(_)));
        // Its own answer ends it, and then a question that waited can come.
        let ends = match &self.s.app.dialog {
            Some(Dialog::StopAll { is_sent }) => *is_sent,
            Some(Dialog::AddHost(form)) => form.is_sent,
            _ => false,
        };
        let was_typing = self.s.app.is_typing();
        let before = kind(self);
        happens(self);
        let after = kind(self);
        let is_settings = matches!(self.s.app.dialog, Some(Dialog::Settings(_)));
        let is_login = matches!(self.s.app.dialog, Some(Dialog::Login(_)));
        let is_next = is_list && is_settings || ends && is_login;
        let is_same = after == before || after.is_none() || is_next;
        assert!(before.is_none() || is_same, "{}", self.tail());
        assert!(
            before.is_some() || !was_typing || after.is_none(),
            "{}",
            self.tail()
        );
    }
}

fn change(state: &mut State, original: &State, d: &mut Dice) {
    let names = ["ruby", "deno", "python3", "node", "postgres"];
    let name = Label::from(names[d.roll(5) as usize]);
    let tunnels = state.tunnels.len() as u64;
    let at = d.roll(tunnels.max(1)) as usize;
    match d.roll(12) {
        0..=1 => {
            if let Scan::Done { ports, .. } = &mut state.local_scan {
                let at = d.roll(ports.len().max(1) as u64) as usize;
                if let Some(row) = ports.get_mut(at) {
                    row.program = (d.roll(5) > 0).then_some(name);
                }
            }
        }
        2 => state.local_scan = original.local_scan.clone(),
        3 if tunnels > 0 => drop(state.tunnels.remove(at)),
        4 => state.tunnels = original.tunnels.clone(),
        5..=6 if tunnels > 0 => {
            let taken = Refusal::ServerPortTaken {
                used_by: PortUser::Program { name: None },
            };
            state.tunnels[at].status = [
                TunnelStatus::Open,
                TunnelStatus::Stopped,
                TunnelStatus::NotRunning,
                TunnelStatus::Checking,
                TunnelStatus::Reconnecting,
                TunnelStatus::Refused {
                    reason: taken,
                    ssh_text: ForeignText::default(),
                },
                TunnelStatus::Closed {
                    reason: ClosedReason::ProgramChanged,
                },
            ][d.roll(7) as usize]
                .clone();
            state.tunnels[at].needs_look = d.roll(2) == 0;
        }
        7 if tunnels > 0 => state.tunnels[at].program = Some(name),
        8 => state.hosts.reverse(),
        9 => state.tunnels.reverse(),
        10 => state.settings.auto_reconnect ^= true,
        _ => {
            let at = d.roll(state.hosts.len() as u64) as usize;
            match d.roll(4) {
                0 => state.hosts[at].hidden ^= true,
                1 => {
                    state.hosts[at].connection = match d.roll(3) {
                        0 => Connection::Dropped,
                        1 => Connection::NeedsLogin,
                        _ => Connection::NotConnected,
                    }
                }
                _ => state.hosts.clone_from(&original.hosts),
            }
        }
    }
}

/// Mostly the ones around a border, where the layout changes.
fn size(d: &mut Dice) -> (u16, u16) {
    const SIZES: [(u16, u16); 12] = [
        (80, 24),
        (120, 40),
        (60, 24),
        (59, 24),
        (40, 24),
        (40, 12),
        (79, 23),
        (50, 12),
        (49, 14),
        (40, 8),
        (60, 11),
        (39, 24),
    ];
    match d.roll(20) as usize {
        at @ 0..12 => SIZES[at],
        // With 80 columns and 13 to 23 rows.
        _ => (80, 13 + d.roll(11) as u16),
    }
}

fn random_lists(seed: u64) -> BTreeMap<&'static str, u32> {
    let mut d = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let names = ["state-main", "state-problems", "state-program-changed"];
    let name = names[(seed % 3) as usize];
    let original = super::fixture(name);
    let mut sim = Lists::new(name, seed);
    for _ in 0..500 {
        // Everything before the next drawing.
        for _ in 0..1 + d.roll(3) {
            match d.roll(100) {
                0..=11 => {
                    sim.log.push("state".into());
                    sim.by_itself(|sim| {
                        if let Some(mut state) = sim.s.app.state.clone() {
                            change(&mut state, &original, &mut d);
                            let effects = sim.s.app.new_state(state);
                            sim.effects(effects, None);
                        }
                    });
                }
                12..=17 if !sim.waiting.is_empty() => {
                    let at = d.roll(sim.waiting.len() as u64) as usize;
                    let (id, action) = sim.waiting.remove(at);
                    sim.log.push(format!("reply to {action:?}"));
                    let tunnel_id = None;
                    let error = match (&action, d.roll(3)) {
                        (Action::Expose { .. }, 0 | 1) => Error::Closed {
                            reason: ClosedReason::WouldOpenToAnyone,
                            tunnel_id,
                        },
                        (Action::Forward { .. }, 0 | 1) => Error::Refused {
                            reason: Refusal::LocalPortTaken {
                                used_by: PortUser::Program { name: None },
                                free_port: Some(5555),
                            },
                            tunnel_id,
                        },
                        _ => Error::CannotSave,
                    };
                    let outcome = match d.roll(3) {
                        0 => Outcome::Done {
                            host_id: None,
                            tunnel_id: None,
                        },
                        _ => Outcome::Failed {
                            error,
                            ssh_text: ForeignText::default(),
                        },
                    };
                    sim.by_itself(|sim| {
                        let effects = sim.s.app.reply(&id, outcome, sim.s.now);
                        sim.effects(effects, None);
                    });
                }
                18..=19 => {
                    sim.log.push("prompt".into());
                    sim.number += 1;
                    let question = Prompt {
                        id: PromptId(format!("p{}", sim.number)),
                        action_id: ActionId(format!("login{}", sim.number)),
                        ..prompt("prompt-code")
                    };
                    sim.by_itself(|sim| sim.s.app.prompt(question));
                }
                20 => {
                    sim.log.push("down".into());
                    sim.s.app.went_down(Down::Lost);
                    sim.waiting.clear();
                    sim.draw();
                    sim.s.app.connected(ClientId::from("me"));
                    let effects = sim.s.app.new_state(original.clone());
                    sim.effects(effects, None);
                }
                21..=29 => {
                    sim.s.size = size(&mut d);
                    sim.log.push(format!("size {:?}", sim.s.size));
                }
                _ => {
                    let letters = "yyyyy12ttteeeppssaxxnv/fqQo,hcd0458";
                    let is_asked = matches!(sim.s.app.dialog, Some(Dialog::Anyone(_)));
                    let code = match d.roll(20) {
                        0..=13 if is_asked => KeyCode::Char('y'),
                        0..=2 => KeyCode::Enter,
                        3 => KeyCode::Esc,
                        4 => KeyCode::Tab,
                        5 => KeyCode::BackTab,
                        6..=8 => KeyCode::Down,
                        9 => KeyCode::Up,
                        10 => KeyCode::End,
                        11 => KeyCode::Backspace,
                        _ => {
                            let at = d.roll(letters.len() as u64) as usize;
                            KeyCode::Char(letters.as_bytes()[at] as char)
                        }
                    };
                    sim.log.push(format!("key {code:?}"));
                    sim.key(code);
                    // A user who reads.
                    let is_asked = matches!(sim.s.app.dialog, Some(Dialog::Anyone(_)));
                    let most = if is_asked { 6 } else { 5 };
                    let pause = [30, 80, 150, 300, 700, 1200][d.roll(most) as usize];
                    sim.s.wait(Duration::from_millis(pause));
                }
            }
        }
        sim.draw();
    }
    sim.counts
}

#[test]
#[ignore = "takes 30 seconds"]
fn ra_random_lists() {
    const THREADS: u64 = 6;
    let from: u64 = std::env::var("FROM").map_or(1, |f| f.parse().unwrap());
    let part = |first: u64| {
        let mut all: BTreeMap<&'static str, u32> = BTreeMap::new();
        for seed in (from + first..from + 120).step_by(THREADS as usize) {
            for (k, n) in random_lists(seed) {
                *all.entry(k).or_default() += n;
            }
        }
        all
    };
    let mut all: BTreeMap<&'static str, u32> = BTreeMap::new();
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS).map(|n| scope.spawn(move || part(n))).collect();
        for thread in threads {
            for (k, n) in thread.join().expect("a rule was broken, see above") {
                *all.entry(k).or_default() += n;
            }
        }
    });
    println!("ok {all:?}");
    for what in [
        "stop",
        "start",
        "change a tunnel",
        "change a port",
        "allow anyone",
        "expose",
        "expose to anyone",
        "forward",
        "settings",
        "stop all",
        "copy or open",
    ] {
        assert!(all.contains_key(what), "never happened: {what}");
    }
}
